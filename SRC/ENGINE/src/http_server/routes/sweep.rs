// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Starting a sweep: the dashboard's, which revokes all trust first, and the
//! capture-point panel's, which does not.

use super::super::context::Ctx;
use super::super::request::Request;
use super::super::response::Response;
use crate::state::iso_now;

/// THE ENGINE'S SWEEP, for the capture-point panel (SweepStatus.jsx).
/// `GET /api/discovery/sweep`.
pub(in crate::http_server) fn status(_req: &Request, ctx: &Ctx) -> Response {
    let json_data = ctx.state.lock().unwrap().sweep_status_json().to_string();
    Response::ok_json(json_data)
}

/// SWEEP NOW from the panel: the engine's own circling pass, now.
/// Trust is NOT revoked — that is "Sweep Network Now" on the dashboard.
/// `POST /api/discovery/sweep`.
pub(in crate::http_server) fn now(_req: &Request, ctx: &Ctx) -> Response {
    let _ = ctx.trigger_tx.send(());
    let json_data = {
        let st = ctx.state.lock().unwrap();
        let mut v = st.sweep_status_json();
        v["trigger"] = serde_json::json!("request");
        v.to_string()
    };
    Response::ok_json(json_data)
}

/// "SWEEP NETWORK NOW" REVOKES ALL TRUST before it sweeps: everything
/// found so far is unverified at once (DiscoveryState::revoke_trust),
/// the circling loop resets the scanner's records and asks the VISA
/// hunter to rescan, and only what answers as itself comes back.
/// `POST /api/scan`, `/api/sweep`.
pub(in crate::http_server) fn revoke_and_sweep(_req: &Request, ctx: &Ctx) -> Response {
    let revoked = ctx.state.lock().unwrap().revoke_trust(crate::state::now_secs());
    let _ = ctx.trigger_tx.send(());
    let resp = serde_json::json!({
        "status": "sweep_triggered",
        "trust_revoked": revoked,
        "timestamp": iso_now(),
    });
    Response::ok_json(resp.to_string())
}
