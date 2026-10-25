// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Reading a container's state — the socket first, the CLI only when the
//! socket is not there — into `ContainerFacts`.

use std::path::Path;

use super::cli;
use super::socket::{docker_socket, docker_socket_request};
use crate::launcher::facts::ContainerFacts;

pub(super) fn name_candidates(container_name: &str) -> [String; 2] {
    [container_name.to_string(), container_name.to_uppercase()]
}

/// Ask Docker what it really knows about a container. Never lies by omission:
/// a container Docker has never heard of comes back as `ContainerFacts::gone()`.
pub(in crate::launcher) fn inspect_container(container_name: &str) -> ContainerFacts {
    // 1. Docker Unix socket — the authoritative, no-fork path.
    if Path::new(docker_socket()).exists() {
        let mut socket_answered = false;
        for name in name_candidates(container_name) {
            if let Some((status, body)) =
                docker_socket_request("GET", &format!("/containers/{name}/json"), None)
            {
                socket_answered = true;
                if status == 200 {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(&body) {
                        return facts_from_inspect(&val);
                    }
                }
            }
        }
        // The daemon answered and does not have it. That is an answer, not a
        // failure — do not fork the CLI to ask the same daemon again. The
        // watchdog inspects every plugin on every tick, so a fallback here
        // would mean dozens of processes a minute for containers we already
        // know are gone.
        if socket_answered {
            return ContainerFacts::gone();
        }
    }

    // 2. CLI fallback, only when the socket is missing or unreachable — and
    //    only where there is a CLI (cli.rs; the image has none).
    if cli::docker().is_none() {
        return ContainerFacts::gone();
    }
    for name in name_candidates(container_name) {
        let Some(mut docker) = cli::docker() else { break };
        let out = docker
            .args([
                "inspect",
                "-f",
                "{{.State.Status}}|{{.State.Running}}|{{.State.ExitCode}}|{{.State.OOMKilled}}|{{.RestartCount}}|{{if .State.Health}}{{.State.Health.Status}}{{else}}none{{end}}|{{.State.FinishedAt}}|{{.State.StartedAt}}|{{.State.Error}}",
                &name,
            ])
            .output();
        if let Ok(res) = out {
            if !res.status.success() {
                continue;
            }
            let text = String::from_utf8_lossy(&res.stdout).trim().to_string();
            // splitn: the error text is last and may itself carry a '|'.
            let f: Vec<&str> = text.splitn(9, '|').collect();
            if f.len() >= 9 {
                return ContainerFacts {
                    exists: true,
                    running: f[1] == "true",
                    status: f[0].to_string(),
                    exit_code: f[2].parse().unwrap_or(0),
                    oom_killed: f[3] == "true",
                    error: f[8].to_string(),
                    restart_count: f[4].parse().unwrap_or(0),
                    health: f[5].to_string(),
                    finished_at: f[6].to_string(),
                    started_at: f[7].to_string(),
                };
            }
        }
    }

    ContainerFacts::gone()
}

fn facts_from_inspect(val: &serde_json::Value) -> ContainerFacts {
    let state = val.pointer("/State");
    let get_str = |ptr: &str| -> String {
        state
            .and_then(|s| s.pointer(ptr))
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string()
    };
    ContainerFacts {
        exists: true,
        running: state
            .and_then(|s| s.pointer("/Running"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        status: {
            let s = get_str("/Status");
            if s.is_empty() { "unknown".to_string() } else { s }
        },
        exit_code: state
            .and_then(|s| s.pointer("/ExitCode"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        oom_killed: state
            .and_then(|s| s.pointer("/OOMKilled"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        error: get_str("/Error"),
        restart_count: val
            .pointer("/RestartCount")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        health: {
            let h = get_str("/Health/Status");
            if h.is_empty() { "none".to_string() } else { h }
        },
        finished_at: get_str("/FinishedAt"),
        started_at: get_str("/StartedAt"),
    }
}
