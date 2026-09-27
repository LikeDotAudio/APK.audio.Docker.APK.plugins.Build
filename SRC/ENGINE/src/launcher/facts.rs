// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! What Docker says about a container, and which states count as death.

use serde::{Deserialize, Serialize};

/// How many restarts inside the watchdog's view before a container counts as
/// crash-looping rather than merely restarting.
pub(super) const RESTART_LOOP_THRESHOLD: i64 = 3;

/// What Docker actually says about a container, as opposed to what we hoped.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ContainerFacts {
    pub exists: bool,
    pub running: bool,
    /// created | running | paused | restarting | removing | exited | dead
    pub status: String,
    pub exit_code: i64,
    pub oom_killed: bool,
    pub error: String,
    pub restart_count: i64,
    /// none | starting | healthy | unhealthy
    pub health: String,
    pub finished_at: String,
    /// Docker's `State.StartedAt` (RFC 3339, UTC). The idle reaper's floor: a
    /// container cannot have been quiet for longer than it has been running.
    pub started_at: String,
}

impl ContainerFacts {
    pub(super) fn gone() -> Self {
        Self {
            exists: false,
            running: false,
            status: "absent".to_string(),
            health: "none".to_string(),
            ..Default::default()
        }
    }

    /// A container Docker is still holding on to, but which is no longer doing
    /// its job. Anything true here earns a SIGKILL and a force-remove.
    pub fn death_reason(&self) -> Option<String> {
        if !self.exists {
            return Some("container vanished from Docker".to_string());
        }
        match self.status.as_str() {
            "exited" => Some(format!(
                "container exited (code {}{}{})",
                self.exit_code,
                if self.oom_killed { ", OOM-killed" } else { "" },
                if self.error.is_empty() {
                    String::new()
                } else {
                    format!(", {}", self.error)
                }
            )),
            "dead" => Some("container in dead state".to_string()),
            "paused" => Some("container paused — not serving".to_string()),
            "removing" => Some("container being removed".to_string()),
            "restarting" if self.restart_count >= RESTART_LOOP_THRESHOLD => Some(format!(
                "restart loop ({} restarts)",
                self.restart_count
            )),
            _ if self.health == "unhealthy" => {
                Some(format!("healthcheck unhealthy ({} restarts)", self.restart_count))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_death_reason_classifies_docker_state() {
        // Healthy and running is not a death.
        let alive = ContainerFacts {
            exists: true,
            running: true,
            status: "running".to_string(),
            health: "healthy".to_string(),
            ..Default::default()
        };
        assert!(alive.death_reason().is_none());

        // A container that is gone is dead.
        assert!(ContainerFacts::gone().death_reason().is_some());

        // Non-zero exit is dead, and the code is carried in the reason.
        let exited = ContainerFacts {
            exists: true,
            running: false,
            status: "exited".to_string(),
            exit_code: 137,
            health: "none".to_string(),
            ..Default::default()
        };
        let reason = exited.death_reason().expect("exited is a death");
        assert!(reason.contains("137"), "reason carries exit code: {reason}");

        // Exit 0 is still a death — a plugin that returns has stopped serving.
        let clean_exit = ContainerFacts {
            exists: true,
            status: "exited".to_string(),
            health: "none".to_string(),
            ..Default::default()
        };
        assert!(clean_exit.death_reason().is_some());

        // Unhealthy while running is a death.
        let sick = ContainerFacts {
            exists: true,
            running: true,
            status: "running".to_string(),
            health: "unhealthy".to_string(),
            restart_count: 2,
            ..Default::default()
        };
        assert!(sick.death_reason().unwrap().contains("unhealthy"));

        // One restart is a hiccup; a loop is a death.
        let hiccup = ContainerFacts {
            exists: true,
            status: "restarting".to_string(),
            health: "none".to_string(),
            restart_count: 1,
            ..Default::default()
        };
        assert!(hiccup.death_reason().is_none());
        let looping = ContainerFacts {
            exists: true,
            status: "restarting".to_string(),
            health: "none".to_string(),
            restart_count: RESTART_LOOP_THRESHOLD,
            ..Default::default()
        };
        assert!(looping.death_reason().unwrap().contains("restart loop"));
    }
}
