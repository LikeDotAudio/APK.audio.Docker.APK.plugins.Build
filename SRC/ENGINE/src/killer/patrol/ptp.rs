// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The PTP arm of the patrol. PTP is passive multicast UDP: a clock is alive
//! as long as packets arrive within 30s. There is no probe. A silent clock is
//! buried, and the PTP plugin is unspun when no clock is left.

use super::super::sentinel::Killer;
use crate::state::DeathRecord;

/// What the patrol reads of one PTP clock, cloned under the state lock.
struct PtpRow {
    key: String,
    clock_id: String,
    source_ip: String,
    last_seen: u64,
}

impl Killer {
    pub(super) fn patrol_ptp(&self, now: u64, confirmed_deaths: &mut Vec<DeathRecord>) {
        for row in self.snapshot_ptp() {
            // PTP is passive multicast UDP. It is alive as long as packets arrive within 30s.
            let silent = now.saturating_sub(row.last_seen);
            let is_alive = silent <= 30;

            if !is_alive {
                confirmed_deaths.extend(self.reap_ptp(now, silent, row));
            }
        }
    }

    fn snapshot_ptp(&self) -> Vec<PtpRow> {
        let st = self.state.lock().unwrap();
        st.ptp_clocks
            .iter()
            .map(|(k, e)| PtpRow {
                key: k.clone(),
                clock_id: e.clock_identity.clone(),
                source_ip: e.source_ip.clone(),
                last_seen: e.last_seen,
            })
            .collect()
    }

    /// Declare one clock dead: off the live table into the graveyard, its
    /// retained topic erased. PTP is always on, so its plugin is never
    /// orphaned (the rule book's Death step 5).
    fn reap_ptp(&self, now: u64, silent: u64, row: PtpRow) -> Option<DeathRecord> {
        let PtpRow { key, clock_id, source_ip, .. } = row;
        println!("💀 [KILLER] PTP clock {} from {} is DEAD / silent ({}s)!", clock_id, source_ip, silent);
        let reason = format!("PTP clock {} at {} silent for {}s", clock_id, source_ip, silent);
        self.bury_one(|st| st.ptp_clocks.retract(&key, now, reason))
    }
}
