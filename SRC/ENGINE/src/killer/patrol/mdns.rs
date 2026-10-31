// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The mDNS arm of the patrol: an mDNS service heard inside 120s is alive;
//! past that, the liveness probe decides. A dead service is buried, and its
//! plugin is unspun when no live source still justifies it.

use super::super::probe::probe_host_liveness;
use super::super::sentinel::Killer;
use crate::state::DeathRecord;

/// What the patrol reads of one mDNS service, cloned under the state lock.
struct MdnsRow {
    key: String,
    service_type: String,
    plugin_token: String,
    device_name: String,
    source_ip: String,
    last_seen: u64,
}

impl Killer {
    pub(super) fn patrol_mdns(&self, now: u64, confirmed_deaths: &mut Vec<DeathRecord>) {
        for row in self.snapshot_mdns() {
            let silent = now.saturating_sub(row.last_seen);
            let is_alive = if silent <= 120 {
                true
            } else {
                probe_host_liveness(&row.source_ip, None, &row.plugin_token)
            };

            if !is_alive {
                confirmed_deaths.extend(self.reap_mdns(now, silent, row));
            }
        }
    }

    fn snapshot_mdns(&self) -> Vec<MdnsRow> {
        let st = self.state.lock().unwrap();
        st.mdns_services
            .iter()
            .map(|(k, e)| MdnsRow {
                key: k.clone(),
                service_type: e.service_type.clone(),
                plugin_token: e.plugin_token.clone(),
                device_name: e.device_name.clone(),
                source_ip: e.source_ip.clone(),
                last_seen: e.last_seen,
            })
            .collect()
    }

    /// Declare one mDNS service dead: off the live table into the graveyard,
    /// its retained topic erased, and its plugin unspun when orphaned
    /// (`serving`: an mDNS service with its token, or for `dante` a device
    /// the controller holds online — state/graveyard/orphans.rs says why
    /// that is not a loop).
    fn reap_mdns(&self, now: u64, silent: u64, row: MdnsRow) -> Option<DeathRecord> {
        let MdnsRow { key, service_type, device_name, source_ip, .. } = row;
        println!("💀 [KILLER] mDNS service '{}' ({}) at {} is DEAD!", device_name, service_type, source_ip);
        let reason = format!("host {} unreachable; mDNS service died after {}s silence", source_ip, silent);
        self.bury_one(|st| st.mdns_services.retract(&key, now, reason))
    }
}
