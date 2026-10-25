// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! What the gate lets through: exact method, exact path shape, exact query
//! keys, and a plugin-shaped container name. Everything else is a 403.

/// What one request is allowed to become.
#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    /// Forward to the daemon as is. `snapshot_first` names the container whose
    /// inspect is kept before the call (the DELETE that executes it).
    Forward { snapshot_first: Option<String> },
    /// The gate's own call: raise `name` from the inspect it kept.
    Recreate(String),
    /// The gate's own liveness: the daemon answers `/_ping`.
    Health,
    /// 403, and why.
    Deny(String),
}

/// This gate's own container: plugin-shaped by prefix, and still never the
/// engine's to stop, kill, delete or raise.
pub const GATE_CONTAINER: &str = "APK-Docker-Gate";

/// `^(Plugin-|APK-|apk-)[A-Za-z0-9_.-]+$`, at most 128 bytes — the names the
/// engine's launcher manages, and only those (never [`GATE_CONTAINER`]).
pub fn plugin_name(name: &str) -> bool {
    if name == GATE_CONTAINER {
        return false;
    }
    let rest = ["Plugin-", "APK-", "apk-"].iter().find_map(|p| name.strip_prefix(p));
    name.len() <= 128
        && rest.is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b)))
}

/// Every `k=v` pair of a query string, or None if one is malformed.
fn pairs(query: &str) -> Option<Vec<(&str, &str)>> {
    if query.is_empty() {
        return Some(Vec::new());
    }
    query.split('&').map(|kv| kv.split_once('=')).collect()
}

/// The query carries only `allowed` keys, each value passing its check.
fn query_ok(query: &str, allowed: &[(&str, fn(&str) -> bool)]) -> bool {
    let Some(pairs) = pairs(query) else { return false };
    pairs.iter().all(|(k, v)| allowed.iter().any(|(key, ok)| key == k && ok(v)))
}

fn digits(v: &str) -> bool {
    !v.is_empty() && v.len() <= 4 && v.bytes().all(|b| b.is_ascii_digit())
}
fn signal(v: &str) -> bool {
    !v.is_empty() && v.len() <= 12 && v.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}
fn boolean(v: &str) -> bool {
    v == "true" || v == "false" || v == "1" || v == "0"
}

/// Decide one request from its method and request target.
pub fn decide(method: &str, target: &str) -> Decision {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let deny = |why: &str| Decision::Deny(format!("{method} {target}: {why}"));
    let segments: Vec<&str> = path.strip_prefix('/').unwrap_or("").split('/').collect();
    match (method, segments.as_slice()) {
        ("GET", ["apk", "health"]) if query.is_empty() => Decision::Health,
        ("POST", ["apk", "recreate", name]) if query.is_empty() => {
            if plugin_name(name) { Decision::Recreate(name.to_string()) } else { deny("not a plugin container name") }
        }
        (_, ["containers", name, ..]) if !plugin_name(name) => deny("not a plugin container name"),
        ("GET", ["containers", _, "json"]) if query.is_empty() => Decision::Forward { snapshot_first: None },
        ("POST", ["containers", _, "start"]) if query.is_empty() => Decision::Forward { snapshot_first: None },
        ("POST", ["containers", _, "stop"]) if query_ok(query, &[("t", digits)]) => {
            Decision::Forward { snapshot_first: None }
        }
        ("POST", ["containers", _, "kill"]) if query_ok(query, &[("signal", signal)]) => {
            Decision::Forward { snapshot_first: None }
        }
        ("DELETE", ["containers", name]) if query_ok(query, &[("force", boolean), ("v", boolean)]) => {
            Decision::Forward { snapshot_first: Some(name.to_string()) }
        }
        _ => deny("not one of the calls the engine makes"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn forwards(m: &str, t: &str) -> bool {
        matches!(decide(m, t), Decision::Forward { .. })
    }

    #[test]
    fn the_five_engine_calls_pass_for_plugin_names() {
        assert!(forwards("GET", "/containers/Plugin-PTP/json"));
        assert!(forwards("POST", "/containers/Plugin-PTP/start"));
        assert!(forwards("POST", "/containers/APK-Discovery-Engine/stop?t=5"));
        assert!(forwards("POST", "/containers/apk-chromecast-44.44.44.151/kill?signal=SIGKILL"));
        assert_eq!(
            decide("DELETE", "/containers/Plugin-PTP?force=true&v=true"),
            Decision::Forward { snapshot_first: Some("Plugin-PTP".into()) }
        );
        assert_eq!(decide("POST", "/apk/recreate/Plugin-PTP"), Decision::Recreate("Plugin-PTP".into()));
        assert_eq!(decide("GET", "/apk/health"), Decision::Health);
    }

    #[test]
    fn everything_else_is_refused() {
        for (m, t) in [
            ("GET", "/images/json"),
            ("GET", "/containers/json"),
            ("POST", "/containers/create?name=Plugin-PTP"),
            ("POST", "/containers/Plugin-PTP/exec"),
            ("GET", "/containers/Broker-Mosquitto/json"),
            ("POST", "/containers/Broker-Mosquitto/stop?t=5"),
            ("DELETE", "/containers/Node-BareMetal?force=true"),
            ("POST", "/containers/PLUGIN-PTP/start"),
            ("POST", "/containers/Plugin-PTP/stop?t=5&signal=KILL"),
            ("POST", "/containers/Plugin-PTP/kill?signal=$(reboot)"),
            ("GET", "/v1.47/containers/Plugin-PTP/json"),
            ("POST", "/apk/recreate/Broker-Mosquitto"),
            ("GET", "/containers/Plugin-PTP/json?size=1"),
            ("PUT", "/containers/Plugin-PTP/archive"),
            ("GET", "/containers/Plugin-/json"),
            ("GET", "/containers/Plugin-a%2F..%2Fx/json"),
        ] {
            assert!(matches!(decide(m, t), Decision::Deny(_)), "{m} {t} must be refused");
        }
    }

    #[test]
    fn plugin_names_are_the_three_prefixes_and_docker_name_bytes() {
        assert!(plugin_name("Plugin-SOUNDCARD_IN") && plugin_name("APK-Discovery-Engine") && plugin_name("apk-ptp-x.y_z"));
        assert!(!plugin_name("plugin-ptp") && !plugin_name("Broker-Mosquitto") && !plugin_name("apk-"));
        assert!(!plugin_name("apk-a/b") && !plugin_name(&format!("apk-{}", "x".repeat(130))));
        assert!(!plugin_name(GATE_CONTAINER), "the gate is not the engine's to kill");
    }
}
