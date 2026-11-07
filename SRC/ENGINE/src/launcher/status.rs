// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The dashboard's and `state.rs`'s view of every supervised target.

use serde::{Deserialize, Serialize};
use std::time::Instant;

use super::registry::Launcher;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginStatusSnapshot {
    pub service_name: String,
    pub container_name: String,
    pub is_active: bool,
    /// Kept raised every tick (declared `always-on` — declared.rs). Exited and `true`
    /// is down; exited and `false` may be an on-demand plugin parked idle.
    pub always_on: bool,
    pub last_seen_secs_ago: Option<u64>,
    pub uptime_secs: Option<u64>,
    /// Docker's own word on the container, refreshed every watchdog pass.
    pub docker_status: String,
    pub health: String,
    pub restart_count: i64,
    pub exit_code: i64,
    /// How many times this plugin has been killed for being dead.
    pub deaths: u64,
    pub last_death_reason: Option<String>,
    /// Seconds left before a killed plugin may be launched again.
    pub grave_secs_remaining: Option<u64>,
    /// Who raises it: `engine` (on-sighting / always-on, supervised here) or
    /// `compose` (started with the stack; the engine only reports it).
    pub raised_by: String,
}

impl Launcher {
    pub fn status_snapshot(&self) -> Vec<PluginStatusSnapshot> {
        let now = Instant::now();
        let always_on = self.always_on();
        let mut list = Vec::new();
        for target in self.plugins.values() {
            let last_seen_secs_ago = target.last_seen.map(|t| now.duration_since(t).as_secs());
            let uptime_secs = if target.is_active {
                target.launched_at.map(|t| now.duration_since(t).as_secs())
            } else {
                None
            };
            let grave_secs_remaining = target.grave_until.and_then(|g| {
                if g > now {
                    Some(g.duration_since(now).as_secs())
                } else {
                    None
                }
            });
            list.push(PluginStatusSnapshot {
                service_name: target.service_name.clone(),
                container_name: target.container_name.clone(),
                is_active: target.is_active,
                always_on: always_on.iter().any(|s| *s == target.service_name),
                last_seen_secs_ago,
                uptime_secs,
                docker_status: target.facts.status.clone(),
                health: target.facts.health.clone(),
                restart_count: target.facts.restart_count,
                exit_code: target.facts.exit_code,
                deaths: target.deaths,
                last_death_reason: target.last_death_reason.clone(),
                grave_secs_remaining,
                raised_by: "engine".to_string(),
            });
        }
        // The compose-raised plugins (VISA, PING, NETGEAR, …): a row each, so
        // a running plugin is never missing from the list just because the
        // engine is not the one that starts it (owner, 2026-11-07).
        for decl in self.declared.values().filter(|d| !d.raise.supervised()) {
            let facts = self.observed.get(&decl.service).cloned().unwrap_or_default();
            list.push(PluginStatusSnapshot {
                service_name: decl.service.clone(),
                container_name: decl.container_name.clone(),
                is_active: facts.running,
                always_on: false,
                last_seen_secs_ago: None,
                uptime_secs: None,
                docker_status: if facts.exists { facts.status.clone() } else { "absent".to_string() },
                health: facts.health.clone(),
                restart_count: facts.restart_count,
                exit_code: facts.exit_code,
                deaths: 0,
                last_death_reason: None,
                grave_secs_remaining: None,
                raised_by: "compose".to_string(),
            });
        }
        list.sort_by(|a, b| a.service_name.cmp(&b.service_name));
        list
    }
}

#[cfg(test)]
mod tests {
    use super::super::facts::ContainerFacts;
    use super::super::test_support::fake_launcher;
    use std::time::{Duration, Instant};

    #[test]
    fn test_status_snapshot_carries_liveness_columns() {
        let (mut launcher, docker) = fake_launcher(300, 60);
        docker.set(
            "Plugin-PTP",
            ContainerFacts {
                exists: true,
                running: true,
                status: "running".to_string(),
                health: "healthy".to_string(),
                restart_count: 4,
                ..Default::default()
            },
        );
        launcher.on_traffic_seen("ptp", "PTP packet");
        if let Some(target) = launcher.plugins.get_mut("ptp") {
            target.deaths = 2;
            target.last_death_reason = Some("container exited (code 1)".to_string());
            target.grave_until = Some(Instant::now() + Duration::from_secs(30));
        }

        let snap = launcher.status_snapshot();
        let ptp = snap.iter().find(|p| p.service_name == "ptp").unwrap();
        assert_eq!(ptp.docker_status, "running");
        assert_eq!(ptp.health, "healthy");
        assert_eq!(ptp.restart_count, 4);
        assert_eq!(ptp.deaths, 2);
        assert!(ptp.last_death_reason.is_some());
        assert!(ptp.grave_secs_remaining.unwrap() <= 30);
    }

    /// A plugin compose starts is still a plugin: it gets a row, marked as
    /// compose's, with Docker's word on it from the watchdog pass.
    #[test]
    fn compose_raised_plugins_are_listed_too() {
        let (mut launcher, docker) = fake_launcher(300, 60);
        docker.set("Plugin-DNSSD", ContainerFacts { exists: true, running: true, status: "running".to_string(), ..Default::default() });
        launcher.watchdog();
        let snap = launcher.status_snapshot();
        let dnssd = snap.iter().find(|p| p.service_name == "dnssd").expect("dnssd listed");
        assert_eq!((dnssd.raised_by.as_str(), dnssd.is_active, dnssd.docker_status.as_str()), ("compose", true, "running"));
        let nmos_control = snap.iter().find(|p| p.service_name == "nmos-control").expect("nmos-control listed");
        assert_eq!(nmos_control.docker_status, "absent");
        assert!(snap.iter().filter(|p| p.raised_by == "engine").all(|p| p.service_name != "dnssd"));
    }

        /// The row says which plugins the tick keeps raised, so a reader (smoke.py)
    /// can tell a parked on-demand plugin from a wrongly reaped always-on one.
    #[test]
    fn the_row_says_whether_the_plugin_is_always_on() {
        let (launcher, _docker) = fake_launcher(300, 60);
        let always = launcher.always_on();
        assert!(always.contains(&"ptp".to_string()) && !always.contains(&"dante".to_string()));
        for row in launcher.status_snapshot() {
            assert_eq!(row.always_on, always.contains(&row.service_name), "{}", row.service_name);
        }
        let json = serde_json::to_value(launcher.status_snapshot()).unwrap();
        assert!(json.as_array().unwrap().iter().all(|r| r.get("raised_by").is_some()));
        assert!(json.as_array().unwrap().iter().all(|r| r.get("always_on").is_some()));
    }
}
