// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The sentinel: `struct Killer`, its constructor, and the thread that runs a
//! patrol every `check_interval`.

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::launcher::{Docker, Launcher};
use crate::reporter::Reporter;
use crate::state::DiscoveryState;

/// The Killer sentinel.
pub struct Killer {
    pub state: Arc<Mutex<DiscoveryState>>,
    pub reporter: Arc<Reporter>,
    pub launcher: Arc<Mutex<Launcher>>,
    pub docker: Arc<dyn Docker>,
    pub check_interval: Duration,
}

impl Killer {
    pub fn new(
        state: Arc<Mutex<DiscoveryState>>,
        reporter: Arc<Reporter>,
        launcher: Arc<Mutex<Launcher>>,
        docker: Arc<dyn Docker>,
        check_interval_secs: u64,
    ) -> Self {
        Self {
            state,
            reporter,
            launcher,
            docker,
            check_interval: Duration::from_secs(check_interval_secs.max(1)),
        }
    }

    /// Start the active killer sentinel thread.
    pub fn start_sentinel(self: Arc<Self>) {
        let interval = self.check_interval;
        println!(
            "💀 [KILLER] Active death & failure sentinel started! Probing every {}s",
            interval.as_secs()
        );

        thread::Builder::new()
            .name("discovery-killer".to_string())
            .spawn(move || {
                loop {
                    thread::sleep(interval);
                    self.patrol();
                }
            })
            .expect("spawn discovery-killer");
    }
}
