// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The read-only JSON views of `DiscoveryState`: each locks the state,
//! serialises one view and unlocks.

use super::super::context::Ctx;
use super::super::request::Request;
use super::super::response::Response;

/// `GET /api/status`.
pub(in crate::http_server) fn status(_req: &Request, ctx: &Ctx) -> Response {
    let json_data = {
        let st = ctx.state.lock().unwrap();
        let mut snapshot = st.status_snapshot_json();
        // Where the OS API answers, for the VISA tab's Spec · Status ·
        // GUI links: declared by the stack (APK_OS_URL), never assumed
        // here. Unset, the links are simply not drawn.
        if let (Some(map), Ok(url)) = (snapshot.as_object_mut(), std::env::var("APK_OS_URL")) {
            if !url.trim().is_empty() {
                map.insert("os_url".to_string(), serde_json::Value::String(url.trim().trim_end_matches('/').to_string()));
            }
        }
        // DECLARED: every declaration judged against the roster as the
        // scanner sees it, then laid over the Unknown at its place.
        let src = crate::declarations::source();
        snapshot["declared"] = crate::declarations::view(&src, &snapshot["roster"]);
        crate::declarations::overlay(&src, &mut snapshot["roster"]);
        // A listen-only unit's ear check, from its VISA document.
        crate::ear_proof::overlay(&st.capture_tree, &mut snapshot["roster"]);
        snapshot.to_string()
    };
    Response::ok_json(json_data)
}

/// `GET /api/devices`.
pub(in crate::http_server) fn devices(_req: &Request, ctx: &Ctx) -> Response {
    let json_data = {
        let st = ctx.state.lock().unwrap();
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
    Response::ok_json(json_data)
}

/// `GET /api/looking-for`.
pub(in crate::http_server) fn looking_for(_req: &Request, ctx: &Ctx) -> Response {
    let json_data = {
        let st = ctx.state.lock().unwrap();
        serde_json::to_string(&st.get_what_looking_for()).unwrap_or_else(|_| "{}".to_string())
    };
    Response::ok_json(json_data)
}

/// THE BENCH AS DEVICES: every address, with the services heard from it
/// nested under it. See DiscoveryState::roster. `GET /api/roster`, `/api/bench`.
pub(in crate::http_server) fn roster(_req: &Request, ctx: &Ctx) -> Response {
    let json_data = {
        let st = ctx.state.lock().unwrap();
        let now = crate::state::now_secs();
        let ttl = st.presence_ttl_secs;
        serde_json::to_string(&st.roster(now, ttl)).unwrap_or_else(|_| "[]".to_string())
    };
    Response::ok_json(json_data)
}

/// EVERY LIVE DEVICE AS AN INPUT/OUTPUT LIST — the setup SPOG builds from,
/// the same documents retained at `Discovery/_engine/setup/<key>`. See
/// state/report/setup.rs. `GET /api/setup`.
pub(in crate::http_server) fn setup(_req: &Request, ctx: &Ctx) -> Response {
    let json_data = {
        let st = ctx.state.lock().unwrap();
        serde_json::Value::Array(st.setup_json(crate::state::now_secs())).to_string()
    };
    Response::ok_json(json_data)
}

/// DANTE, AS THE CONTROLLER HAS DESCRIBED IT ON THE BUS: every device
/// with its liveness, the routing matrix (rx channel <- tx channel@device,
/// status), the tx side for the matrix's columns, and recent events.
/// `GET /api/dante`.
pub(in crate::http_server) fn dante(_req: &Request, ctx: &Ctx) -> Response {
    let json_data = {
        let st = ctx.state.lock().unwrap();
        st.dante_json(crate::state::now_secs()).to_string()
    };
    Response::ok_json(json_data)
}

/// EVERY DANTE FLOW, channels nested: reported by the device, or
/// inferred from its subscriptions (`origin` says which). `GET /api/dante/flows`.
pub(in crate::http_server) fn dante_flows(_req: &Request, ctx: &Ctx) -> Response {
    let json_data = {
        let st = ctx.state.lock().unwrap();
        serde_json::to_string(&st.dante_flows_view()).unwrap_or_else(|_| "[]".to_string())
    };
    Response::ok_json(json_data)
}

/// `GET /api/deaths`, `/api/graveyard`.
pub(in crate::http_server) fn deaths(_req: &Request, ctx: &Ctx) -> Response {
    let json_data = {
        let st = ctx.state.lock().unwrap();
        serde_json::to_string(&st.deaths).unwrap_or_else(|_| "[]".to_string())
    };
    Response::ok_json(json_data)
}

/// `GET /api/events`.
pub(in crate::http_server) fn events(_req: &Request, ctx: &Ctx) -> Response {
    let json_data = {
        let st = ctx.state.lock().unwrap();
        serde_json::to_string(&st.events).unwrap_or_else(|_| "[]".to_string())
    };
    Response::ok_json(json_data)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::sync::{Arc, Mutex};

    use crate::state::DiscoveryState;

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
}
