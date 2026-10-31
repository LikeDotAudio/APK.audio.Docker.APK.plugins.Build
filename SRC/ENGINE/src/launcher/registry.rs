// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Which plugins are supervised — the ones the compose tree declares
//! (declared.rs) — and the state kept for each.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::docker::{Docker, RealDocker};
use super::declared::{self, Declaration};
use super::compose_labels;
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
    /// Every labelled plugin service, by compose service name (declared.rs).
    pub(super) declared: BTreeMap<String, Declaration>,
    /// Whether this launcher's always-on set is the process's
    /// (`always_on_services`): the production one only.
    pub(super) publishes: bool,
}

impl Launcher {
    pub fn with_grave(compose_path: PathBuf, inactivity_secs: u64, grave_secs: u64) -> Self {
        let mut launcher = Self::with_docker(compose_path, inactivity_secs, grave_secs, Arc::new(RealDocker));
        // An empty table publishes nothing: a launcher with no compose file
        // (the http tests) must not tell `bury` that nothing is always on.
        launcher.publishes = !launcher.declared.is_empty();
        launcher.publish_always_on();
        launcher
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
            declared: BTreeMap::new(),
            publishes: false,
        };

        // THE LAUNCH TABLE IS DECLARED, NOT LISTED HERE (ROAD-3437 step 3A):
        // every service in the compose tree that carries `audio.apk.raise`
        // (declared.rs). on-sighting and always-on are supervised; compose is
        // known (an api document may still flip it) but left alone.
        launcher.declared = declared::from_labels(compose_labels::read_tree(&launcher.compose_path));
        let supervised: Vec<(String, String)> = launcher
            .declared
            .values()
            .filter(|d| d.raise.supervised())
            .map(|d| (d.service.clone(), d.container_name.clone()))
            .collect();
        for (service, container) in &supervised {
            launcher.register(service, container);
        }
        if launcher.declared.is_empty() {
            eprintln!(
                "🛑 [LAUNCHER] no plugin declares {} in {} or its includes: the engine will raise nothing",
                declared::RAISE_LABEL,
                launcher.compose_path.display()
            );
        } else {
            let said: Vec<String> = launcher.declared.values().map(|d| format!("{} ({})", d.service, d.raise.as_str())).collect();
            println!("📋 [LAUNCHER] {} plugin(s) declared in {}: {}", said.len(), launcher.compose_path.display(), said.join(", "));
        }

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
        assert!(!launcher.plugins.contains_key("dnssd"), "compose plugins are not supervised");
    }

    #[test]
    fn no_compose_file_means_no_plugins_and_nothing_published() {
        let launcher = super::Launcher::with_grave("/nonexistent/docker-compose.yml".into(), 300, 30);
        assert!(launcher.plugins.is_empty());
        assert!(!launcher.publishes);
    }

    /// The real tree: the fourteen plugins the engine supervised from a list
    /// until ROAD-3437 step 3A, and the four it kept always on, are what the
    /// plugin stacks now declare. Skipped where the tree is not checked out.
    #[test]
    fn the_real_compose_tree_declares_the_supervised_set() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Docker/docker-compose.yml");
        if !root.exists() {
            return;
        }
        let d = super::declared::from_labels(super::compose_labels::read_tree(&root));
        let mut sup: Vec<&str> = d.values().filter(|x| x.raise.supervised()).map(|x| x.service.as_str()).collect();
        sup.sort();
        let mut always: Vec<&str> = d.values().filter(|x| x.raise == super::declared::Raise::AlwaysOn).map(|x| x.service.as_str()).collect();
        always.sort();
        assert_eq!(
            sup,
            vec!["aes70", "appletv", "chromecast", "dante", "midi", "milan", "nmos", "osc", "playstation", "printers", "ptp", "ravenna", "sap", "serial_com"]
        );
        assert_eq!(always, vec!["milan", "osc", "ptp", "sap"]);
        assert_eq!(d["milan"].container_name, "Plugin-MILAN");
        assert!(d["milan"].serves.contains(&"avb".to_string()), "MILAN's bus token is avb");
    }
}
