// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Plugin-NIC's, Plugin-WIFI's and Plugin-BLUETOOTH's things, and the Network
//! / Wi-Fi / Bluetooth tabs.
//!
//! The rows are built from each thing's `Discovery/{nic,lldp,wifi,bluetooth}/+/record`
//! (`extra.nicInterface` … `extra.bluetoothPeer`) by `reported.rs`, ROAD-3437
//! step 3: the engine no longer reads the plugins' unretained private leaves.
//! A row is a REPORTED thing: it dies when its agent withdraws the record,
//! when the agent's proof ages past its window, or with the agent — into the
//! graveyard, never forgotten silently.
//!
//! THE TAB'S SHAPE IS UNCHANGED: `{proto: {family: [{key, age_secs,
//! first_seen, ...fields}]}}`, fields under the plugins' own leaf names. The
//! record carries no per-sweep measurement (signal, RSSI, counters), so those
//! columns are the plugins' panels' now; the two counts the tables showed are
//! counted here from the rows themselves (`networks_heard`, `peers`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::state::DiscoveryState;

/// (proto, the name the status JSON gives the family) — every family a tab draws.
pub const FAMILIES: &[(&str, &str)] = &[
    ("nic", "interfaces"),
    ("nic", "neighbors"),
    ("nic", "partners"),
    ("bluetooth", "controllers"),
    ("bluetooth", "peers"),
    ("wifi", "radios"),
    ("wifi", "networks"),
];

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
    /// Every row of one family. A row on the table is alive by the
    /// lifecycle's judgement (`reported.rs`), so nothing is filtered here.
    fn hardware_rows(&self, proto: &str, family: &str) -> impl Iterator<Item = (&String, &HardwareEntry)> {
        self.hardware.iter().filter(move |((p, f, _), _)| p == proto && f == family).map(|((_, _, k), e)| (k, e))
    }

    pub fn hardware_count(&self, proto: &str, family: &str) -> usize {
        self.hardware_rows(proto, family).count()
    }

    /// What a row counts of the others: a radio, the networks it hears; a
    /// controller, the peers heard through it.
    fn hardware_counted(&self, proto: &str, family: &str, e: &HardwareEntry) -> Option<(&'static str, usize)> {
        match (proto, family) {
            ("wifi", "radios") => {
                let names: Vec<&String> = ["name", "interface"].iter().filter_map(|k| e.fields.get(*k)).collect();
                let n = self
                    .hardware_rows("wifi", "networks")
                    .filter(|(_, net)| net.fields.get("heard_by").is_some_and(|h| h.split(',').any(|r| names.iter().any(|n| n.as_str() == r.trim()))))
                    .count();
                Some(("networks_heard", n))
            }
            ("bluetooth", "controllers") => {
                let adapter = e.fields.get("adapter")?;
                Some(("peers", self.hardware_rows("bluetooth", "peers").filter(|(_, p)| p.fields.get("adapter") == Some(adapter)).count()))
            }
            _ => None,
        }
    }

    /// `{proto: {family: [{key, age_secs, first_seen, ...fields}]}}` — every
    /// family of [`FAMILIES`] present, empty when nothing is live.
    pub fn hardware_json(&self, now: u64) -> serde_json::Value {
        let mut out = serde_json::Map::new();
        for (proto, family) in FAMILIES {
            let rows: Vec<serde_json::Value> = self
                .hardware_rows(proto, family)
                .map(|(key, e)| {
                    let mut row: serde_json::Map<String, serde_json::Value> =
                        e.fields.iter().map(|(k, v)| (k.clone(), serde_json::Value::String(v.clone()))).collect();
                    if let Some((field, n)) = self.hardware_counted(proto, family, e) {
                        row.insert(field.into(), n.to_string().into());
                    }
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
    use crate::state::now_secs;
    use crate::state::test_support::*;
    use crate::state::wires::reported::test_feed::{record, say_now, withdraw};

    #[test]
    fn a_reported_thing_is_shown_and_a_withdrawn_one_is_not() {
        let mut st = test_state(120);
        st.agents.pulse("nic", now_secs());
        say_now(&mut st, "nic", &record("nic", "nic:aa-bb", "aa:bb", "eth0", serde_json::json!({
            "nicInterface": {"key": "aa_bb", "name": "eth0", "ipv4": "10.0.0.2/24"}})));
        let now = now_secs();
        let v = st.hardware_json(now);
        assert_eq!(v["nic"]["interfaces"][0]["name"], "eth0");
        assert_eq!(v["nic"]["interfaces"][0]["ipv4"], "10.0.0.2/24");
        assert_eq!(v["nic"]["interfaces"][0]["key"], "aa_bb");
        assert_eq!(v["bluetooth"]["peers"].as_array().unwrap().len(), 0);
        assert_eq!(st.hardware_count("nic", "interfaces"), 1);
        withdraw(&mut st, "nic", "nic:aa-bb");
        assert_eq!(st.hardware_count("nic", "interfaces"), 0);
        assert_eq!(st.deaths.iter().filter(|d| d.kind == "nic").count(), 1, "into the graveyard");
    }

    #[test]
    fn a_radio_counts_the_networks_it_hears() {
        let mut st = test_state(120);
        st.agents.pulse("wifi", now_secs());
        say_now(&mut st, "wifi", &record("wifi", "wifi:r1", "r1", "radio", serde_json::json!({
            "wifiRadio": {"key": "r1", "name": "wlp2s0", "interface": "wlp2s0"}})));
        say_now(&mut st, "wifi", &record("wifi", "wifi:n1", "n1", "net", serde_json::json!({
            "wifiNetwork": {"key": "n1", "ssid": "bench", "heardBy": "wlp2s0"}})));
        let v = st.hardware_json(now_secs());
        assert_eq!(v["wifi"]["radios"][0]["networks_heard"], "1");
        assert_eq!(v["wifi"]["networks"][0]["heard_by"], "wlp2s0");
    }
}
