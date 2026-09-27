// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Push one `DeathRecord` onto the graveyard: count it, put it first, and
//! keep only the newest 100. The caller holds the state lock and has already
//! removed the dead entry from its live map.

use crate::state::{DeathRecord, DiscoveryState};

pub(super) fn bury(st: &mut DiscoveryState, death_record: &DeathRecord) {
    st.deaths_total += 1;
    st.deaths.insert(0, death_record.clone());
    if st.deaths.len() > 100 {
        st.deaths.truncate(100);
    }
}
