// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Plugin-NIC's, Plugin-WIFI's and Plugin-BLUETOOTH's things, read off the bus
//! (`hardware_bus.rs`), and the Network / Wi-Fi / Bluetooth tabs.
//!
//! UNREACHABLE IS DEAD. Every field is restated unretained by its plugin; a
//! thing is shown only while it was restated within the presence TTL. It is a
//! REPORTED thing (`state/lifecycle/`): it dies when its plugin stops restating
//! it for HARDWARE_TTL_SECS, or with its plugin (`reap_reported`) — into the
//! graveyard, never forgotten silently. A stopped plugin's last word is not a
//! fact about the machine.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::state::lifecycle::say_field;
use crate::state::{now_secs, DiscoveryState};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareEntry {
    /// The plugin token (`nic`, `wifi`, `bluetooth`) — also its agent.
    #[serde(skip)]
    pub proto: String,
    /// The status JSON's family name (`interfaces`, `peers`, …).
    #[serde(skip)]
    pub family: String,
    /// The plugin's key for the thing (a MAC, a BSSID, a controller id).
    #[serde(skip)]
    pub key: String,
    pub fields: BTreeMap<String, String>,
    pub first_seen: u64,
    pub last_seen: u64,
}

impl DiscoveryState {
    pub fn record_hardware_bus(&mut self, leaf: crate::hardware_bus::HardwareLeaf) {
        let now = now_secs();
        let id = (leaf.proto.to_string(), leaf.family.to_string(), leaf.key.clone());
        if leaf.value.is_empty() {
            // A cleared field is not a sighting, and clears ONE FIELD, not the thing.
            if let Some(entry) = self.hardware.get_mut(&id) {
                say_field(&mut entry.fields, leaf.field, leaf.value);
            }
            return;
        }
        let (entry, seen) = self.hardware.see_with(id, || HardwareEntry {
            proto: leaf.proto.to_string(),
            family: leaf.family.to_string(),
            key: leaf.key.clone(),
            fields: BTreeMap::new(),
            first_seen: now,
            last_seen: now,
        });
        entry.last_seen = now;
        say_field(&mut entry.fields, leaf.field, leaf.value);
        let why = format!("Plugin-{} restates it again", leaf.proto.to_ascii_uppercase());
        self.note_seen(&seen, &why);
    }

    fn hardware_live(&self, proto: &str, family: &str, now: u64, ttl: u64) -> impl Iterator<Item = (&String, &HardwareEntry)> {
        self.hardware
            .iter()
            .filter(move |((p, f, _), e)| p == proto && f == family && now.saturating_sub(e.last_seen) <= ttl)
            .map(|((_, _, k), e)| (k, e))
    }

    pub fn hardware_count(&self, proto: &str, family: &str, now: u64, ttl: u64) -> usize {
        self.hardware_live(proto, family, now, ttl).count()
    }

    /// `{proto: {family: [{key, age_secs, first_seen, ...fields}]}}` — every
    /// family of `hardware_bus::FAMILIES` present, empty when nothing is live.
    pub fn hardware_json(&self, now: u64, ttl: u64) -> serde_json::Value {
        let mut out = serde_json::Map::new();
        for (proto, _, family) in crate::hardware_bus::FAMILIES {
            let rows: Vec<serde_json::Value> = self
                .hardware_live(proto, family, now, ttl)
                .map(|(key, e)| {
                    let mut row: serde_json::Map<String, serde_json::Value> =
                        e.fields.iter().map(|(k, v)| (k.clone(), serde_json::Value::String(v.clone()))).collect();
                    row.insert("key".into(), key.clone().into());
                    row.insert("first_seen".into(), e.first_seen.into());
                    row.insert("age_secs".into(), now.saturating_sub(e.last_seen).into());
                    serde_json::Value::Object(row)
                })
                .collect();
            let by_proto = out.entry(proto.to_string()).or_insert_with(|| serde_json::json!({}));
            by_proto[*family] = serde_json::Value::Array(rows);
        }
        serde_json::Value::Object(out)
    }
}

#[cfg(test)]
mod tests {
    use crate::hardware_bus::classify;
    use crate::state::test_support::*;

    #[test]
    fn a_restated_thing_is_shown_and_a_silent_one_is_not() {
        let mut st = test_state(120);
        st.record_hardware_bus(classify("APK.audio/System/Protocols/nic/Device/Interface/aa:bb/ipv4", b"10.0.0.2/24").unwrap());
        st.record_hardware_bus(classify("APK.audio/System/Protocols/nic/Device/Interface/aa:bb/name", b"eth0").unwrap());
        let now = crate::state::now_secs();
        let v = st.hardware_json(now, 120);
        assert_eq!(v["nic"]["interfaces"][0]["name"], "eth0");
        assert_eq!(v["nic"]["interfaces"][0]["ipv4"], "10.0.0.2/24");
        assert_eq!(v["bluetooth"]["peers"].as_array().unwrap().len(), 0);
        assert_eq!(st.hardware_count("nic", "interfaces", now, 120), 1);
        // Past the TTL it is not shown.
        assert_eq!(st.hardware_count("nic", "interfaces", now + 121, 120), 0);
        // An empty payload clears the field, not the thing.
        st.record_hardware_bus(classify("APK.audio/System/Protocols/nic/Device/Interface/aa:bb/ipv4", b"").unwrap());
        assert!(st.hardware_json(now, 120)["nic"]["interfaces"][0].get("ipv4").is_none());
    }
}
