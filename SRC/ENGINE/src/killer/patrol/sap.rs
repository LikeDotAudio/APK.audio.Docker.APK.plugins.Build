// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The SAP arm of the patrol. SAP is passive multicast UDP (~30s
//! announcements): a session is alive while it was heard within 60s. There
//! is no probe. A silent session is buried, and the SAP plugin is unspun when
//! no session is left.

use super::super::sentinel::Killer;
use crate::state::DeathRecord;

/// What the patrol reads of one SAP session, cloned under the state lock.
struct SapRow {
    key: String,
    session_name: String,
    source_ip: String,
    last_seen: u64,
}

impl Killer {
    pub(super) fn patrol_sap(&self, now: u64, confirmed_deaths: &mut Vec<DeathRecord>) {
        for row in self.snapshot_sap() {
            // SAP is passive multicast UDP (~30s announcements).
            let silent = now.saturating_sub(row.last_seen);
            let is_alive = silent <= 60;

            if !is_alive {
                confirmed_deaths.extend(self.reap_sap(now, silent, row));
            }
        }
    }

    fn snapshot_sap(&self) -> Vec<SapRow> {
        let st = self.state.lock().unwrap();
        st.sap_sessions
            .iter()
            .map(|(k, e)| SapRow {
                key: k.clone(),
                session_name: e.session_name.clone(),
                source_ip: e.source_ip.clone(),
                last_seen: e.last_seen,
            })
            .collect()
    }

    /// Declare one session dead: off the live table into the graveyard, its
    /// retained topic erased. SAP is always on, so its plugin is never
    /// orphaned (the rule book's Death step 5).
    fn reap_sap(&self, now: u64, silent: u64, row: SapRow) -> Option<DeathRecord> {
        let SapRow { key, session_name, source_ip, .. } = row;
        println!("💀 [KILLER] SAP session '{}' from {} is DEAD / silent ({}s)!", session_name, source_ip, silent);
        let reason = format!("SAP session '{}' at {} silent for {}s", session_name, source_ip, silent);
        self.bury_one(|st| st.sap_sessions.retract(&key, now, reason))
    }
}
