// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! 3a. ALWAYS-ON LISTENERS. On an AES67 bench PTP and SAP are
//!     the two things worth hearing the instant they arrive, and
//!     a listener idled out cannot hear the packet that would
//!     have raised it. Refreshed every tick like traffic, so the
//!     reaper never takes them and a death still gets its grave.
//!     OSC is the third for the same reason: apk-osc is a UDP
//!     receiver and nothing on the wire touches "osc", so the
//!     reaper stopped it 300s after every start and nothing ever
//!     raised it again (Plugin-OSC Exited 137, 2026-10-27).

use super::super::context::Ctx;
use serde_json::json;

pub(super) fn keep_raised(ctx: &Ctx) {
    for service in std::env::var("APK_ALWAYS_ON_PLUGINS")
        .unwrap_or_else(|_| "ptp,sap,osc".to_string())
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let ev_opt = ctx.launcher.lock().unwrap().on_traffic_seen(service, "always on (APK_ALWAYS_ON_PLUGINS)");
        if let Some(ev) = ev_opt {
            ctx.reporter.publish_lifecycle(&ev.service_name, &ev.container_name, ev.action, &ev.reason);
            ctx.state.lock().unwrap().add_event("launcher", service, &format!("Launched always-on container {}", ev.container_name), json!({"service": ev.service_name, "action": ev.action}));
        }
    }
}
