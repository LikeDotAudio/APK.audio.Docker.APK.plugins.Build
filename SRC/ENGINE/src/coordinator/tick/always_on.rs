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

use super::super::context::Ctx;
use serde_json::json;

/// The listeners kept raised when `APK_ALWAYS_ON_PLUGINS` is unset.
const DEFAULT_ALWAYS_ON: &str = "ptp,sap,osc,milan";

/// The service names to keep raised: the env list, else the default.
fn always_on(raw: Option<String>) -> Vec<String> {
    raw.unwrap_or_else(|| DEFAULT_ALWAYS_ON.to_string())
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

pub(super) fn keep_raised(ctx: &Ctx) {
    for service in always_on(std::env::var("APK_ALWAYS_ON_PLUGINS").ok()) {
        let service = service.as_str();
        let ev_opt = ctx.launcher.lock().unwrap().on_traffic_seen(service, "always on (APK_ALWAYS_ON_PLUGINS)");
        if let Some(ev) = ev_opt {
            ctx.reporter.publish_lifecycle(&ev.service_name, &ev.container_name, ev.action, &ev.reason);
            ctx.state.lock().unwrap().add_event("launcher", service, &format!("Launched always-on container {}", ev.container_name), json!({"service": ev.service_name, "action": ev.action}));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::always_on;

    #[test]
    fn the_listeners_no_wire_can_raise_are_always_on_by_default() {
        let d = always_on(None);
        for s in ["ptp", "sap", "osc", "milan"] {
            assert!(d.iter().any(|x| x == s), "{s} must be always on: nothing on the wire raises it");
        }
    }

    #[test]
    fn the_env_list_replaces_the_default() {
        assert_eq!(always_on(Some(" ptp , ,milan".into())), vec!["ptp", "milan"]);
    }
}
