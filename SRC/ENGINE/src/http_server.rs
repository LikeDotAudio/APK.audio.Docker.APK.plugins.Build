// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Lightweight embedded HTTP status server and JSON API for APK Discovery Engine.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::launcher::{KickOutcome, Launcher};
use crate::state::{iso_now, DiscoveryState};

const STATUS_HTML: &str = include_str!("status.html");

/// Start the HTTP server in a background thread.
/// The bus, for the one thing this server says on it: the VISA agent's
/// one-instrument refresh (see `/api/visa/refresh`). Set once by `main`; a server without it
/// answers that request 503 rather than pretending it was passed on.
static BUS: std::sync::OnceLock<rumqttc::Client> = std::sync::OnceLock::new();

pub fn set_bus(client: rumqttc::Client) {
    let _ = BUS.set(client);
}

/// The VISA agent's one-instrument refresh; the payload is the resource.
/// NOT `…/Device/Rescan`: that is a clean-slate pass, and every instrument
/// the agent had published read Offline until it ended — over a minute of
/// four meters showing Offline per click.
const VISA_REFRESH_TOPIC: &str = "APK.audio/System/Protocols/visa/Device/Refresh";

pub fn start_http_server(
    state: Arc<Mutex<DiscoveryState>>,
    launcher: Arc<Mutex<Launcher>>,
    trigger_tx: Sender<()>,
    port: u16,
) {
    let bind_addr = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = match TcpListener::bind(bind_addr) {
        Ok(l) => {
            println!("🌐 [HTTP-STATUS] Discovery Status Dashboard listening on http://0.0.0.0:{port}/");
            l
        }
        Err(e) => {
            eprintln!("⚠️ [HTTP-STATUS] Failed to bind HTTP server on 0.0.0.0:{port}: {e}");
            return;
        }
    };

    thread::Builder::new()
        .name("discovery-http".to_string())
        .spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(client) => {
                        let state = Arc::clone(&state);
                        let launcher = Arc::clone(&launcher);
                        let trigger_tx = trigger_tx.clone();
                        thread::spawn(move || {
                            handle_client(client, state, launcher, trigger_tx);
                        });
                    }
                    Err(e) => {
                        eprintln!("⚠️ [HTTP-STATUS] Accept error: {e}");
                    }
                }
            }
        })
        .expect("spawn discovery-http");
}

