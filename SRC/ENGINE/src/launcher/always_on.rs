// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! WHICH PLUGINS ARE ALWAYS ON. One list, read by the tick that keeps them
//! raised (`coordinator/tick/always_on.rs`) and by the status row that says
//! so (`always_on` in `/api/status` plugins[]), so a reader can tell a parked
//! on-demand plugin from an always-on one the reaper wrongly took
//! (LOOSE--apk-scripts-smokepy-checkcontainer-counts). Why each default is
//! here is told at the tick.

/// The listeners kept raised when `APK_ALWAYS_ON_PLUGINS` is unset.
const DEFAULT_ALWAYS_ON: &str = "ptp,sap,osc,milan";

/// The service names to keep raised: the env list, else the default.
pub(crate) fn always_on(raw: Option<String>) -> Vec<String> {
    raw.unwrap_or_else(|| DEFAULT_ALWAYS_ON.to_string())
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

/// This engine's list, from its environment.
pub(crate) fn always_on_services() -> Vec<String> {
    always_on(std::env::var("APK_ALWAYS_ON_PLUGINS").ok())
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
