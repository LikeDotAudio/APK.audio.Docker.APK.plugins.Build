// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Before the loop: the first heartbeat, the first counters, the first
//! health stamp.

use crate::reporter::Reporter;
use crate::state::DiscoveryState;
use std::sync::Mutex;

pub(crate) fn say(reporter: &Reporter, state: &Mutex<DiscoveryState>) {
    reporter.publish_heartbeat();
    let initial_counters = state.lock().unwrap().get_counters();
    reporter.publish_counters(&initial_counters);
    super::update_health_stamp();
}
