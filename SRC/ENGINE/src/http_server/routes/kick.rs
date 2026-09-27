// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Kicking a supervised plugin alive by hand.

use super::super::context::Ctx;
use super::super::request::Request;
use super::super::response::Response;
use crate::launcher::KickOutcome;

/// KICK a supervised plugin alive by hand. The supervisor only launches
/// a plugin when the wire asks for it; this is the dashboard's override —
/// a person saying "bring it up now" — so it bypasses the traffic
/// requirement and the grave. The reply says what happened per row.
/// `POST /api/kick`.
pub(in crate::http_server) fn kick(req: &Request, ctx: &Ctx) -> Response {
    let (state, launcher) = (&ctx.state, &ctx.launcher);
    let service = req.param("service");
    if service.is_empty() {
        let resp = serde_json::json!({ "kicked": false, "note": "No service was named." });
        return Response::json(400, "Bad Request", resp.to_string());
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
    Response::json(code, reason, resp.to_string())
}
