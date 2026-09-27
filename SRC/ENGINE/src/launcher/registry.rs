// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Which plugins are supervised, and the state kept for each.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::docker::{Docker, RealDocker};
use super::facts::ContainerFacts;

#[derive(Debug)]
pub(super) struct PluginTarget {
    pub(super) service_name: String,
    pub(super) container_name: String,
    pub(super) is_active: bool,
    pub(super) last_seen: Option<Instant>,
    pub(super) launched_at: Option<Instant>,
    pub(super) facts: ContainerFacts,
    pub(super) deaths: u64,
    pub(super) last_death_reason: Option<String>,
    /// Set when a container is executed; no relaunch until this passes.
    pub(super) grave_until: Option<Instant>,
}

pub struct Launcher {
    pub(super) plugins: HashMap<String, PluginTarget>,
    pub(super) compose_path: PathBuf,
    pub(super) inactivity_timeout: Duration,
    pub(super) grave_period: Duration,
    pub(super) docker: Arc<dyn Docker>,
}

impl Launcher {
    pub fn with_grave(compose_path: PathBuf, inactivity_secs: u64, grave_secs: u64) -> Self {
        Self::with_docker(compose_path, inactivity_secs, grave_secs, Arc::new(RealDocker))
    }

    pub fn with_docker(
        compose_path: PathBuf,
        inactivity_secs: u64,
        grave_secs: u64,
        docker: Arc<dyn Docker>,
    ) -> Self {
        let mut launcher = Self {
            plugins: HashMap::new(),
            compose_path,
            inactivity_timeout: Duration::from_secs(inactivity_secs),
            grave_period: Duration::from_secs(grave_secs),
            docker,
        };

        // Register default plugins
        launcher.register("ptp", "Plugin-PTP");
        launcher.register("sap", "Plugin-SAP");
        launcher.register("dante", "Plugin-DANTE");
        launcher.register("ravenna", "Plugin-RAVENNA");
        launcher.register("nmos", "Plugin-NMOS");
        launcher.register("aes70", "Plugin-AES70");
        launcher.register("appletv", "Plugin-APPLETV");
        launcher.register("chromecast", "Plugin-CHROMECAST");
        launcher.register("printers", "Plugin-PRINTERS");
        launcher.register("midi", "Plugin-MIDI");
        launcher.register("osc", "Plugin-OSC");
        launcher.register("playstation", "Plugin-PLAYSTATION");
        launcher.register("milan", "Plugin-MILAN");
        // Raised by the engine's own sysfs watch (serial.rs), not the LAN: a
        // real serial port present on this machine is its traffic.
        launcher.register("serial_com", "Plugin-SERIAL_COM");
        // NOT PING either: it is an always-on sweep that no wire "touches", and
        // this launcher stops a registered plugin that goes untouched.
        // NOT VISA. It has no container of its own yet — it runs inside the
        // orchestrator in Node-BareMetal (APK:plugin:VISA's README, PLAN-3316.01
        // step 6.5) — so a `Plugin-VISA` target could only ever read "absent",
        // which the page showed as VISA being down while seven instruments were
        // answering. Nor may it point at Node-BareMetal: this launcher STOPS an
        // idle plugin, and idling out the orchestrator takes the bench with it.
        // Register it here the day it gets its own compose service.

        launcher
    }

    pub fn docker(&self) -> Arc<dyn Docker> {
        Arc::clone(&self.docker)
    }

    pub fn register(&mut self, service_name: &str, container_name: &str) {
        let facts = self.docker.inspect(container_name);
        let is_running = facts.running;
        self.plugins.insert(
            service_name.to_string(),
            PluginTarget {
                service_name: service_name.to_string(),
                container_name: container_name.to_string(),
                is_active: is_running,
                last_seen: if is_running { Some(Instant::now()) } else { None },
                launched_at: if is_running { Some(Instant::now()) } else { None },
                facts,
                deaths: 0,
                last_death_reason: None,
                grave_until: None,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::fake_launcher;

    #[test]
    fn test_launcher_registry() {
        let (launcher, _docker) = fake_launcher(300, 60);
        assert!(launcher.plugins.contains_key("ptp"));
        assert!(launcher.plugins.contains_key("sap"));
        assert!(launcher.plugins.contains_key("dante"));
        assert!(launcher.plugins.contains_key("aes70"));
    }
}
