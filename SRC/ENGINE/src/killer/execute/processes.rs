// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Kill a service's host processes with `pkill -9`.

use std::process::Command;

use super::super::naming::process_patterns_for_service;

/// Shut off matching host processes with SIGKILL (pkill -9).
pub fn shut_off_host_processes(service_name: &str) -> bool {
    if service_name.eq_ignore_ascii_case("discovery") {
        return false;
    }
    let patterns = process_patterns_for_service(service_name);
    let mut terminated = false;

    for pat in &patterns {
        let res = Command::new("pkill")
            .args(["-9", "-f", pat])
            .output();
        if let Ok(out) = res {
            if out.status.success() {
                println!("🛑 [KILLER] Shut off host process matching '{}'", pat);
                terminated = true;
            }
        }
    }
    terminated
}
