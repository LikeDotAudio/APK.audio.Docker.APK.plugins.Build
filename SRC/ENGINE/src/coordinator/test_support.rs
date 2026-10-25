// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The rig the coordinator arm tests share: a Ctx whose launcher sees every
//! plugin already up, and the retained Discovery/ topics its reporter wrote.

use super::context::Ctx;
use crate::launcher::{ContainerFacts, Docker, Launcher};
use crate::reporter::Reporter;
use crate::state::DiscoveryState;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Every plugin already up: auto_launch adopts and touches nothing.
struct AllUp;
impl Docker for AllUp {
    fn inspect(&self, _name: &str) -> ContainerFacts {
        ContainerFacts { exists: true, running: true, status: "running".into(), health: "healthy".into(), ..Default::default() }
    }
    fn start(&self, _: &Path, _: &str, _: &str) -> bool { true }
    fn stop(&self, _: &str) -> bool { true }
    fn execute(&self, _: &str) -> bool { true }
}

pub(crate) fn ctx() -> (Ctx, rumqttc::Connection) {
    let (reporter, conn) = Reporter::new("127.0.0.1", 1);
    let launcher = Launcher::with_docker(PathBuf::from("/nonexistent/docker-compose.yml"), 300, 30, Arc::new(AllUp));
    (
        Ctx {
            state: Arc::new(Mutex::new(DiscoveryState::new(8120, "127.0.0.1".into(), 1883, 30, 300, 60, "compose.yml".into()))),
            launcher: Arc::new(Mutex::new(launcher)),
            reporter: Arc::new(reporter),
        },
        conn,
    )
}

/// Every retained `Discovery/{proto}/{id}` the reporter wrote or erased
/// (the engine's own `_engine`, `_death`… left out).
pub(crate) fn discovery_writes(ctx: &Ctx) -> Vec<String> {
    let sent = ctx.reporter.retained_sent.lock().unwrap();
    sent.iter().filter(|t| t.starts_with("APK.audio/Discovery/") && !t.contains("/_")).cloned().collect()
}
