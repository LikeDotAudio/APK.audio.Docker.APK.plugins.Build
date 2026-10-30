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
//!     MILAN is the fourth: AVDECC is Layer 2, the engine has no
//!     socket that hears it, so only apk-milan can — and the
//!     reaper took it 300s after every start while a Milan entity
//!     sat on enp5s0f0 (Plugin-MILAN Exited 137, 2026-10-27).
//!     The list itself is `launcher::always_on_services`.

use super::super::context::Ctx;
use serde_json::json;

pub(super) fn keep_raised(ctx: &Ctx) {
    for service in crate::launcher::always_on_services() {
        let service = service.as_str();
        let ev_opt = ctx.launcher.lock().unwrap().on_traffic_seen(service, "always on (APK_ALWAYS_ON_PLUGINS)");
        if let Some(ev) = ev_opt {
            ctx.reporter.publish_lifecycle(&ev.service_name, &ev.container_name, ev.action, &ev.reason);
            ctx.state.lock().unwrap().add_event("launcher", service, &format!("Launched always-on container {}", ev.container_name), json!({"service": ev.service_name, "action": ev.action}));
        }
    }
}