fn handle_client(
    mut stream: TcpStream,
    state: Arc<Mutex<DiscoveryState>>,
    launcher: Arc<Mutex<Launcher>>,
    trigger_tx: Sender<()>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let mut buf = [0u8; 4096];
    let n = match stream.read(&mut buf) {
        Ok(n) if n > 0 => n,
        _ => return,
    };

    let req_str = String::from_utf8_lossy(&buf[..n]);
    let first_line = match req_str.lines().next() {
        Some(l) => l,
        None => return,
    };

    let parts: Vec<&str> = first_line.split_whitespace().collect();
    if parts.len() < 2 {
        return;
    }

    let method = parts[0];
    let full_path = parts[1];
    let path = full_path.split('?').next().unwrap_or("/");
    let query = full_path.split('?').nth(1).unwrap_or("");

    // Check Accept header
    let wants_json = req_str.lines().any(|l| {
        let l_lower = l.to_lowercase();
        l_lower.starts_with("accept:") && l_lower.contains("application/json")
    }) || query.contains("format=json");

    if method == "OPTIONS" {
        send_response(&mut stream, 204, "No Content", "text/plain", "");
        return;
    }

    match (method, path) {
        ("GET", "/") | ("GET", "/status") | ("GET", "/index.html") => {
            if wants_json {
                let json_data = {
                    let st = state.lock().unwrap();
                    st.status_snapshot_json().to_string()
                };
                send_response(&mut stream, 200, "OK", "application/json; charset=utf-8", &json_data);
            } else {
                send_response(&mut stream, 200, "OK", "text/html; charset=utf-8", STATUS_HTML);
            }
        }

        ("GET", "/api/status") => {
            let json_data = {
                let st = state.lock().unwrap();
                st.status_snapshot_json().to_string()
            };
            send_response(&mut stream, 200, "OK", "application/json; charset=utf-8", &json_data);
        }

        ("GET", "/api/devices") => {
            let json_data = {
                let st = state.lock().unwrap();
                // Online means verified as itself inside VERIFIED_TTL_SECS and
                // since trust was last revoked — not whatever the flag last said.
                let now = crate::state::now_secs();
                let mut dev_list: Vec<_> = st
                    .devices
                    .values()
                    .cloned()
                    .map(|mut d| {
                        d.is_online = st.device_trusted(&d, now);
                        d
                    })
                    .collect();
                dev_list.sort_by(|a, b| b.last_seen.cmp(&a.last_seen));
                serde_json::to_string(&dev_list).unwrap_or_else(|_| "[]".to_string())
            };
            send_response(&mut stream, 200, "OK", "application/json; charset=utf-8", &json_data);
        }

        ("GET", "/api/looking-for") => {
            let json_data = {
                let st = state.lock().unwrap();
                serde_json::to_string(&st.get_what_looking_for()).unwrap_or_else(|_| "{}".to_string())
            };
            send_response(&mut stream, 200, "OK", "application/json; charset=utf-8", &json_data);
        }

        // THE BENCH AS DEVICES: every address, with the services heard from it
        // nested under it. See DiscoveryState::roster.
        ("GET", "/api/roster") | ("GET", "/api/bench") => {
            let json_data = {
                let st = state.lock().unwrap();
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let ttl = st.presence_ttl_secs;
                serde_json::to_string(&st.roster(now, ttl)).unwrap_or_else(|_| "[]".to_string())
            };
            send_response(&mut stream, 200, "OK", "application/json; charset=utf-8", &json_data);
        }

        // DANTE, AS THE CONTROLLER HAS DESCRIBED IT ON THE BUS: every device
        // with its liveness, the routing matrix (rx channel <- tx channel@device,
        // status), the tx side for the matrix's columns, and recent events.
        ("GET", "/api/dante") => {
            let json_data = {
                let st = state.lock().unwrap();
                st.dante_json(crate::state::now_secs()).to_string()
            };
            send_response(&mut stream, 200, "OK", "application/json; charset=utf-8", &json_data);
        }

        // EVERY DANTE FLOW, channels nested: reported by the device, or
        // inferred from its subscriptions (`origin` says which).
        ("GET", "/api/dante/flows") => {
            let json_data = {
                let st = state.lock().unwrap();
                serde_json::to_string(&st.dante_flows_view()).unwrap_or_else(|_| "[]".to_string())
            };
            send_response(&mut stream, 200, "OK", "application/json; charset=utf-8", &json_data);
        }

        ("GET", "/api/deaths") | ("GET", "/api/graveyard") => {
            let json_data = {
                let st = state.lock().unwrap();
                serde_json::to_string(&st.deaths).unwrap_or_else(|_| "[]".to_string())
            };
            send_response(&mut stream, 200, "OK", "application/json; charset=utf-8", &json_data);
        }

        ("GET", "/api/events") => {
            let json_data = {
                let st = state.lock().unwrap();
                serde_json::to_string(&st.events).unwrap_or_else(|_| "[]".to_string())
            };
            send_response(&mut stream, 200, "OK", "application/json; charset=utf-8", &json_data);
        }

        // 💀 → 🫀 RESURRECT ONE GRAVEYARD ROW. The id travels in the body, or
        // as ?id= for a caller with no body to give. THE PROBE DECIDES: this
        // route asks state.resurrect(), which re-runs the liveness probe that
        // condemned the row and puts nothing back unless the host answers — so
        // the button cannot write fiction into the live maps. The answer says
        // which happened, and the page prints it beside the row.
        ("POST", "/api/resurrect") => {
            let id = request_body(&req_str)
                .and_then(|body| serde_json::from_str::<serde_json::Value>(&body).ok())
                .and_then(|v| v.get("id").and_then(|i| i.as_str()).map(str::to_string))
                .or_else(|| query_value(query, "id"))
                .unwrap_or_default();

            if id.is_empty() {
                let resp = serde_json::json!({
                    "resurrected": false,
                    "note": "No id was given, so nothing was probed.",
                });
                send_response(&mut stream, 400, "Bad Request",
                              "application/json; charset=utf-8", &resp.to_string());
                return;
            }

            // TARGET (locked, instant) → PROBE (unlocked, seconds) → APPLY
            // (locked, instant). The probe used to happen with the mutex held,
            // which stalled the sweep, the patrol and every other reader for as
            // long as one dead host took to not answer.
            let target = {
                let st = state.lock().unwrap();
                st.graveyard_probe_targets()
                    .into_iter()
                    .find(|(row_id, _, _)| row_id == &id)
            };
            let alive = match &target {
                Some((_, ip, protocol)) => api_probe(ip, protocol),
                None => false,
            };
            let outcome = {
                let mut st = state.lock().unwrap();
                st.resurrect_with(&id, alive)
            };
            // THE SWEEP IS KICKED OUTSIDE THE LOCK: it is what repopulates an
            // actively-probed device, and holding the state mutex while asking
            // for one is how a sweep thread and this handler deadlock.
            if outcome.sweep {
                let _ = trigger_tx.send(());
            }
            let code = if outcome.known { 200 } else { 404 };
            let text = if outcome.known { "OK" } else { "Not Found" };
            let body = serde_json::to_string(&outcome)
                .unwrap_or_else(|_| "{\"resurrected\": false}".to_string());
            send_response(&mut stream, code, text, "application/json; charset=utf-8", &body);
        }

        // 🫀 RESURRECT EVERY ROW AT ONCE. The graveyard fills with a dozen
        // chromecasts the moment a switch reboots, and pressing twelve buttons
        // to ask twelve questions is the page making a person do its work.
        // SAME RULE AS ONE ROW: each is PROBED, and only the ones that answer
        // come back. This is not "undo the graveyard", it is "ask all of them
        // again", and the summary says how many of each it was.
        ("POST", "/api/resurrect-all") => {
            let targets = {
                let st = state.lock().unwrap();
                st.graveyard_probe_targets()
            };
            // Probed OUTSIDE the lock and a few at a time: a graveyard of
            // twenty dead hosts is twenty timeouts, which serially is most of a
            // minute of the page waiting on a button.
            let verdicts = probe_many(&targets, 6);

            let mut resurrected = Vec::new();
            let mut still_dead = 0usize;
            let mut sweep_needed = false;
            {
                let mut st = state.lock().unwrap();
                for (id, alive) in verdicts {
                    let outcome = st.resurrect_with(&id, alive);
                    if outcome.resurrected {
                        sweep_needed |= outcome.sweep;
                        resurrected.push(outcome.label);
                    } else if outcome.known {
                        still_dead += 1;
                    }
                }
            }
            if sweep_needed {
                let _ = trigger_tx.send(());
            }

            let note = if resurrected.is_empty() {
                format!(
                    "Probed {} row(s); none answered, so the graveyard is unchanged.",
                    still_dead
                )
            } else {
                format!(
                    "{} came back: {}. {} still did not answer.",
                    resurrected.len(),
                    resurrected.join(", "),
                    still_dead
                )
            };
            let resp = serde_json::json!({
                "resurrected": resurrected.len(),
                "still_dead": still_dead,
                "labels": resurrected,
                "note": note,
            });
            send_response(&mut stream, 200, "OK", "application/json; charset=utf-8", &resp.to_string());
        }

        // "SWEEP NETWORK NOW" REVOKES ALL TRUST before it sweeps: everything
        // found so far is unverified at once (DiscoveryState::revoke_trust),
        // the circling loop resets the scanner's records and asks the VISA
        // hunter to rescan, and only what answers as itself comes back.
        // KICK a supervised plugin alive by hand. The supervisor only launches
        // a plugin when the wire asks for it; this is the dashboard's override —
        // a person saying "bring it up now" — so it bypasses the traffic
        // requirement and the grave. The reply says what happened per row.
        ("POST", "/api/kick") => {
            let service = request_body(&req_str)
                .and_then(|body| serde_json::from_str::<serde_json::Value>(&body).ok())
                .and_then(|v| v.get("service").and_then(|i| i.as_str()).map(str::to_string))
                .or_else(|| query_value(query, "service"))
                .unwrap_or_default();
            if service.is_empty() {
                let resp = serde_json::json!({ "kicked": false, "note": "No service was named." });
                send_response(&mut stream, 400, "Bad Request",
                              "application/json; charset=utf-8", &resp.to_string());
                return;
            }

            let outcome = launcher.lock().unwrap().kick(&service);
            // Refresh the dashboard's plugin view so the row updates immediately.
            let snapshot = launcher.lock().unwrap().status_snapshot();
            state.lock().unwrap().plugins = snapshot;

            let (ok, status, note) = match outcome {
                KickOutcome::Launched(ev) => {
                    state.lock().unwrap().add_event(
                        "launcher",
                        &ev.service_name,
                        &format!("Kicked {} alive by hand", ev.container_name),
                        serde_json::json!({"service": ev.service_name, "action": "kicked"}),
                    );
                    (true, "started", format!("Started {}", ev.container_name))
                }
                KickOutcome::AlreadyRunning => {
                    (true, "already-running", format!("{service} was already running"))
                }
                KickOutcome::Failed(container) => {
                    (false, "failed", format!("Could not start {container}"))
                }
                KickOutcome::Unknown => {
                    (false, "unknown", format!("No supervised service named '{service}'"))
                }
            };
            let (code, reason) = match (ok, status) {
                (true, _) => (200, "OK"),
                (false, "unknown") => (404, "Not Found"),
                _ => (502, "Bad Gateway"),
            };
            let resp = serde_json::json!({
                "kicked": ok, "service": service, "status": status, "note": note,
            });
            send_response(&mut stream, code, reason,
                          "application/json; charset=utf-8", &resp.to_string());
            return;
        }

        // ── REFRESH ONE INSTRUMENT, NOW. The Discovered VISA tab's per-row button.
        //
        // An instrument this engine probes itself (LAN, GPIB behind a gateway)
        // is asked `*IDN?` here and now — the same call, under the same per-host
        // lock, a pass would make — and only an answer that passes
        // `identity_matches` refreshes the row. A different instrument or no
        // answer is REPORTED, not acted on: the pass owns reconciling a record,
        // and one missed answer on a busy GPIB bus is not an absence.
        //
        // A serial instrument is the VISA agent's: this engine never opens its
        // port (see visa_bus.rs), so the request goes to the agent on the bus
        // and the row updates when the agent restates it — that one row, not a
        // rescan: a rescan demotes every instrument until the pass ends.
        ("POST", "/api/visa/refresh") => {
            let id = request_body(&req_str)
                .and_then(|body| serde_json::from_str::<serde_json::Value>(&body).ok())
                .and_then(|v| v.get("id").and_then(|i| i.as_str()).map(str::to_string))
                .or_else(|| query_value(query, "id"))
                .unwrap_or_default();
            let (probed, serial) = {
                let st = state.lock().unwrap();
                (
                    st.devices.get(&id).cloned(),
                    st.serial_instruments.values().find(|d| d.id == id).cloned(),
                )
            };
            let (code, reason, resp) = match (probed, serial) {
                (Some(dev), _) => {
                    let info = crate::scanner::probe_resource_identity(&dev.ip, dev.port, &dev.resource);
                    let arp = crate::net_utils::read_arp_macs();
                    let mac_now = arp.get(&dev.ip).map(String::as_str);
                    match info {
                        Some(info) if crate::scanner::identity_matches(&dev, &info, mac_now) => {
                            let now = crate::state::now_secs();
                            let mut st = state.lock().unwrap();
                            if let Some(d) = st.devices.get_mut(&id) {
                                d.is_online = true;
                                d.status = "identified".to_string();
                                d.last_seen = now;
                                d.identified_at = now;
                                if let Some(mac) = mac_now {
                                    d.mac = mac.to_string();
                                }
                            }
                            (200, "OK", serde_json::json!({
                                "refreshed": true, "result": "itself", "raw_idn": info.raw_idn,
                                "note": format!("{} {} answered as itself", info.make, info.model),
                            }))
                        }
                        Some(info) => (200, "OK", serde_json::json!({
                            "refreshed": false, "result": "other", "raw_idn": info.raw_idn,
                            "note": format!("{} {} answered at {} instead — the next pass reconciles it",
                                            info.make, info.model, dev.resource),
                        })),
                        None => (200, "OK", serde_json::json!({
                            "refreshed": false, "result": "silent",
                            "note": format!("no *IDN? answer from {} — left as it was; the next pass decides",
                                            dev.resource),
                        })),
                    }
                }
                (None, Some(dev)) => match BUS.get() {
                    Some(bus) => match bus.try_publish(VISA_REFRESH_TOPIC, rumqttc::QoS::AtLeastOnce, false, dev.resource.clone()) {
                        Ok(()) => (202, "Accepted", serde_json::json!({
                            "refreshed": false, "result": "requested",
                            "note": format!("asked the VISA agent to ask {} again — the row updates when it answers",
                                            dev.resource),
                        })),
                        Err(e) => (503, "Service Unavailable", serde_json::json!({
                            "refreshed": false, "result": "bus", "note": format!("could not publish the rescan: {e}"),
                        })),
                    },
                    None => (503, "Service Unavailable", serde_json::json!({
                        "refreshed": false, "result": "bus", "note": "this engine has no bus connection to ask the VISA agent on",
                    })),
                },
                (None, None) => (404, "Not Found", serde_json::json!({
                    "refreshed": false, "result": "unknown", "note": format!("no instrument with id '{id}'"),
                })),
            };
            send_response(&mut stream, code, reason, "application/json; charset=utf-8", &resp.to_string());
            return;
        }

        ("POST", "/api/scan") | ("POST", "/api/sweep") => {
            let revoked = state.lock().unwrap().revoke_trust(crate::state::now_secs());
            let _ = trigger_tx.send(());
            let resp = serde_json::json!({
                "status": "sweep_triggered",
                "trust_revoked": revoked,
                "timestamp": iso_now(),
            });
            send_response(&mut stream, 200, "OK", "application/json; charset=utf-8", &resp.to_string());
        }

        _ => {
            let body = "{\"error\": \"Not Found\", \"code\": 404}";
            send_response(&mut stream, 404, "Not Found", "application/json; charset=utf-8", body);
        }
    }
}

