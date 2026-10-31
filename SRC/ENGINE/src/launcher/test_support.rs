// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The in-memory Docker every supervisor test runs against, and the compose
//! tree every test launcher reads its declarations from.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use super::docker::Docker;
use super::facts::ContainerFacts;
use super::registry::Launcher;

/// A Docker that exists only in memory. Records what was done to it so a
/// test can assert the supervisor killed exactly what it claimed to kill.
#[derive(Default)]
pub(super) struct FakeDocker {
    pub(super) containers: Mutex<HashMap<String, ContainerFacts>>,
    pub(super) executed: Mutex<Vec<String>>,
    pub(super) stopped: Mutex<Vec<String>>,
    pub(super) started: Mutex<Vec<String>>,
}

impl FakeDocker {
    pub(super) fn running(&self, name: &str) {
        self.set(
            name,
            ContainerFacts {
                exists: true,
                running: true,
                status: "running".to_string(),
                health: "healthy".to_string(),
                ..Default::default()
            },
        );
    }
    pub(super) fn set(&self, name: &str, facts: ContainerFacts) {
        self.containers.lock().unwrap().insert(name.to_string(), facts);
    }
    pub(super) fn executed(&self) -> Vec<String> {
        self.executed.lock().unwrap().clone()
    }
    pub(super) fn started(&self) -> Vec<String> {
        self.started.lock().unwrap().clone()
    }
    pub(super) fn stopped(&self) -> Vec<String> {
        self.stopped.lock().unwrap().clone()
    }
}

impl Docker for Arc<FakeDocker> {
    fn inspect(&self, container_name: &str) -> ContainerFacts {
        self.containers
            .lock()
            .unwrap()
            .get(container_name)
            .cloned()
            .unwrap_or_else(ContainerFacts::gone)
    }
    fn start(&self, _compose: &Path, _service: &str, container_name: &str) -> bool {
        self.started.lock().unwrap().push(container_name.to_string());
        self.running(container_name);
        true
    }
    fn stop(&self, container_name: &str) -> bool {
        self.stopped.lock().unwrap().push(container_name.to_string());
        self.set(
            container_name,
            ContainerFacts {
                exists: true,
                running: false,
                status: "exited".to_string(),
                health: "none".to_string(),
                ..Default::default()
            },
        );
        true
    }
    fn execute(&self, container_name: &str) -> bool {
        self.executed.lock().unwrap().push(container_name.to_string());
        self.containers.lock().unwrap().remove(container_name);
        true
    }
}

pub(super) fn fake_launcher(inactivity: u64, grave: u64) -> (Launcher, Arc<FakeDocker>) {
    let docker = Arc::new(FakeDocker::default());
    let launcher = Launcher::with_docker(
        fixture_compose(),
        inactivity,
        grave,
        Arc::new(Arc::clone(&docker)),
    );
    (launcher, docker)
}

/// The plugin stacks the test compose tree declares: (service, container,
/// raise, serves). The fourteen supervised ones are the set the engine kept in
/// a list until ROAD-3437 step 3A; MILAN's token differs from its service, and
/// two compose plugins stand for the unsupervised rest.
pub(crate) const FIXTURE: &[(&str, &str, &str, &str)] = &[
    ("ptp", "Plugin-PTP", "always-on", "ptp"),
    ("sap", "Plugin-SAP", "always-on", "sap"),
    ("osc", "Plugin-OSC", "always-on", "osc"),
    ("milan", "Plugin-MILAN", "always-on", "avb"),
    ("dante", "Plugin-DANTE", "on-sighting", "dante"),
    ("ravenna", "Plugin-RAVENNA", "on-sighting", "ravenna"),
    ("nmos", "Plugin-NMOS", "on-sighting", "nmos"),
    ("aes70", "Plugin-AES70", "on-sighting", "aes70"),
    ("appletv", "Plugin-APPLETV", "on-sighting", "appletv"),
    ("chromecast", "Plugin-CHROMECAST", "on-sighting", "chromecast"),
    ("printers", "Plugin-PRINTERS", "on-sighting", "printers"),
    ("midi", "Plugin-MIDI", "on-sighting", "midi"),
    ("playstation", "Plugin-PLAYSTATION", "on-sighting", "playstation"),
    ("serial_com", "Plugin-SERIAL_COM", "on-sighting", "serial_com"),
    ("dnssd", "Plugin-DNSSD", "compose", "dnssd"),
    ("nmos-control", "Plugin-NMOS_CONTROL", "compose", "nmos-control"),
];

/// The fixture's always-on services — what a test `DiscoveryState` holds as
/// `always_on` (state/test_support.rs), the set boot copies from the launcher.
pub(crate) fn fixture_always_on() -> Vec<String> {
    FIXTURE.iter().filter(|f| f.2 == "always-on").map(|f| f.0.to_string()).collect()
}

/// A compose tree shaped like the real one — an engine file that `include:`s
/// one file per plugin stack — written once per test process.
pub(crate) fn fixture_compose() -> PathBuf {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("apk-launcher-fixture-{}", std::process::id()));
        let engine = dir.join("DISCOVERY.Engine/Docker");
        std::fs::create_dir_all(&engine).unwrap();
        std::fs::write(engine.join("plugin-volumes.yml"), "volumes:\n  apk-audio-logs: {}\n").unwrap();
        let mut root = String::from("# the engine's compose file (fixture)\nname: apk-audio\ninclude:\n");
        for (service, container, raise, serves) in FIXTURE {
            let stack = dir.join(format!("PLUGINS/PLUGIN.{}/Docker", service.to_uppercase()));
            std::fs::create_dir_all(&stack).unwrap();
            std::fs::write(
                stack.join("docker-compose.yml"),
                format!(
                    "name: apk-audio\nx-apk-plugin: true\ninclude:\n  - path: \"../../../DISCOVERY.Engine/Docker/plugin-volumes.yml\"\n\
                     services:\n  {service}:\n    extends:\n      file: \"../../../DISCOVERY.Engine/Docker/plugin-base.yml\"\n      service: plugin-host\n\
                     \x20   container_name: {container}\n    labels:\n      audio.apk.purpose: \"{service} # fixture\"\n\
                     \x20     audio.apk.raise: \"{raise}\"\n      audio.apk.serves: \"{serves}\"\n    command: [\"apk-{service}\"]\n"
                ),
            )
            .unwrap();
            root.push_str(&format!("  - path: \"../../PLUGINS/PLUGIN.{}/Docker/docker-compose.yml\"\n", service.to_uppercase()));
        }
        root.push_str("services:\n  discovery-engine:\n    container_name: APK-Discovery-Engine\n");
        let path = engine.join("docker-compose.yml");
        std::fs::write(&path, root).unwrap();
        path
    })
    .clone()
}
