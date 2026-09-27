// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! 7. The Merciless Killer Sentinel (active device liveness watchdog &
//! container executioner): read its interval, build it, start it.

use crate::launcher::Launcher;
use crate::reporter::Reporter;
use crate::state::DiscoveryState;
use crate::Killer;
use std::sync::{Arc, Mutex};

pub(crate) fn start(
    state: &Arc<Mutex<DiscoveryState>>,
    reporter: &Arc<Reporter>,
    launcher: &Arc<Mutex<Launcher>>,
) {
    let killer_interval = std::env::var("APK_KILLER_INTERVAL_SECS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(2);
    let docker = launcher.lock().unwrap().docker();
    let killer = Arc::new(Killer::new(
        Arc::clone(state),
        Arc::clone(reporter),
        Arc::clone(launcher),
        docker,
        killer_interval,
    ));
    killer.start_sentinel();
}