/// The body of a request this server already has whole in `buf` — everything
/// after the blank line that ends the headers. None when there is no such line
/// or nothing follows it.
/// ONE READ IS ALL THIS SERVER DOES (see handle_client), so a body larger than
/// that read is truncated; the only bodies posted here are one short id.
fn request_body(req_str: &str) -> Option<String> {
    req_str
        .find("\r\n\r\n")
        .map(|i| i + 4)
        .or_else(|| req_str.find("\n\n").map(|i| i + 2))
        .map(|start| req_str[start..].trim_end_matches('\0').trim().to_string())
        .filter(|b| !b.is_empty())
}

/// `id=foo&x=1` → the value of one key, percent-decoded enough for the ids this
/// engine mints (they carry `:` and `.`, which a browser encodes).
fn query_value(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        if k != key {
            return None;
        }
        let mut out = String::with_capacity(v.len());
        let bytes = v.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'%' if i + 2 < bytes.len() => {
                    match u8::from_str_radix(&v[i + 1..i + 3], 16) {
                        Ok(byte) => {
                            out.push(byte as char);
                            i += 3;
                        }
                        Err(_) => {
                            out.push('%');
                            i += 1;
                        }
                    }
                }
                b'+' => {
                    out.push(' ');
                    i += 1;
                }
                other => {
                    out.push(other as char);
                    i += 1;
                }
            }
        }
        Some(out)
    })
}

