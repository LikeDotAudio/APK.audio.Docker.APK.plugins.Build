// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The three state changes: start, polite stop, merciless execute.

use std::path::Path;
use std::process::Command;

use super::inspect::{inspect_container, name_candidates};
use super::keep::{recreate_from_snapshot, save_snapshot};
use super::socket::{docker_socket_request, DOCKER_SOCKET};

pub(in crate::launcher) fn start_container(compose_file: &Path, service_name: &str, container_name: &str) -> bool {
    // 1. If container exists, try starting it over socket
    if Path::new(DOCKER_SOCKET).exists() {
        match docker_socket_request("POST", &format!("/containers/{container_name}/start"), None) {
            Some((204 | 304, _)) => return true,
            // Gone: executed earlier. Raise it from what was kept.
            Some((404, _)) if recreate_from_snapshot(container_name) => return true,
            _ => {}
        }
    }

    // 2. Use docker compose up -d
    let compose_str = compose_file.to_string_lossy().to_string();
    let res = Command::new("docker")
        .args(["compose", "-f", &compose_str, "up", "-d", service_name])
        .status();

    match res {
        Ok(code) if code.success() => true,
        _ => {
            // 3. Last resort: docker start
            let start_res = Command::new("docker").args(["start", container_name]).status();
            matches!(start_res, Ok(c) if c.success())
        }
    }
}

/// The polite exit: SIGTERM, five seconds of grace, container kept on disk.
/// Used for plugins that have merely gone quiet.
pub(in crate::launcher) fn stop_container(container_name: &str) -> bool {
    if Path::new(DOCKER_SOCKET).exists() {
        if let Some((status, _)) =
            docker_socket_request("POST", &format!("/containers/{container_name}/stop?t=5"), None)
        {
            if status == 204 || status == 304 {
                return true;
            }
        }
    }

    let res = Command::new("docker")
        .args(["stop", "-t", "5", container_name])
        .status();
    matches!(res, Ok(c) if c.success())
}

/// The merciless exit: SIGKILL, then force-remove with its anonymous volumes.
/// No grace period, no corpse in `docker ps -a`, no stale state to resurrect.
/// Returns true once Docker no longer has the container at all.
pub(in crate::launcher) fn execute_container(container_name: &str) -> bool {
    // Kept first: removal is what makes a container unraisable from here.
    if Path::new(DOCKER_SOCKET).exists() {
        save_snapshot(container_name);
    }
    if Path::new(DOCKER_SOCKET).exists() {
        for name in name_candidates(container_name) {
            // SIGKILL first — a running-but-broken container does not get to
            // negotiate its own shutdown. 409 simply means it was not running.
            let _ = docker_socket_request(
                "POST",
                &format!("/containers/{name}/kill?signal=SIGKILL"),
                None,
            );
            if let Some((status, _)) =
                docker_socket_request("DELETE", &format!("/containers/{name}?force=true&v=true"), None)
            {
                // 204 removed, 404 already gone — either way the daemon has
                // answered and nothing is left to kill under this name.
                if status == 204 || status == 404 {
                    return !inspect_container(container_name).exists;
                }
            }
        }
    }

    for name in name_candidates(container_name) {
        let _ = Command::new("docker").args(["kill", "-s", "KILL", &name]).status();
        let res = Command::new("docker").args(["rm", "-f", "-v", &name]).status();
        if matches!(res, Ok(c) if c.success()) {
            return true;
        }
    }

    !inspect_container(container_name).exists
}
