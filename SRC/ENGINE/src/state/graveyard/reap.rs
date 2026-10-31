// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The tick's reaper: every live table checked, every death buried.

use crate::state::lifecycle::Death;
use crate::state::{now_secs, DeathRecord, DiscoveryState};

impl DiscoveryState {
    /// Sweep every live table and execute whatever has stopped answering.
    ///
    /// Returns one [`DeathRecord`] per thing that died, already in the
    /// graveyard (`bury`). Each carries the retained topics the caller must
    /// erase and, where it was the last of its kind, the supervised plugin
    /// that has just been orphaned.
    pub fn reap_dead(&mut self) -> Vec<DeathRecord> {
        let now = now_secs();
        let ttl = self.presence_ttl();
        let device_ttl = self.device_ttl();
        let mut deaths: Vec<Death> = Vec::new();

        // ── Heard: mDNS services, PTP clocks, SAP sessions ──────────────────
        deaths.extend(self.mdns_services.reap(now, ttl));
        deaths.extend(self.ptp_clocks.reap(now, ttl));
        deaths.extend(self.sap_sessions.reap(now, ttl));

        // ── Probed: LAN instruments ─────────────────────────────────────────
        deaths.extend(self.devices.reap(now, device_ttl));

        // ── Dante devices ───────────────────────────────────────────────────
        deaths.extend(self.reap_dante(now));

        // ── Serial / USB VISA instruments the agent stopped re-verifying ────
        deaths.extend(self.serial_instruments.reap(now, crate::scanner::VERIFIED_TTL_SECS));

        // ── Reported: every agent's things, by its liveness and its TTL ─────
        deaths.extend(self.reap_reported(now));

        self.bury(deaths)
    }

    /// Two ways for a Dante device to die: the controller SAID it left
    /// (`online:false`), or nothing — bus, mDNS, PTP — has vouched for it
    /// inside `dante_ttl`.
    ///
    /// ⚠️ Only a departure a RUNNING controller reported may orphan the
    /// plugin (`may_orphan`); orphans.rs says why silence never does.
    fn reap_dante(&mut self, now: u64) -> Vec<Death> {
        let dante_ttl = self.dante_ttl();
        let dead: Vec<(String, u64, String)> = self
            .dante_devices
            .iter()
            .filter_map(|(k, e)| {
                let fresh = self.dante_freshness(e);
                let silent = now.saturating_sub(fresh);
                if !e.online {
                    let why = if e.left_reported_live {
                        "the Dante controller reported it left (online:false)".to_string()
                    } else {
                        "its retained snapshot says offline and no running controller confirmed it".to_string()
                    };
                    Some((k.clone(), fresh, why))
                } else if silent > dante_ttl {
                    Some((
                        k.clone(),
                        fresh,
                        format!("no Dante evidence (controller, mDNS or PTP) for {silent}s (TTL {dante_ttl}s)"),
                    ))
                } else {
                    None
                }
            })
            .collect();
        let mut out = Vec::new();
        for (key, fresh, reason) in dead {
            let left_live = self.dante_devices.get(&key).is_some_and(|e| e.left_reported_live);
            if let Some(mut d) = self.dante_devices.retract(&key, now, reason) {
                d.may_orphan = left_live;
                d.record.last_seen = fresh;
                d.record.silent_secs = now.saturating_sub(fresh);
                // The death erases its flow topics with the rest; forget them
                // here so the next flow diff does not erase them a second time.
                self.forget_dante_flows(&d.record.topics);
                out.push(d);
            }
        }
        out
    }

    /// A dead Dante device's flow topics are erased by its death: the flow
    /// diff must not erase them again.
    pub(in crate::state) fn forget_dante_flows(&mut self, topics: &[String]) {
        for t in topics {
            self.dante_published_flows.remove(t);
        }
    }
}