/// One liveness probe, named so the routes read as intent rather than as a
/// path into another module.
fn api_probe(ip: &str, protocol: &str) -> bool {
    crate::killer::probe_host_liveness(ip, None, protocol)
}

/// Probe a batch concurrently, `width` at a time, and return (id, alive).
///
/// BOUNDED, for the reason the GPIB bus walk is: a probe is a connection to
/// somebody else's equipment, and "all of them at once" is a different thing
/// from "quickly". Six is enough to hide the timeouts behind each other.
fn probe_many(targets: &[(String, String, String)], width: usize) -> Vec<(String, bool)> {
    use std::sync::Mutex as StdMutex;
    let next = Arc::new(StdMutex::new(0usize));
    let out = Arc::new(StdMutex::new(Vec::new()));
    let targets = Arc::new(targets.to_vec());
    let mut workers = Vec::new();
    for _ in 0..width.max(1) {
        let next = Arc::clone(&next);
        let out = Arc::clone(&out);
        let targets = Arc::clone(&targets);
        workers.push(std::thread::spawn(move || loop {
            let index = {
                let mut n = next.lock().unwrap_or_else(|e| e.into_inner());
                if *n >= targets.len() {
                    return;
                }
                let taken = *n;
                *n += 1;
                taken
            };
            let (id, ip, protocol) = &targets[index];
            let alive = api_probe(ip, protocol);
            out.lock().unwrap_or_else(|e| e.into_inner()).push((id.clone(), alive));
        }));
    }
    for worker in workers {
        let _ = worker.join();
    }
    let mut verdicts = Arc::try_unwrap(out)
        .map(|m| m.into_inner().unwrap_or_else(|e| e.into_inner()))
        .unwrap_or_default();
    verdicts.sort();
    verdicts
}

