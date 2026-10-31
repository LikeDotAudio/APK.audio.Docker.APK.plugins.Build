// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Docker over the bus: the engine asks DockTor, the one holder of the Docker
//! socket (Dockers golden rule, law 9), and DockTor answers.
//!
//! ```text
//!   → APK.audio/System/ContainerManager/docker/request
//!       {"id": "<n>", "reply": "<REPLY_BASE>/<client id>", "method": "GET", "path": "/containers/X/json"}
//!   ← <REPLY_BASE>/<client id>
//!       {"id": "<n>", "status": 200, "body": "<the daemon's body, dechunked>"}
//! ```
//!
//! Same calls the APK-Docker-Gate used to forward (it is gone): inspect,
//! start, stop, kill, delete — for `^(Plugin-|APK-|apk-)` names — plus
//! `POST /apk/recreate/<name>`, which DockTor answers from the inspect it kept
//! when it executed that container. DockTor refuses anything else with 403
//! (`SRC/manager/docker_bus.py`, the old gate policy). Never a request body.
//!
//! Neither side retains anything: a request nobody answers within
//! [`REPLY_WAIT`] is `None`, exactly what an unreachable socket was, and the
//! next [`BACKOFF`] of calls fail at once instead of each waiting again — the
//! watchdog inspects every plugin on every tick.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use rumqttc::{Client, Event, Packet, QoS};

/// `APK.audio/System/ContainerManager/docker/request` — built by the contract
/// (`topics::container_manager_docker_request`), not spelled here.
pub(super) static REQUEST_TOPIC: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(apkaudio_contracts::topics::container_manager_docker_request);
/// `…/docker/reply`, the base DockTor requires every reply topic to sit under.
pub(super) static REPLY_BASE: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    let wildcard = apkaudio_contracts::topics::container_manager_docker_reply_wildcard();
    wildcard.strip_suffix("/+").map(str::to_string).unwrap_or(wildcard)
});

/// The operator identity DockTor's ACL lets publish `docker/request` and read
/// `docker/reply/#` (minted by DATABUS.Broker.MQTT `mint_operator_credentials.sh`
/// as `apkaudio-docker-engine`). Both set → this session uses them instead of
/// the plugin credentials; either unset → `broker_auth`'s, as before.
const BUS_USERNAME_VARIABLE: &str = "APK_DOCKER_BUS_MQTT_USERNAME";
const BUS_PASSWORD_VARIABLE: &str = "APK_DOCKER_BUS_MQTT_PASSWORD";

fn operator_credentials() -> Option<(String, String)> {
    let read = |name: &str| std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    Some((read(BUS_USERNAME_VARIABLE)?, read(BUS_PASSWORD_VARIABLE)?))
}

/// How long one call waits for DockTor. A recreate is a create plus a start.
const REPLY_WAIT: Duration = Duration::from_secs(8);
/// After a call went unanswered, fail fast for this long.
const BACKOFF: Duration = Duration::from_secs(20);

struct Transport {
    client: Client,
    reply_topic: String,
    pending: Mutex<HashMap<String, Sender<(u16, String)>>>,
    next: AtomicU64,
    silent_until: Mutex<Option<Instant>>,
}

fn broker_address() -> (String, u16) {
    let host = std::env::var("MQTT_HOST").ok().filter(|h| !h.trim().is_empty()).unwrap_or_else(|| "127.0.0.1".into());
    let port = std::env::var("MQTT_PORT").ok().and_then(|p| p.trim().parse().ok()).unwrap_or(1883);
    (host, port)
}

/// One reply off the bus: `(id, status, body)`, or None for anything else.
pub(super) fn parse_reply(payload: &[u8]) -> Option<(String, u16, String)> {
    let v: serde_json::Value = serde_json::from_slice(payload).ok()?;
    let id = v.get("id")?.as_str()?.to_string();
    let status = u16::try_from(v.get("status")?.as_u64()?).ok()?;
    let body = v.get("body").and_then(|b| b.as_str()).unwrap_or("").to_string();
    Some((id, status, body))
}

