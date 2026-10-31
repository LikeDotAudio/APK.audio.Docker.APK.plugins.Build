// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The three state changes: start, polite stop, merciless execute.

use std::path::Path;

use super::cli;
use super::inspect::{inspect_container, name_candidates};
use super::socket::docker_request;

/// Ask DockTor to raise an executed container from the inspect it kept.
/// The daemon itself has no such call (a bare-host run answers 404 here and
/// falls through to the CLI below).
fn recreate(container_name: &str) -> bool {
    match docker_request("POST", &format!("/apk/recreate/{container_name}")) {
        Some((204, _)) => {
            println!("♻️  [LAUNCHER] DockTor recreated {container_name} from its kept config");
            true
        }
        Some((404, _)) | None => false,
        Some((code, reply)) => {
            eprintln!("⚠️ [LAUNCHER] DockTor could not recreate {container_name} ({code}): {}", reply.trim());
            false
        }
    }
}

pub(in crate::launcher) fn start_container(compose_file: &Path, service_name: &str, container_name: &str) -> bool {
    // 1. If container exists, start it (socket, or DockTor over the bus).
    match docker_request("POST", &format!("/containers/{container_name}/start")) {
        Some((204 | 304, _)) => return true,
        // Gone: executed earlier. DockTor kept its inspect when it executed
        // it and raises it again — the engine sends no create body.
        Some((404, _)) if recreate(container_name) => return true,
        _ => {}
    }

    // 2. Use docker compose up -d — only where there is a CLI (cli.rs).
    let compose_str = compose_file.to_string_lossy().to_string();
    let Some(mut compose) = cli::docker() else { return false };
    let res = compose
        .args(["compose", "-f", &compose_str, "up", "-d", service_name])
        .status();

    match res {
        Ok(code) if code.success() => true,
        _ => {
            // 3. Last resort: docker start
            let start_res = cli::docker().map(|mut c| c.args(["start", container_name]).status());
            matches!(start_res, Some(Ok(c)) if c.success())
        }
    }
}

/// The polite exit: SIGTERM, five seconds of grace, container kept on disk.
/// Used for plugins that have merely gone quiet.
pub(in crate::launcher) fn stop_container(container_name: &str) -> bool {
    if let Some((status, _)) = docker_request("POST", &format!("/containers/{container_name}/stop?t=5")) {
        if status == 204 || status == 304 {
            return true;
        }
    }

    let res = cli::docker().map(|mut c| c.args(["stop", "-t", "5", container_name]).status());
    matches!(res, Some(Ok(c)) if c.success())
}

/// The merciless exit: SIGKILL, then force-remove with its anonymous volumes.
/// No grace period, no corpse in `docker ps -a`, no stale state to resurrect.
/// Returns true once Docker no longer has the container at all.
pub(in crate::launcher) fn execute_container(container_name: &str) -> bool {
    // NOTHING KEPT HERE: DockTor keeps the inspect itself, on the DELETE
    // below, where only it can write it (MANAGER.Docktor docker_bus.py).
    {
        for name in name_candidates(container_name) {
            // SIGKILL first — a running-but-broken container does not get to
            // negotiate its own shutdown. 409 simply means it was not running.
            let _ = docker_request("POST", &format!("/containers/{name}/kill?signal=SIGKILL"));
            if let Some((status, _)) = docker_request("DELETE", &format!("/containers/{name}?force=true&v=true"))
            {
                // 204 removed, 404 already gone — either way the daemon has
                // answered and nothing is left to kill under this name.
                if status == 204 || status == 404 {
                    return !inspect_container(container_name).exists;
                }
            }
        }
    }

    if cli::docker().is_some() {
        for name in name_candidates(container_name) {
            let _ = cli::docker().map(|mut c| c.args(["kill", "-s", "KILL", &name]).status());
            let res = cli::docker().map(|mut c| c.args(["rm", "-f", "-v", &name]).status());
            if matches!(res, Some(Ok(c)) if c.success()) {
                return true;
            }
        }
    }

    !inspect_container(container_name).exists
}