fn send_response(
    stream: &mut TcpStream,
    status_code: u16,
    status_text: &str,
    content_type: &str,
    body: &str,
) {
    let content_len = body.len();
    let resp = format!(
        "HTTP/1.1 {status_code} {status_text}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {content_len}\r\n\
         Connection: close\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
         Access-Control-Allow-Headers: Content-Type, Accept\r\n\
         \r\n\
         {body}"
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn test_html_template_contains_key_elements() {
        assert!(STATUS_HTML.contains("APK.audio"));
        assert!(STATUS_HTML.contains("Discovery Engine Status"));
        assert!(STATUS_HTML.contains("Discovered Devices (Found)"));
        assert!(STATUS_HTML.contains("What It Is Looking For"));
        assert!(STATUS_HTML.contains("Supervised Plugins"));
        // THREE LISTENER TABS, NOT ONE. They were a single "Wire Listeners
        // (mDNS / PTP / SAP)" tab whose name had to list its own contents;
        // each wire is its own question and now its own tab, with its own
        // count rather than their sum.
        assert!(STATUS_HTML.contains("mDNS Services"));
        assert!(STATUS_HTML.contains("PTP Clocks"));
        assert!(STATUS_HTML.contains("SAP Sessions"));
        assert!(STATUS_HTML.contains("count-badge-mdns"));
        assert!(STATUS_HTML.contains("count-badge-ptp"));
        assert!(STATUS_HTML.contains("count-badge-sap"));
        assert!(STATUS_HTML.contains("Sweep Network Now"));
        assert!(STATUS_HTML.contains("Graveyard (Died)"));
        // The instruments have a tab of their own, and the roster feeds it.
        assert!(STATUS_HTML.contains("Discovered VISA"));
        assert!(STATUS_HTML.contains("visa-table-body"));

        // ⚠️ DEFINED IS NOT WIRED. renderVisa() existed, was correct, and was
        //    never called from updateUI — so the VISA tab kept its empty-state
        //    markup while the badge beside it said 2. A renderer nothing calls
        //    is a blank tab that reads as "nothing found", which is the most
        //    expensive kind of wrong on a discovery page. Each of these must
        //    appear BOTH as a definition below and as a call here.
        for called in [
            "renderVisa();",
            "renderDevices();",
            "renderDeaths(data.deaths);",
            "applyAllSorts();",
        ] {
            assert!(
                STATUS_HTML.contains(called),
                "status.html never calls {called} — that renderer is dead code and its tab is blank"
            );
        }
        // ⚠️ DEFINITIONS, NOT MENTIONS. This line was `contains("livenessCell")`
        //    and it passed while the function had been DELETED, because the
        //    three call sites still spell the name. A page whose renderers are
        //    gone throws on the first poll and draws nothing, which is exactly
        //    the failure a smoke test over a compiled-in template exists to
        //    catch. Every renderer the page calls is named here as `function
        //    <name>(`, so losing one is a failing test rather than a blank tab.
        for defined in [
            "function livenessCell(",
            "function renderPlugins(",
            "function renderDevices(",
            "function renderDeaths(",
            "function renderSniffers(",
            "function renderMdnsTargets(",
            "function renderEvents(",
            "function updateUI(",
            "function fetchStatus(",
            "function switchTab(",
            "function escapeAttr(",
            "function escapeHtmlSafe(",
            "function renderVisa(",
            "function applySort(",
            "function renderDante(",
        ] {
            assert!(
                STATUS_HTML.contains(defined),
                "status.html is missing the definition of {defined}"
            );
        }
        // The graveyard's button and the route it presses, held together: the
        // page is a string constant here, so a rename on one side is only
        // caught by naming both.
        // Dante has its tab, its badge and the route it could be read from.
        assert!(STATUS_HTML.contains("count-badge-dante"));
        assert!(STATUS_HTML.contains("dante-routing-body"));
        assert!(STATUS_HTML.contains("dante-flows-body"));
        assert!(STATUS_HTML.contains("function renderDanteFlows("));
        assert!(STATUS_HTML.contains("resurrect-btn"));
        assert!(STATUS_HTML.contains("/api/resurrect"));
    }

    /// A probe decides a resurrection, so an id nobody has died under cannot
    /// come back — and says so rather than reporting a silent success.
    #[test]
    fn test_resurrect_unknown_id_is_refused() {
        let mut state = DiscoveryState::new(
            8100,
            "127.0.0.1".to_string(),
            1883,
            30,
            120,
            120,
            String::new(),
        );
        let outcome = state.resurrect("nothing-has-ever-been-called-this");
        assert!(!outcome.resurrected);
        assert!(!outcome.known);
        assert!(outcome.note.contains("graveyard"));
    }

    #[test]
    fn test_what_looking_for_json() {
        let (_tx, _rx) = channel::<()>();
        let state = Arc::new(Mutex::new(DiscoveryState::new(
            8120,
            "127.0.0.1".to_string(),
            1883,
            30,
            300,
            120,
            "docker-compose.yml".to_string(),
        )));
        let st = state.lock().unwrap();
        let looking = st.get_what_looking_for();
        assert_eq!(looking.active_circler.interval_secs, 30);
        assert!(looking.active_circler.probed_ports.iter().any(|p| p.port == 5025));
        assert!(looking.passive_sniffers.iter().any(|s| s.protocol == "ptp"));
        assert!(looking.supervised_plugins.iter().any(|p| p.service_name == "dante"));
        // The Dante controller's branch is named as something the engine reads.
        assert!(looking
            .bus_subscriptions
            .iter()
            .any(|b| b.topic == "APK.audio/System/Protocols/dante/Device/+/snapshot"));
        assert!(looking.bus_subscriptions.iter().any(|b| b.topic.ends_with("/dante/Routing")));
    }

    #[test]
    fn test_live_http_server_endpoints() {
        let (trigger_tx, trigger_rx) = channel::<()>();
        let state = Arc::new(Mutex::new(DiscoveryState::new(
            0,
            "127.0.0.1".to_string(),
            1883,
            30,
            300,
            120,
            "docker-compose.yml".to_string(),
        )));

        // Add a dummy device to state
        {
            let mut st = state.lock().unwrap();
            st.record_device(crate::scanner::DiscoveredDevice {
                id: "test-scope-1".to_string(),
                ip: "192.168.1.100".to_string(),
                port: 5025,
                protocol: "visa".to_string(),
                family: "Scope".to_string(),
                make: "Keysight".to_string(),
                model: "DSO-X 2002A".to_string(),
                serial: "MY12345678".to_string(),
                firmware: "02.41".to_string(),
                raw_idn: "KEYSIGHT TECHNOLOGIES,DSO-X 2002A,MY12345678,02.41".to_string(),
                resource: "TCPIP0::192.168.1.100::5025::SOCKET".to_string(),
                status: "identified".to_string(),
                is_online: true,
                first_seen: 1000,
                last_seen: 2000,
                ..Default::default()
            });
        }

        // Bind on OS-allocated port
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
        let port = listener.local_addr().unwrap().port();

        let s_clone = Arc::clone(&state);
        let t_clone = trigger_tx.clone();
        // A launcher the GET tests never reach into — the kick route is not
        // exercised here, so a bare supervisor with a dummy compose is enough.
        let launcher = Arc::new(Mutex::new(Launcher::with_grave(
            std::path::PathBuf::from("/nonexistent/docker-compose.yml"),
            300,
            30,
        )));
        thread::spawn(move || {
            for stream in listener.incoming() {
                if let Ok(client) = stream {
                    let st = Arc::clone(&s_clone);
                    let lc = Arc::clone(&launcher);
                    let tt = t_clone.clone();
                    thread::spawn(move || {
                        handle_client(client, st, lc, tt);
                    });
                }
            }
        });

        // 1. Test GET / (HTML)
        let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect GET /");
        stream.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK"));
        assert!(resp.contains("Content-Type: text/html"));
        assert!(resp.contains("Discovery Engine Status"));

        // 2. Test GET /api/status (JSON)
        let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect GET /api/status");
        stream.write_all(b"GET /api/status HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK"));
        assert!(resp.contains("Content-Type: application/json"));
        assert!(resp.contains("DSO-X 2002A"));
        assert!(resp.contains("what_looking_for"));

        // 3. Test GET /api/deaths (graveyard, empty until something dies)
        let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect GET /api/deaths");
        stream.write_all(b"GET /api/deaths HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK"));
        assert!(resp.trim_end().ends_with("[]"));

        // 3b. GET /api/dante — the shape, even before the controller speaks.
        let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect GET /api/dante");
        stream.write_all(b"GET /api/dante HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "got: {resp}");
        let body = resp.split("\r\n\r\n").nth(1).unwrap_or("");
        let v: serde_json::Value = serde_json::from_str(body).expect("json");
        assert!(v["devices"].is_array());
        assert!(v["routing"].is_array());
        assert_eq!(v["routing_source"], "none");
        assert_eq!(v["controller"]["container"], "Plugin-DANTE");
        assert!(v["flows"].is_array(), "flows ride on /api/dante too");

        // 3c. GET /api/dante/flows — every flow, channels nested; empty here.
        let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect GET /api/dante/flows");
        stream.write_all(b"GET /api/dante/flows HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "got: {resp}");
        let body = resp.split("\r\n\r\n").nth(1).unwrap_or("");
        let v: serde_json::Value = serde_json::from_str(body).expect("json");
        assert_eq!(v, serde_json::json!([]));

        // 4. Test POST /api/scan (Trigger sweep)
        let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect POST /api/scan");
        stream.write_all(b"POST /api/scan HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK"));
        assert!(resp.contains("sweep_triggered"));
        assert!(trigger_rx.try_recv().is_ok());
        // AND IT REVOKED ALL TRUST: nothing is online until it answers again,
        // and the circling loop is told to reset the scanner and the hunter.
        {
            let st = state.lock().unwrap();
            assert!(st.revoke_pending, "the circling loop must pick the revocation up");
            assert!(st.devices.values().all(|d| !d.is_online));
            assert_eq!(st.get_counters().online_devices, 0);
            assert!(st.events.iter().any(|e| e.summary.starts_with("trust revoked for")));
        }

        // 5. POST /api/resurrect with an id nothing has died under. 404 AND a
        //    sentence: a page can be looking at a graveyard another tab has
        //    already emptied, and "not found" is the honest answer to that.
        let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect POST /api/resurrect");
        stream
            .write_all(
                b"POST /api/resurrect HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: 18\r\nConnection: close\r\n\r\n{\"id\": \"nothing\"}",
            )
            .unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 404 Not Found"), "got: {resp}");
        assert!(resp.contains("\"resurrected\":false"));
        assert!(resp.contains("graveyard"));
        // NOTHING WAS SWEPT. A sweep is only for a row that actually came back.
        assert!(trigger_rx.try_recv().is_err());

        // 6. …and with no id at all, which is a 400 rather than a probe of "".
        let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect POST /api/resurrect bare");
        stream
            .write_all(b"POST /api/resurrect HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 400 Bad Request"), "got: {resp}");

        // 7. POST /api/visa/refresh — an id no instrument has is a 404 with a
        //    sentence, and a serial instrument is never probed from here: it
        //    is handed to the VISA agent, which this test server has no bus to
        //    reach, so it says 503 rather than claiming it was passed on.
        let post = |body: &str| {
            let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect POST /api/visa/refresh");
            stream
                .write_all(format!(
                    "POST /api/visa/refresh HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                ).as_bytes())
                .unwrap();
            let mut resp = String::new();
            stream.read_to_string(&mut resp).unwrap();
            resp
        };
        let resp = post(r#"{"id": "nothing"}"#);
        assert!(resp.starts_with("HTTP/1.1 404 Not Found"), "got: {resp}");
        assert!(resp.contains("no instrument with id"));
        {
            let doc = br#"{"resource":"ASRL/dev/ttyUSB0::INSTR","port":"/dev/ttyUSB0","model":"34401A",
                "manufacturer":"HEWLETT-PACKARD","raw_idn":"HEWLETT-PACKARD,34401A,0,11-5-3",
                "connected":1,"verified_at":2000,"usb_serial":"EGCQb2A8J14"}"#;
            let msg = crate::visa_bus::classify("APK.audio/System/Protocols/visa/Device/DMM/34401A/Dev0", doc)
                .expect("a serial instrument document");
            state.lock().unwrap().record_visa_bus(msg);
        }
        let resp = post(r#"{"id": "usb:EGCQb2A8J14"}"#);
        assert!(resp.starts_with("HTTP/1.1 503 Service Unavailable"), "got: {resp}");
        assert!(resp.contains("no bus connection"));
    }

    /// The two parsers the resurrect route added. An id arrives from the wire
    /// and carries `:` and `.`, which a browser percent-encodes.
    #[test]
    fn test_request_body_and_query_value() {
        let req = "POST /api/resurrect HTTP/1.1\r\nHost: x\r\n\r\n{\"id\": \"nmos:10.0.0.1\"}";
        assert_eq!(
            request_body(req).as_deref(),
            Some("{\"id\": \"nmos:10.0.0.1\"}")
        );
        assert_eq!(request_body("GET / HTTP/1.1\r\nHost: x\r\n\r\n"), None);

        assert_eq!(
            query_value("id=nmos%3A10.0.0.1&x=1", "id").as_deref(),
            Some("nmos:10.0.0.1")
        );
        assert_eq!(query_value("id=a+b", "id").as_deref(), Some("a b"));
        assert_eq!(query_value("other=1", "id"), None);
    }
}
