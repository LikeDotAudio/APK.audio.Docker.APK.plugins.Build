// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The two shared stores: the plugin launcher and the discovery state, with
//! the state's first plugin snapshot taken from the launcher.

use super::EngineConfig;
use crate::launcher::Launcher;
use crate::state::DiscoveryState;
use std::sync::{Arc, Mutex};

pub(crate) fn build(cfg: &EngineConfig) -> (Arc<Mutex<Launcher>>, Arc<Mutex<DiscoveryState>>) {
    let launcher = Arc::new(Mutex::new(Launcher::with_grave(
        cfg.compose_file.clone(),
        cfg.inactivity_secs,
        cfg.grave_secs,
    )));

    // Initialize shared state store
    let state = Arc::new(Mutex::new(DiscoveryState::new(
        cfg.http_port,
        cfg.host.clone(),
        cfg.port,
        cfg.circling_interval,
        cfg.inactivity_secs,
        cfg.presence_ttl_secs,
        cfg.compose_file.to_string_lossy().to_string(),
    )));

    // Populate initial plugin states
    {
        let mut st = state.lock().unwrap();
        let l = launcher.lock().unwrap();
        st.plugins = l.status_snapshot();
        st.always_on = l.always_on().into_iter().collect();
    }

    (launcher, state)
}
