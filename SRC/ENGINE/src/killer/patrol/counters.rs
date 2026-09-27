// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! After a pass that buried something, refresh the plugin snapshot in state
//! and publish the discovery counters.

use super::super::sentinel::Killer;
use crate::state::DeathRecord;

impl Killer {
    pub(super) fn publish_counters_after_deaths(&self, confirmed_deaths: &[DeathRecord]) {
        if !confirmed_deaths.is_empty() {
            let plugins = self.launcher.lock().unwrap().status_snapshot();
            let counters = {
                let mut st = self.state.lock().unwrap();
                st.plugins = plugins;
                st.get_counters()
            };
            self.reporter.publish_counters(&counters);
        }
    }
}
