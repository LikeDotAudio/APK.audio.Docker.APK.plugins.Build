// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Fixtures the killer tests share: an in-memory Docker that records what it
//! executed, and the state/reporter/launcher rig every sentinel test builds.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use rumqttc::Connection;

use crate::launcher::{ContainerFacts, Docker, Launcher};
use crate::reporter::Reporter;
use crate::state::DiscoveryState;

use super::sentinel::Killer;

#[derive(Default)]
pub(super) struct MockDocker {
    pub(super) executed: Mutex<Vec<String>>,
}

impl Docker for MockDocker {
    fn inspect(&self, _name: &str) -> ContainerFacts {
        ContainerFacts {
            exists: true,
            running: true,
            status: "running".to_string(),
            health: "healthy".to_string(),
            ..Default::default()
        }
    }
    fn start(&self, _compose_file: &std::path::Path, _service_name: &str, _container_name: &str) -> bool {
        true
    }
    fn stop(&self, _container_name: &str) -> bool {
        true
    }
    fn execute(&self, container_name: &str) -> bool {
        self.executed.lock().unwrap().push(container_name.to_string());
        true
    }
}

/// A killer wired to a `MockDocker`, a 60s-TTL state and a reporter aimed at
/// a broker that is not there. `_conn` keeps the reporter's connection alive
/// for as long as the rig lives.
pub(super) struct Rig {
    pub(super) docker: Arc<MockDocker>,
    pub(super) state: Arc<Mutex<DiscoveryState>>,
    pub(super) killer: Killer,
    _conn: Connection,
}

pub(super) fn rig() -> Rig {
    let mock_docker = Arc::new(MockDocker::default());
    let (reporter, conn) = Reporter::new("127.0.0.1", 1883);
    let reporter = Arc::new(reporter);
    let launcher = Arc::new(Mutex::new(Launcher::with_docker(
        PathBuf::from("docker-compose.yml"),
        300,
        60,
        mock_docker.clone(),
    )));
    let state = Arc::new(Mutex::new(DiscoveryState::new(
        8120,
        "127.0.0.1".to_string(),
        1883,
        30,
        300,
        60,
        "compose.yml".to_string(),
    )));
    let killer = Killer::new(state.clone(), reporter, launcher, mock_docker.clone(), 2);
    Rig { docker: mock_docker, state, killer, _conn: conn }
}
