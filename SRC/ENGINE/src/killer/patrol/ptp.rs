// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The PTP arm of the patrol. PTP is passive multicast UDP: a clock is alive
//! as long as packets arrive within 30s. There is no probe. A silent clock is
//! buried, and the PTP plugin is unspun when no clock is left.

use super::super::sentinel::Killer;
use super::grave;
use crate::state::{iso_now, DeathRecord};

/// What the patrol reads of one PTP clock, cloned under the state lock.
struct PtpRow {
    key: String,
    clock_id: String,
    domain: u8,
    source_ip: String,
    first_seen: u64,
    last_seen: u64,
}

impl Killer {
    pub(super) fn patrol_ptp(&self, now: u64, confirmed_deaths: &mut Vec<DeathRecord>) {
        for row in self.snapshot_ptp() {
            // PTP is passive multicast UDP. It is alive as long as packets arrive within 30s.
            let silent = now.saturating_sub(row.last_seen);
            let is_alive = silent <= 30;

            if !is_alive {
                confirmed_deaths.push(self.reap_ptp(now, silent, row));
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
                domain: e.domain,
                source_ip: e.source_ip.clone(),
                first_seen: e.first_seen,
                last_seen: e.last_seen,
            })
            .collect()
    }

    /// Declare one clock dead: log it, move it into the graveyard, erase its
    /// retained topic, and unspin the PTP plugin when it was the last clock.
    fn reap_ptp(&self, now: u64, silent: u64, row: PtpRow) -> DeathRecord {
        let PtpRow { key, clock_id, domain, source_ip, first_seen, last_seen } = row;

        println!(
            "💀 [KILLER] PTP clock {} from {} is DEAD / silent ({}s)!",
            clock_id, source_ip, silent
        );

        let death_record = DeathRecord {
            id: key.clone(),
            kind: "ptp".to_string(),
            protocol: "ptp".to_string(),
            label: format!("clock {} (domain {})", clock_id, domain),
            ip: source_ip.clone(),
            first_seen,
            last_seen,
            died_at: now,
            iso_died: iso_now(),
            silent_secs: silent,
            reason: format!("PTP clock {} at {} silent for {}s", clock_id, source_ip, silent),
            topics: vec![crate::bus_topics::presence_topic("ptp", &format!("ptp:{}", clock_id))],
            orphaned_service: None,
        };

        {
            let mut st = self.state.lock().unwrap();
            st.ptp_clocks.remove(&key);
            grave::bury(&mut st, &death_record);
        }

        self.reporter.report_death(&death_record);

        let no_ptp_left = {
            let st = self.state.lock().unwrap();
            st.ptp_clocks.is_empty()
        };
        if no_ptp_left {
            self.execute_death_for_service("ptp", "all PTP clocks died");
        }

        death_record
    }
}
