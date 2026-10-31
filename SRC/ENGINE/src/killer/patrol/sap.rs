// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The SAP arm of the patrol. SAP is passive multicast UDP (~30s
//! announcements): a session is alive while it was heard within 60s. There
//! is no probe. A silent session is buried, and the SAP plugin is unspun when
//! no session is left.

use super::super::sentinel::Killer;
use super::grave;
use crate::state::{iso_now, DeathRecord};

/// What the patrol reads of one SAP session, cloned under the state lock.
struct SapRow {
    key: String,
    session_name: String,
    source_ip: String,
    first_seen: u64,
    last_seen: u64,
}

impl Killer {
    pub(super) fn patrol_sap(&self, now: u64, confirmed_deaths: &mut Vec<DeathRecord>) {
        for row in self.snapshot_sap() {
            // SAP is passive multicast UDP (~30s announcements).
            let silent = now.saturating_sub(row.last_seen);
            let is_alive = silent <= 60;

            if !is_alive {
                confirmed_deaths.push(self.reap_sap(now, silent, row));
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
                first_seen: e.first_seen,
                last_seen: e.last_seen,
            })
            .collect()
    }

    /// Declare one session dead: log it, move it into the graveyard, erase
    /// its retained topic, and unspin the SAP plugin when it was the last one.
    fn reap_sap(&self, now: u64, silent: u64, row: SapRow) -> DeathRecord {
        let SapRow { key, session_name, source_ip, first_seen, last_seen } = row;

        println!(
            "💀 [KILLER] SAP session '{}' from {} is DEAD / silent ({}s)!",
            session_name, source_ip, silent
        );

        let death_record = DeathRecord {
            id: key.clone(),
            kind: "sap".to_string(),
            protocol: "sap".to_string(),
            label: format!("session '{}'", session_name),
            ip: source_ip.clone(),
            first_seen,
            last_seen,
            died_at: now,
            iso_died: iso_now(),
            silent_secs: silent,
            reason: format!("SAP session '{}' at {} silent for {}s", session_name, source_ip, silent),
            topics: vec![crate::bus_topics::presence_topic("sap", &format!("sap:{}", source_ip))],
            orphaned_service: None,
        };

        {
            let mut st = self.state.lock().unwrap();
            st.sap_sessions.remove(&key);
            grave::bury(&mut st, &death_record);
        }

        self.reporter.report_death(&death_record);

        let no_sap_left = {
            let st = self.state.lock().unwrap();
            st.sap_sessions.is_empty()
        };
        if no_sap_left {
            self.execute_death_for_service("sap", "all SAP streams died");
        }

        death_record
    }
}
