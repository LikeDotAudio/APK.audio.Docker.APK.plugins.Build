// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Keeping an executed container's inspect, and the create body that raises
//! it again. Moved here from the engine (launcher/docker/keep.rs): the kept
//! file is what a `create` is built from, so it lives where only the gate can
//! write it — its own volume, never one the engine mounts. The engine asks
//! for a recreate by name and never sends a body.

use std::path::{Path, PathBuf};

/// Where `name`'s inspect is kept, under `dir`.
pub fn snapshot_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.json"))
}

/// The body of a `POST /containers/create` that rebuilds a container from its
/// inspect: the same image, command, env, labels, healthcheck, mounts,
/// capabilities, devices and networks. `None` for anything not an inspect.
pub fn create_body_from_inspect(inspect: &serde_json::Value) -> Option<serde_json::Value> {
    let mut body = inspect.get("Config")?.as_object()?.clone();
    let host = inspect.get("HostConfig")?.clone();
    let mode = host.get("NetworkMode").and_then(|m| m.as_str()).unwrap_or("").to_string();
    body.insert("HostConfig".into(), host);
    // A user-defined network needs its endpoint (and the compose aliases the
    // other containers resolve it by); host/none/container: take none.
    let shared = mode == "host" || mode == "none" || mode.starts_with("container:");
    if !shared {
        if let Some(nets) = inspect.pointer("/NetworkSettings/Networks").and_then(|n| n.as_object()) {
            let endpoints: serde_json::Map<String, serde_json::Value> = nets
                .iter()
                .map(|(name, ep)| {
                    let aliases = ep.get("Aliases").cloned().unwrap_or(serde_json::Value::Null);
                    (name.clone(), serde_json::json!({ "Aliases": aliases }))
                })
                .collect();
            body.insert("NetworkingConfig".into(), serde_json::json!({ "EndpointsConfig": endpoints }));
        }
    }
    Some(serde_json::Value::Object(body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_create_body_carries_config_host_and_network_endpoints() {
        let inspect = serde_json::json!({
            "Config": {"Image": "apk-plugins:local", "Cmd": ["apk-ravenna"], "Env": ["MQTT_HOST=127.0.0.1"]},
            "HostConfig": {"NetworkMode": "apk-audio_default", "CapAdd": ["NET_RAW"]},
            "NetworkSettings": {"Networks": {"apk-audio_default": {"Aliases": ["ravenna"], "IPAddress": "172.18.0.9"}}}
        });
        let b = create_body_from_inspect(&inspect).unwrap();
        assert_eq!(b["Image"], "apk-plugins:local");
        assert_eq!(b["HostConfig"]["CapAdd"][0], "NET_RAW");
        assert_eq!(b["NetworkingConfig"]["EndpointsConfig"]["apk-audio_default"]["Aliases"][0], "ravenna");
        assert!(b["NetworkingConfig"]["EndpointsConfig"]["apk-audio_default"].get("IPAddress").is_none());

        let host = serde_json::json!({"Config": {"Image": "x"}, "HostConfig": {"NetworkMode": "host"},
            "NetworkSettings": {"Networks": {"host": {}}}});
        assert!(create_body_from_inspect(&host).unwrap().get("NetworkingConfig").is_none());
        assert!(create_body_from_inspect(&serde_json::json!({"message": "No such container"})).is_none());
    }
}
