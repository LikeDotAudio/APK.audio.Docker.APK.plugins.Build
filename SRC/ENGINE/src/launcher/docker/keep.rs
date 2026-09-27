// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Keeping an executed container's inspect, and raising the container again from it.

use std::path::{Path, PathBuf};

use super::socket::docker_socket_request;

/// Where an executed container's `docker inspect` is kept, so it can be
/// raised again. On the logs volume because it must outlive this engine's own
/// container, which is recreated on every rebuild.
fn snapshot_path(container_name: &str) -> PathBuf {
    let dir = std::env::var("APK_CONTAINER_SNAPSHOT_DIR").unwrap_or_else(|_| "/logs/container-snapshots".to_string());
    Path::new(&dir).join(format!("{container_name}.json"))
}

/// Keep what Docker knows about a container, just before it is removed.
pub(super) fn save_snapshot(container_name: &str) {
    if let Some((200, body)) = docker_socket_request("GET", &format!("/containers/{container_name}/json"), None) {
        let path = snapshot_path(container_name);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = std::fs::write(&path, body) {
            eprintln!("⚠️ [LAUNCHER] could not keep {container_name}'s config at {}: {e}", path.display());
        }
    }
}

/// The body of a `POST /containers/create` that rebuilds a container from its
/// inspect: the same image, command, env, labels, healthcheck, mounts,
/// capabilities, devices and networks. `None` for anything not an inspect.
pub(in crate::launcher) fn create_body_from_inspect(inspect: &serde_json::Value) -> Option<serde_json::Value> {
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

/// Raise an executed container from its kept inspect. The engine has neither
/// a compose file nor a docker CLI in its image, so without this an executed
/// plugin read "absent" for good and every kick of it failed.
pub(super) fn recreate_from_snapshot(container_name: &str) -> bool {
    let Ok(text) = std::fs::read_to_string(snapshot_path(container_name)) else { return false };
    let Some(body) = serde_json::from_str::<serde_json::Value>(&text).ok().as_ref().and_then(create_body_from_inspect) else {
        return false;
    };
    let body = body.to_string();
    match docker_socket_request("POST", &format!("/containers/create?name={container_name}"), Some(&body)) {
        Some((201, _)) => {
            println!("♻️  [LAUNCHER] recreated {container_name} from its kept config");
            matches!(
                docker_socket_request("POST", &format!("/containers/{container_name}/start"), None),
                Some((204 | 304, _))
            )
        }
        Some((code, reply)) => {
            eprintln!("⚠️ [LAUNCHER] could not recreate {container_name} ({code}): {}", reply.trim());
            false
        }
        None => false,
    }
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
