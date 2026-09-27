// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The in-memory Docker every supervisor test runs against.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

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
        PathBuf::from("docker-compose.yml"),
        inactivity,
        grave,
        Arc::new(Arc::clone(&docker)),
    );
    (launcher, docker)
}
