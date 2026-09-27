// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Trust epochs, TTLs, and the alive/dying stamp on every entry.

use serde::Serialize;

use crate::scanner::DiscoveredDevice;
use crate::state::{now_secs, DiscoveryState};

/// Serialize an entry and stamp it with how close it is to being declared dead.
/// `alive` is what the dashboard colours on; `expires_in_secs` is the countdown.
fn with_liveness<T: Serialize>(entry: &T, last_seen: u64, ttl: u64, now: u64) -> serde_json::Value {
    let mut v = serde_json::to_value(entry).unwrap_or_else(|_| serde_json::json!({}));
    let age = now.saturating_sub(last_seen);
    if let Some(obj) = v.as_object_mut() {
        obj.insert("age_secs".to_string(), serde_json::json!(age));
        obj.insert("ttl_secs".to_string(), serde_json::json!(ttl));
        obj.insert("alive".to_string(), serde_json::json!(age <= ttl));
        obj.insert(
            "dying".to_string(),
            serde_json::json!(age > ttl / 2 && age <= ttl),
        );
        obj.insert(
            "expires_in_secs".to_string(),
            serde_json::json!(ttl.saturating_sub(age)),
        );
    }
    v
}

impl DiscoveryState {
    /// Heard at or after the last revocation of trust.
    pub fn trusted(&self, last_seen: u64) -> bool {
        last_seen >= self.trust_epoch
    }

    /// An instrument is online when it answered AS ITSELF inside
    /// VERIFIED_TTL_SECS and since trust was last revoked.
    pub fn device_trusted(&self, d: &DiscoveredDevice, now: u64) -> bool {
        d.verified_now(now) && self.trusted(d.last_seen)
    }

    /// `with_liveness`, with anything heard before the trust epoch not alive.
    pub(in crate::state) fn trusted_liveness<T: Serialize>(&self, entry: &T, last_seen: u64, ttl: u64, now: u64) -> serde_json::Value {
        let mut v = with_liveness(entry, last_seen, ttl, now);
        if !self.trusted(last_seen) {
            v["alive"] = serde_json::json!(false);
            v["dying"] = serde_json::json!(false);
            v["untrusted"] = serde_json::json!(true);
        }
        v
    }

    /// ── REVOKE ALL TRUST: what "Sweep Network Now" means.
    ///
    /// Every device, clock, announcement and Dante box heard before `now` is
    /// at once NOT online and its address LAST-KNOWN. Nothing is deleted — the
    /// stored addresses are still the first place the sweep looks — but
    /// nothing is shown as present until it answers as itself again. Returns
    /// how many boxes were being shown as present.
    pub fn revoke_trust(&mut self, now: u64) -> usize {
        let was_present = self.roster(now, self.presence_ttl()).iter().filter(|r| r.is_online).count();
        self.trust_epoch = now;
        self.revoke_pending = true;
        for dev in self.devices.values_mut() {
            dev.is_online = false;
            dev.status = "unverified".to_string();
            dev.identified_at = 0;
        }
        let summary = format!("trust revoked for {was_present} device(s) — sweeping");
        println!("🧹 [DISCOVERY] {summary}");
        self.add_event("engine", "system", &summary, serde_json::json!({"action": "trust_revoked", "devices": was_present, "epoch": now}));
        was_present
    }

    /// A passive announcement is dead after `presence_ttl_secs` of silence.
    pub fn presence_ttl(&self) -> u64 {
        self.presence_ttl_secs.max(10)
    }

    /// An actively probed device gets a longer rope: it is only declared dead
    /// after the circler has had four clear chances to reach it and failed.
    pub fn device_ttl(&self) -> u64 {
        self.presence_ttl().max(self.circling_interval_secs.saturating_mul(4))
    }

    /// Live entries already past half their TTL — the ones about to die.
    pub fn dying_count(&self) -> usize {
        let now = now_secs();
        let half = self.presence_ttl() / 2;
        let half_dev = self.device_ttl() / 2;
        self.mdns_services
            .values()
            .filter(|e| now.saturating_sub(e.last_seen) > half)
            .count()
            + self
                .ptp_clocks
                .values()
                .filter(|e| now.saturating_sub(e.last_seen) > half)
                .count()
            + self
                .sap_sessions
                .values()
                .filter(|e| now.saturating_sub(e.last_seen) > half)
                .count()
            + self
                .devices
                .values()
                .filter(|d| now.saturating_sub(d.last_seen) > half_dev)
                .count()
            + self
                .dante_devices
                .values()
                .filter(|e| now.saturating_sub(self.dante_freshness(e)) > self.dante_ttl() / 2)
                .count()
    }
}

#[cfg(test)]
mod tests {
    use crate::state::now_secs;
    use crate::state::test_support::*;

    /// "SWEEP NETWORK NOW" REVOKES ALL TRUST: after it nothing is online — not
    /// the instrument, not the Dante box, not its clock — until it is heard
    /// again; then exactly what answered comes back.
    #[test]
    fn test_after_revoking_trust_nothing_is_online_until_reverified() {
        let mut st = state_with_arp(&[("44.44.44.152", AGILENT_MAC), ("44.44.44.164", DANTE_MAC)]);
        let t = now_secs();
        let mut dev = agilent_at("44.44.44.152");
        dev.last_seen = t - 5;
        st.record_device(dev.clone());
        st.record_dante(metro16_snapshot(&["44.44.44.164"]));
        dante_mdns(&mut st, "44.44.44.164", 5);
        dante_clock(&mut st, "44.44.44.164");
        for c in st.ptp_clocks.values_mut() {
            c.last_seen = t - 5;
        }
        for d in st.dante_devices.values_mut() {
            d.last_seen = t - 5;
        }
        assert_eq!(st.roster(t, st.presence_ttl()).iter().filter(|r| r.is_online).count(), 2);

        assert_eq!(st.revoke_trust(t), 2);
        let roster = st.roster(t, st.presence_ttl());
        assert!(roster.iter().all(|r| !r.is_online && !r.address_current), "{roster:#?}");
        assert_eq!(roster.len(), 2, "remembered, as hints");
        assert_eq!(st.get_counters().online_devices, 0);
        let snap = st.status_snapshot_json();
        assert_eq!(snap["devices"][0]["is_online"], false);
        assert_eq!(snap["ptp_clocks"][0]["alive"], false);
        assert_eq!(snap["dante"]["devices"][0]["alive"], false);
        assert!(st.revoke_pending);

        // The instrument answers as itself again; only it comes back.
        dev.last_seen = t + 1;
        dev.is_online = true;
        st.record_device(dev);
        let roster = st.roster(t + 1, st.presence_ttl());
        let online: Vec<_> = roster.iter().filter(|r| r.is_online).collect();
        assert_eq!(online.len(), 1);
        assert_eq!(online[0].mac.as_deref(), Some(AGILENT_MAC));
        assert!(online[0].address_current);
    }
}
