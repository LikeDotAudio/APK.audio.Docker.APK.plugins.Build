// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The patrol's one way to declare a death: retract the thing from its live
//! table under the state lock, bury it through the lifecycle's one path
//! (`DiscoveryState::bury`), then erase what it owned on the broker.

use super::super::sentinel::Killer;
use crate::state::{Death, DeathRecord, DiscoveryState};

impl Killer {
    /// `retract` takes the thing off its table (None when the reaper or a
    /// sighting got there first); the death is buried and reported, and its
    /// orphaned plugin, if any, executed.
    pub(super) fn bury_one(&self, retract: impl FnOnce(&mut DiscoveryState) -> Option<Death>) -> Option<DeathRecord> {
        let rec = {
            let mut st = self.state.lock().unwrap();
            let death = retract(&mut st)?;
            st.bury(vec![death]).pop()?
        };
        self.reporter.report_death(&rec);
        if let Some(service) = &rec.orphaned_service {
            self.execute_death_for_service(service, &format!("last {} source died: {}", rec.kind, rec.label));
        }
        Some(rec)
    }
}
