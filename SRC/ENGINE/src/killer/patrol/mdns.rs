// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The mDNS arm of the patrol: an mDNS service heard inside 120s is alive;
//! past that, the liveness probe decides. A dead service is buried, and its
//! plugin is unspun when no live source still justifies it.

use super::super::probe::probe_host_liveness;
use super::super::sentinel::Killer;
use super::grave;
use crate::state::{iso_now, DeathRecord};

/// What the patrol reads of one mDNS service, cloned under the state lock.
struct MdnsRow {
    key: String,
    service_type: String,
    plugin_token: String,
    device_name: String,
    source_ip: String,
    first_seen: u64,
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
                confirmed_deaths.push(self.reap_mdns(now, silent, row));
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
                first_seen: e.first_seen,
                last_seen: e.last_seen,
            })
            .collect()
    }

    /// Declare one mDNS service dead: log it, move it into the graveyard,
    /// erase its retained topic, and unspin its plugin when orphaned.
    fn reap_mdns(&self, now: u64, silent: u64, row: MdnsRow) -> DeathRecord {
        let MdnsRow { key, service_type, plugin_token, device_name, source_ip, first_seen, last_seen } = row;

        println!(
            "💀 [KILLER] mDNS service '{}' ({}) at {} is DEAD!",
            device_name, service_type, source_ip
        );

        let death_record = DeathRecord {
            id: key.clone(),
            kind: "mdns".to_string(),
            protocol: plugin_token.clone(),
            label: format!("{} ({})", device_name, service_type),
            ip: source_ip.clone(),
            first_seen,
            last_seen,
            died_at: now,
            iso_died: iso_now(),
            silent_secs: silent,
            reason: format!("host {} unreachable; mDNS service died after {}s silence", source_ip, silent),
            topics: vec![format!("APK.audio/Discovery/{}/{}", plugin_token, device_name)],
            orphaned_service: None,
        };

        {
            let mut st = self.state.lock().unwrap();
            st.mdns_services.remove(&key);
            grave::bury(&mut st, &death_record);
            st.add_event(
                "death",
                &plugin_token,
                &format!("mDNS DIED: {} [{}] — unspinning container", device_name, source_ip),
                serde_json::json!({
                    "action": "death",
                    "service": service_type,
                    "ip": source_ip,
                }),
            );
        }

        self.reporter.report_death(&death_record);

        // Check if any remaining live source still justifies this
        // plugin — an mDNS service with its token, or, for `dante`, a
        // device the Dante controller holds online
        // (state/graveyard/orphans.rs, `service_has_live_source`, says why
        // that is not a loop).
        let remaining_live = {
            let st = self.state.lock().unwrap();
            st.service_has_live_source(&plugin_token)
        };

        if !remaining_live {
            self.execute_death_for_service(&plugin_token, &format!("mDNS source for {} died", plugin_token));
        }

        death_record
    }
}