/// One request's payload.
pub(super) fn request_payload(id: &str, reply: &str, method: &str, path: &str) -> String {
    serde_json::json!({ "id": id, "reply": reply, "method": method, "path": path }).to_string()
}

fn transport() -> &'static Transport {
    static T: OnceLock<&'static Transport> = OnceLock::new();
    T.get_or_init(|| {
        let (host, port) = broker_address();
        // The runner's session constructor: credentials and a client id unique
        // per node and process (the id is also this engine's reply segment).
        // An inspect is a few KiB; a big one must not drop the connection.
        let session = apk_plugin_runner::session::Session::new("discovery_engine", "docker")
            .to(&host, port)
            .keep_alive(Duration::from_secs(15))
            .max_packet(1 << 20);
        let client_id = session.client_id().to_string();
        let mut opts = session.options();
        opts.set_clean_session(true);
        if let Some((username, password)) = operator_credentials() {
            opts.set_credentials(username, password);
        }
        let (client, mut connection) = Client::new(opts, 64);
        let t: &'static Transport = Box::leak(Box::new(Transport {
            client,
            reply_topic: format!("{}/{client_id}", *REPLY_BASE),
            pending: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
            silent_until: Mutex::new(None),
        }));
        std::thread::Builder::new()
            .name("docker-bus".into())
            .spawn(move || {
                for event in connection.iter() {
                    match event {
                        // Clean session: every (re)connect subscribes again.
                        Ok(Event::Incoming(Packet::ConnAck(_))) => {
                            let _ = t.client.try_subscribe(t.reply_topic.as_str(), QoS::AtLeastOnce);
                        }
                        Ok(Event::Incoming(Packet::Publish(p))) => {
                            if let Some((id, status, body)) = parse_reply(&p.payload) {
                                if let Some(tx) = t.pending.lock().unwrap().remove(&id) {
                                    let _ = tx.send((status, body));
                                }
                            }
                        }
                        Ok(_) => {}
                        Err(_) => std::thread::sleep(Duration::from_secs(1)),
                    }
                }
            })
            .expect("spawn docker-bus thread");
        t
    })
}

/// Ask DockTor for one Docker call. `None` when nobody answered.
pub(super) fn request(method: &str, path: &str) -> Option<(u16, String)> {
    let t = transport();
    if t.silent_until.lock().unwrap().is_some_and(|until| Instant::now() < until) {
        return None;
    }
    let id = t.next.fetch_add(1, Ordering::Relaxed).to_string();
    let (tx, rx) = channel();
    t.pending.lock().unwrap().insert(id.clone(), tx);
    let payload = request_payload(&id, &t.reply_topic, method, path);
    let sent = t.client.try_publish(REQUEST_TOPIC.as_str(), QoS::AtLeastOnce, false, payload).is_ok();
    let answer = if sent { rx.recv_timeout(REPLY_WAIT).ok() } else { None };
    t.pending.lock().unwrap().remove(&id);
    if answer.is_none() {
        eprintln!("⚠️ [LAUNCHER] DockTor did not answer {method} {path} on the bus; failing fast for {}s", BACKOFF.as_secs());
        *t.silent_until.lock().unwrap() = Some(Instant::now() + BACKOFF);
    } else {
        *t.silent_until.lock().unwrap() = None;
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_and_replies_round_trip_their_shape() {
        let p = request_payload("7", &format!("{}/x", *REPLY_BASE), "GET", "/containers/Plugin-PTP/json");
        let v: serde_json::Value = serde_json::from_str(&p).unwrap();
        assert_eq!(v["id"], "7");
        assert_eq!(v["method"], "GET");
        assert_eq!(v["path"], "/containers/Plugin-PTP/json");
        assert!(v["reply"].as_str().unwrap().starts_with(REPLY_BASE.as_str()));

        assert_eq!(parse_reply(br#"{"id":"7","status":204,"body":""}"#), Some(("7".into(), 204, String::new())));
        assert_eq!(parse_reply(br#"{"id":"7","status":200}"#), Some(("7".into(), 200, String::new())));
        assert_eq!(parse_reply(br#"{"status":200}"#), None);
        assert_eq!(parse_reply(b"not json"), None);
    }
}
