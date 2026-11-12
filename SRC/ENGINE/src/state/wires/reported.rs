// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Every `reported` thing, from its three contract documents into the rows of
//! the engine's existing tables. ROAD-3437 step 3.
//!
//! Owns: the one judgement of when a reported thing is alive, and the mapping
//! of a `DeviceRecord` and its typed `extra` into each table's entry — the
//! serial/USB VISA instruments, MIDI ports, RAVENNA streams, Plugin-PTP's
//! clocks, and the NIC / Wi-Fi / Bluetooth things. The tabs' JSON is built
//! from those tables exactly as before (`visa_serial.rs`, `midi.rs`,
//! `ravenna.rs`, `ptp/view.rs`, `hardware.rs`).
//!
//! ALIVE (contracts/DISCOVERY-LIFECYCLE.md, stage 4, for `reported`): the
//! thing has a record, its `…/verified` proof is younger than its agent's
//! restatement period ×3 (never above `VERIFIED_TTL_SECS`, 300 s), the agent's
//! pulse is live, and its status document does not say offline. The record is
//! identity and never liveness: a record with a stale proof is dead. Anything
//! else retracts the thing's rows — into the graveyard, through `bury`, with
//! the reason in words. A thing comes back when its agent proves it again.

use std::collections::BTreeMap;

use apkaudio_contracts::device_record::DeviceRecord;
use apkaudio_contracts::topics::sanitize_segment;

use crate::discovery_bus::DiscoveryWord;
use crate::scanner::DiscoveredDevice;
use crate::state::lifecycle::{Death, PluginPtpClock, RowRef, SerialInstrument};
use crate::state::{now_secs, DeathRecord, DiscoveryState, HardwareEntry, MidiPortEntry, RavennaStreamEntry};

/// The extra variants the hardware tables are built from:
/// (extra key, the table's proto, the status JSON's family).
pub const HARDWARE_EXTRAS: &[(&str, &str, &str)] = &[
    ("nicInterface", "nic", "interfaces"),
    ("nicNeighbor", "nic", "neighbors"),
    ("nicPartner", "nic", "partners"),
    ("wifiRadio", "wifi", "radios"),
    ("wifiNetwork", "wifi", "networks"),
    ("bluetoothController", "bluetooth", "controllers"),
    ("bluetoothPeer", "bluetooth", "peers"),
];

/// One row a record becomes.
enum Row {
    Serial(SerialInstrument),
    Midi(MidiPortEntry),
    Ravenna(RavennaStreamEntry),
    Ptp(PluginPtpClock),
    Hardware(HardwareEntry),
}

fn agent_name(token: &str) -> String {
    format!("Plugin-{}", token.to_ascii_uppercase())
}

fn secs_of(iso: &str) -> u64 {
    apkaudio_contracts::time::unix_ms_from_iso(iso).map(|ms| (ms.max(0) / 1000) as u64).unwrap_or(0)
}

fn some_text(v: &Option<String>) -> Option<String> {
    v.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// `camelCase` → `snake_case`: the extra's names back to the plugins' leaf names.
fn snake(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 4);
    for c in key.chars() {
        if c.is_ascii_uppercase() {
            out.push('_');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// `USB0::0x0957::0xFFEF::CN03480580::INSTR` → `0957:ffef:CN03480580` — the
/// Serial tab's key for the same device (serial as the device reports it).
pub fn usb_key(resource: &str) -> Option<String> {
    let parts: Vec<&str> = resource.trim().split("::").collect();
    if parts.len() < 4 || !parts[0].to_ascii_uppercase().starts_with("USB") {
        return None;
    }
    let hex = |s: &str| {
        let s = s.trim();
        let s = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
        u16::from_str_radix(s, 16).ok().map(|v| format!("{v:04x}"))
    };
    let mut key = format!("{}:{}", hex(parts[1])?, hex(parts[2])?);
    if parts.len() >= 5 && !parts[3].trim().is_empty() {
        key.push(':');
        key.push_str(parts[3].trim());
    }
    Some(key)
}

/// A serial / USB VISA instrument. ONLY `ASRL` AND `USB` RESOURCES, and only
/// one that answered `*IDN?`: the engine probes the LAN itself, and a mute
/// port is the Serial tab's to show. Filed by the adapter's serial, not the
/// instrument's — every 34401A on the bench says serial `0`.
fn visa_rows(rec: &DeviceRecord, topic: &str, first: u64, at: u64) -> Vec<(RowRef, Row)> {
    let Some(x) = rec.extra.as_ref().and_then(|e| e.visa.as_ref()) else { return Vec::new() };
    let resource = x.resource.trim().to_string();
    let usb = usb_key(&resource);
    let raw_idn = some_text(&rec.raw_idn).unwrap_or_default();
    if (!resource.starts_with("ASRL") && usb.is_none()) || raw_idn.is_empty() {
        return Vec::new();
    }
    let port = match (some_text(&x.port), &usb) {
        (Some(p), _) => p,
        (None, Some(key)) => key.clone(),
        _ => resource.trim_start_matches("ASRL").trim_end_matches("::INSTR").to_string(),
    };
    let id = match (&usb, some_text(&x.usb_serial)) {
        (Some(key), _) => format!("usbtmc:{key}"),
        (None, Some(s)) => format!("usb:{s}"),
        (None, None) => resource.clone(),
    };
    let dev = DiscoveredDevice {
        id,
        ip: port,
        port: 0,
        protocol: "visa".to_string(),
        family: crate::scanner::device_family(&rec.model, &rec.make),
        make: rec.make.clone(),
        model: rec.model.clone(),
        serial: rec.serial.clone().unwrap_or_default(),
        firmware: rec.firmware.clone().unwrap_or_default(),
        raw_idn,
        resource,
        status: rec.status.to_string(),
        is_online: true,
        first_seen: first,
        last_seen: at,
        mac: String::new(),
        identified_at: at,
        ..Default::default()
    };
    vec![(RowRef::Serial(topic.to_string()), Row::Serial(SerialInstrument(dev)))]
}

/// One row per `{Input|Output}/Dev{n}` the port name holds.
fn midi_rows(rec: &DeviceRecord, topic: &str, first: u64, at: u64) -> Vec<(RowRef, Row)> {
    let Some(x) = rec.extra.as_ref().and_then(|e| e.midi.as_ref()) else { return Vec::new() };
    let ports: Vec<(String, i64)> = if x.ports.is_empty() {
        vec![(x.direction.to_string(), x.port_index)]
    } else {
        x.ports.iter().map(|p| (p.direction.to_string(), p.port_index)).collect()
    };
    ports
        .into_iter()
        .map(|(direction, index)| {
            let key = format!("{}/Dev{index}", if direction == "input" { "Input" } else { "Output" });
            let row = MidiPortEntry {
                key: key.clone(),
                direction,
                name: rec.address.clone(),
                presence_topic: topic.to_string(),
                first_seen: first,
                last_seen: at,
            };
            (RowRef::Midi(key), Row::Midi(row))
        })
        .collect()
}

/// One row per stream the node announces, keyed `{host}/{stream}` as the
/// plugin's own tree files it, with the fields named as its leaves are.
fn ravenna_rows(rec: &DeviceRecord, first: u64, at: u64) -> Vec<(RowRef, Row)> {
    let Some(x) = rec.extra.as_ref().and_then(|e| e.ravenna.as_ref()) else { return Vec::new() };
    let host = sanitize_segment(&rec.address);
    x.streams
        .iter()
        .map(|s| {
            let stream = sanitize_segment(&s.session);
            let mut fields = BTreeMap::new();
            let mut put = |k: &str, v: Option<String>| {
                if let Some(v) = v.filter(|v| !v.trim().is_empty()) {
                    fields.insert(k.to_string(), v);
                }
            };
            put("stream", Some(s.session.clone()));
            put("host", Some(rec.address.clone()));
            put("format", s.format.clone());
            put("sample_rate", s.sample_rate.map(|v| v.to_string()));
            put("channels", s.channels.map(|v| v.to_string()));
            put("destination", s.destination.clone());
            put("rtp_port", s.rtp_port.map(|v| v.to_string()));
            put("ptime_ms", s.ptime_ms.clone());
            put("clock_domain", s.clock_domain.clone());
            put("refclk", s.refclk.clone());
            put("direction", s.direction.clone());
            put("status", Some(rec.status.to_string()));
            let key = format!("{host}/{stream}");
            let row = RavennaStreamEntry { host: host.clone(), stream, fields, first_seen: first, last_seen: at };
            (RowRef::Ravenna(key), Row::Ravenna(row))
        })
        .collect()
}

/// The clock, as the leaves `ptp/view.rs` draws: the message tally is the
/// plugin's working detail, so the record carries the SET of types heard.
fn ptp_rows(rec: &DeviceRecord, first: u64, at: u64) -> Vec<(RowRef, Row)> {
    let Some(x) = rec.extra.as_ref().and_then(|e| e.ptp.as_ref()) else { return Vec::new() };
    let id: &str = &rec.device_id;
    let seg = rec.serial.clone().unwrap_or_else(|| id.split_once(':').map(|(_, k)| k.to_string()).unwrap_or_default());
    let mut leaves = BTreeMap::new();
    leaves.insert("clock_id".to_string(), x.clock_identity.clone());
    leaves.insert("domain".to_string(), x.domain.to_string());
    if let Some(p) = x.port {
        leaves.insert("port".to_string(), p.to_string());
    }
    if !x.message_types.is_empty() {
        leaves.insert("messages".to_string(), x.message_types.iter().map(|t| format!("{t} ×1")).collect::<Vec<_>>().join(", "));
    }
    // Proven inside its window: heard now, in `apkaudio_contracts::presence`'s words.
    leaves.insert("last_online".to_string(), "-1".to_string());
    let row = PluginPtpClock { seg: seg.clone(), leaves, first_seen: first, last_seen: at };
    vec![(RowRef::PtpPlugin(seg), Row::Ptp(row))]
}

/// A NIC / Wi-Fi / Bluetooth thing: `key` is its row key, every other field
/// is shown under the plugin's own leaf name.
fn hardware_rows(rec: &DeviceRecord, first: u64, at: u64) -> Vec<(RowRef, Row)> {
    let Some(extra) = rec.extra.as_ref().and_then(|e| serde_json::to_value(e).ok()) else { return Vec::new() };
    let mut out = Vec::new();
    for (variant, proto, family) in HARDWARE_EXTRAS {
        let Some(obj) = extra.get(*variant).and_then(|v| v.as_object()) else { continue };
        let Some(key) = obj.get("key").and_then(|k| k.as_str()).filter(|k| !k.is_empty()) else { continue };
        let fields: BTreeMap<String, String> = obj
            .iter()
            .filter(|(k, _)| k.as_str() != "key")
            .filter_map(|(k, v)| v.as_str().filter(|s| !s.is_empty()).map(|s| (snake(k), s.to_string())))
            .collect();
        let id = (proto.to_string(), family.to_string(), key.to_string());
        let row = HardwareEntry {
            proto: proto.to_string(),
            family: family.to_string(),
            key: key.to_string(),
            fields,
            first_seen: first,
            last_seen: at,
        };
        out.push((RowRef::Hardware(id), Row::Hardware(row)));
    }
    out
}

impl DiscoveryState {
    /// One document of one reported thing, off the bus. Returns the deaths it
    /// caused — already in the graveyard; the caller reports them.
    pub fn record_discovery(&mut self, word: DiscoveryWord) -> Vec<DeathRecord> {
        let now = now_secs();
        let topic = word.thing_topic();
        if let DiscoveryWord::Status { protocol, doc, .. } = &word {
            // The MIDI and RAVENNA tabs show each status document as said.
            match protocol.as_str() {
                "midi" => self.midi_presence.said(topic.clone(), doc.clone()),
                "ravenna" => self.ravenna_presence.said(topic.clone(), doc.clone()),
                _ => {}
            }
        }
        let thing = self.reported.thing(&topic, word.protocol(), word.device_id());
        match word {
            DiscoveryWord::Status { doc, .. } => thing.status = doc,
            DiscoveryWord::Record { record, .. } => thing.record = record.map(|r| *r),
            DiscoveryWord::Verified { proof, .. } => thing.proof = proof,
        }
        let deaths = self.project(&topic, now);
        self.bury(deaths)
    }

    /// The CHECK for every reported thing (DISCOVERY-LIFECYCLE stage 4): one
    /// whose proof aged past its window, or whose agent died, is retracted;
    /// one that is alive again but holds no rows is put back. Called by the
    /// reaper; the deaths go to `bury` there.
    pub(in crate::state) fn reap_reported_things(&mut self, now: u64) -> Vec<Death> {
        let due: Vec<String> = self
            .reported
            .iter()
            .filter(|(_, t)| match self.verdict(t, now) {
                // Alive, but not (all) on its tables: an agent that came back.
                Ok(()) => t.record.is_some() && (t.rows.is_empty() || !t.rows.iter().all(|r| self.row_held(r))),
                Err(_) => t.rows.iter().any(|r| self.row_held(r)),
            })
            .map(|(topic, _)| topic.clone())
            .collect();
        due.iter().flat_map(|topic| self.project(topic, now)).collect()
    }

    /// Alive by the one judgement below — for readers outside this module that
    /// need the answer and not the words (the device setup, report/setup.rs).
    pub(in crate::state) fn reported_alive(&self, t: &crate::state::lifecycle::ReportedThing, now: u64) -> bool {
        self.verdict(t, now).is_ok()
    }

    /// Alive, or why not — in words that name the agent.
    fn verdict(&self, t: &crate::state::lifecycle::ReportedThing, now: u64) -> Result<(), String> {
        let Some((at, by)) = &t.proof else {
            return Err(format!("{} withdrew its proof (…/verified cleared: offline, departed or retired)", agent_name(&t.protocol)));
        };
        if t.record.is_none() {
            return Err(format!("{} withdrew its record (…/record cleared: offline, departed or retired)", agent_name(by)));
        }
        if let Some(doc) = &t.status {
            let said = serde_json::to_vec(doc).ok().and_then(|b| apkaudio_contracts::discovery_presence::parse(&b));
            if said.is_some_and(|d| !apkaudio_contracts::discovery_presence::is_online(&d)) {
                return Err(format!("left: {} says it is offline", agent_name(by)));
            }
        }
        let ttl = self.agents.reported_ttl(by);
        let age = now.saturating_sub(*at);
        if age > ttl {
            return Err(format!("{} has not re-verified it for {age}s (TTL {ttl}s)", agent_name(by)));
        }
        if let Some(why) = self.agents.dead(by, now) {
            return Err(why);
        }
        Ok(())
    }

    /// Make the tables say what the thing at `topic` is now: its rows put
    /// (or refreshed) while it is alive, and every row it no longer is
    /// retracted — the deaths handed back for `bury`.
    fn project(&mut self, topic: &str, now: u64) -> Vec<Death> {
        let Some(t) = self.reported.get(topic).cloned() else { return Vec::new() };
        let (want, why) = match (self.verdict(&t, now), &t.record, &t.proof) {
            (Ok(()), Some(rec), Some((at, _))) => {
                let first = secs_of(&rec.first_seen).min(*at).max(1);
                let mut rows = visa_rows(rec, topic, first, *at);
                rows.extend(midi_rows(rec, topic, first, *at));
                rows.extend(ravenna_rows(rec, first, *at));
                rows.extend(ptp_rows(rec, first, *at));
                rows.extend(hardware_rows(rec, first, *at));
                if rec.extra.as_ref().is_some_and(|e| e.ravenna.is_some()) {
                    self.ravenna_host_presence.said(sanitize_segment(&rec.address), Some(topic.to_string()));
                }
                (rows, None)
            }
            (Err(why), _, _) => (Vec::new(), Some(why)),
            _ => (Vec::new(), None),
        };
        let refs: Vec<RowRef> = want.iter().map(|(r, _)| r.clone()).collect();
        let agent = t.proof.as_ref().map(|(_, by)| by.clone()).unwrap_or_else(|| t.protocol.clone());
        let mut deaths = Vec::new();
        for r in t.rows.iter().filter(|r| !refs.contains(r)) {
            let reason = why.clone().unwrap_or_else(|| format!("left: no longer in {}'s record of {}", agent_name(&agent), t.device_id));
            deaths.extend(self.retract_row(r, now, reason));
        }
        let again = format!("{} proved it again", agent_name(&agent));
        for (r, row) in want {
            self.put_row(r, row, &again);
        }
        self.reported.set_rows(topic, refs);
        deaths
    }

    /// Is the row still on its table? (`reap_agents` takes rows without
    /// asking this mirror.)
    fn row_held(&self, r: &RowRef) -> bool {
        match r {
            RowRef::Serial(k) => self.serial_instruments.contains_key(k),
            RowRef::Midi(k) => self.midi_ports.contains_key(k),
            RowRef::Ravenna(k) => self.ravenna_streams.contains_key(k),
            RowRef::PtpPlugin(k) => self.ptp_plugin_clocks.contains_key(k),
            RowRef::Hardware(k) => self.hardware.contains_key(k),
        }
    }

    fn retract_row(&mut self, r: &RowRef, now: u64, reason: String) -> Option<Death> {
        match r {
            RowRef::Serial(k) => self.serial_instruments.retract(k, now, reason),
            RowRef::Midi(k) => self.midi_ports.retract(k, now, reason),
            RowRef::Ravenna(k) => self.ravenna_streams.retract(k, now, reason),
            RowRef::PtpPlugin(k) => self.ptp_plugin_clocks.retract(k, now, reason),
            RowRef::Hardware(k) => self.hardware.retract(k, now, reason),
        }
    }

    fn put_row(&mut self, r: RowRef, row: Row, why: &str) {
        let seen = match (r, row) {
            (RowRef::Serial(k), Row::Serial(dev)) => self.serial_instruments.see(k, dev),
            (RowRef::Midi(k), Row::Midi(port)) => {
                let (dir, name) = (port.direction.clone(), port.name.clone());
                let seen = self.midi_ports.see(k, port);
                if seen.news {
                    self.add_event("midi", "midi", &format!("MIDI {dir} port: {name}"),
                        serde_json::json!({"action": "midi_port_seen", "port": name, "direction": dir}));
                }
                seen
            }
            (RowRef::Ravenna(k), Row::Ravenna(stream)) => {
                let (host, name) = (stream.host.clone(), stream.stream.clone());
                let seen = self.ravenna_streams.see(k, stream);
                if seen.news {
                    self.add_event("ravenna", "ravenna", &format!("RAVENNA stream: {name} on {host}"),
                        serde_json::json!({"action": "ravenna_stream_seen", "host": host, "stream": name}));
                }
                seen
            }
            (RowRef::PtpPlugin(k), Row::Ptp(clock)) => self.ptp_plugin_clocks.see(k, clock),
            (RowRef::Hardware(k), Row::Hardware(entry)) => self.hardware.see(k, entry),
            _ => return,
        };
        self.note_seen(&seen, why);
    }
}

#[cfg(test)]
pub(crate) mod test_feed {
    //! Feeding a reported thing's three documents, for the tests of every
    //! table built from them.
    use crate::discovery_bus::classify;
    use crate::state::{now_secs, DeathRecord, DiscoveryState};

    /// The thing's status topic for `protocol` / `device_id`.
    pub fn topic(protocol: &str, device_id: &str) -> String {
        format!("APK.audio/Discovery/{protocol}/{device_id}")
    }

    /// A record body: the given extra (JSON) on an otherwise plain record.
    pub fn record(protocol: &str, device_id: &str, address: &str, model: &str, extra: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "schemaVersion": 1, "protocol": protocol, "deviceId": device_id, "deviceClass": "",
            "make": "", "model": model, "address": address, "status": "identified",
            "firstSeen": "2026-10-31T10:00:00.000Z", "lastSeen": "2026-10-31T10:00:00.000Z",
            "extra": extra,
        })
    }

    /// Say `record` and a proof by `by` at `at` (unix seconds); the deaths.
    pub fn say(st: &mut DiscoveryState, by: &str, rec: &serde_json::Value, at: u64) -> Vec<DeathRecord> {
        let t = topic(rec["protocol"].as_str().unwrap(), rec["deviceId"].as_str().unwrap());
        let mut out = st.record_discovery(classify(&format!("{t}/record"), rec.to_string().as_bytes()).unwrap());
        let proof = serde_json::json!({
            "verifiedAt": apkaudio_contracts::time::iso_from_unix_ms(at as i64 * 1000), "by": by,
        });
        out.extend(st.record_discovery(classify(&format!("{t}/verified"), proof.to_string().as_bytes()).unwrap()));
        out
    }

    /// Say it, proven now.
    pub fn say_now(st: &mut DiscoveryState, by: &str, rec: &serde_json::Value) -> Vec<DeathRecord> {
        say(st, by, rec, now_secs())
    }

    /// The agent cleared the thing's record and proof (offline / departed).
    pub fn withdraw(st: &mut DiscoveryState, protocol: &str, device_id: &str) -> Vec<DeathRecord> {
        let t = topic(protocol, device_id);
        let mut out = st.record_discovery(classify(&format!("{t}/verified"), b"").unwrap());
        out.extend(st.record_discovery(classify(&format!("{t}/record"), b"").unwrap()));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::test_feed::*;
    use super::*;
    use crate::state::test_support::test_state;

    fn live(st: &mut DiscoveryState) {
        for t in ["midi", "ravenna", "ptp", "nic", "wifi", "bluetooth", "visa"] {
            st.agents.pulse(t, now_secs());
        }
    }

    fn node(streams: serde_json::Value) -> serde_json::Value {
        record("ravenna", "ravenna:WBS-32ME-RIGHT.local", "WBS-32ME-RIGHT.local", "WBS-32ME-RIGHT.local",
            serde_json::json!({"ravenna": {"streams": streams}}))
    }

    #[test]
    fn a_node_record_becomes_one_row_per_stream_with_the_leaf_names() {
        let mut st = test_state(60);
        live(&mut st);
        say_now(&mut st, "ravenna", &node(serde_json::json!([
            {"session": "32ME-STREAM-1", "format": "L24/48000/8", "channels": 8, "destination": "239.1.44.176", "rtpPort": 5004},
            {"session": "32ME STREAM 2", "destination": "239.1.44.177"},
        ])));
        assert_eq!(st.ravenna_streams.len(), 2);
        let s = &st.ravenna_streams["WBS-32ME-RIGHT_local/32ME-STREAM-1"];
        assert_eq!(s.fields["destination"], "239.1.44.176");
        assert_eq!((s.fields["channels"].as_str(), s.fields["rtp_port"].as_str()), ("8", "5004"));
        let v = st.ravenna_json(now_secs());
        assert_eq!(v["streams"].as_array().unwrap().len(), 2);
        assert!(v["streams"][0]["presence"].is_null(), "no status said yet");
        // A stream dropped from the record dies; the node and its other stream stay.
        let deaths = say_now(&mut st, "ravenna", &node(serde_json::json!([{"session": "32ME-STREAM-1"}])));
        assert_eq!(deaths.len(), 1);
        assert!(deaths[0].reason.contains("no longer in Plugin-RAVENNA's record"), "{}", deaths[0].reason);
        assert_eq!(st.ravenna_streams.len(), 1);
    }

    #[test]
    fn a_stale_proof_is_death_even_with_a_record() {
        let mut st = test_state(60);
        live(&mut st);
        st.agents.declare_verify_period("ravenna", Some(0));
        say_now(&mut st, "ravenna", &node(serde_json::json!([{"session": "A"}])));
        assert_eq!(st.ravenna_streams.len(), 1);
        // Departures-only: period 60 s, so the window is 180 s.
        assert_eq!(st.agents.reported_ttl("ravenna"), 180);
        let dead = st.reap_reported_things(now_secs() + 181);
        assert_eq!(dead.len(), 1);
        assert!(dead[0].record.reason.contains("has not re-verified it"), "{}", dead[0].record.reason);
    }

    #[test]
    fn a_withdrawn_record_buries_and_a_new_proof_brings_it_back() {
        let mut st = test_state(60);
        live(&mut st);
        let rec = node(serde_json::json!([{"session": "A"}]));
        say_now(&mut st, "ravenna", &rec);
        let deaths = withdraw(&mut st, "ravenna", "ravenna:WBS-32ME-RIGHT.local");
        assert_eq!(deaths.len(), 1);
        assert!(deaths[0].reason.contains("withdrew its proof"), "{}", deaths[0].reason);
        assert!(st.ravenna_streams.is_empty());
        assert_eq!(st.deaths.iter().filter(|d| d.kind == "ravenna").count(), 1);
        say_now(&mut st, "ravenna", &rec);
        assert_eq!(st.ravenna_streams.len(), 1);
        assert_eq!(st.deaths.iter().filter(|d| d.kind == "ravenna").count(), 0, "proven again: exhumed");
    }

    #[test]
    fn a_status_that_says_offline_retracts_the_rows() {
        let mut st = test_state(60);
        live(&mut st);
        say_now(&mut st, "ravenna", &node(serde_json::json!([{"session": "A"}])));
        let off = br#"{"lastDiscovered":"2026-10-31T10:00:00.000Z","lastOffline":"2026-10-31T10:05:00.000Z","lastOnline":"2026-10-31T10:00:00.000Z"}"#;
        let deaths = st.record_discovery(crate::discovery_bus::classify(&topic("ravenna", "ravenna:WBS-32ME-RIGHT.local"), off).unwrap());
        assert_eq!(deaths.len(), 1);
        assert!(deaths[0].reason.starts_with("left:"), "{}", deaths[0].reason);
        assert_eq!(st.ravenna_presence.len(), 1, "and the tab shows the document");
    }

    #[test]
    fn a_bidirectional_midi_name_is_two_ports() {
        let mut st = test_state(60);
        live(&mut st);
        let name = "Keystation 88 MK3:Keystation 88 MK3 MIDI 1 20:0";
        say_now(&mut st, "midi", &record("midi", "midi:Keystation", name, name, serde_json::json!({"midi": {
            "direction": "input", "portIndex": 1,
            "ports": [{"direction": "input", "portIndex": 1}, {"direction": "output", "portIndex": 2}]}})));
        assert_eq!(st.midi_ports.len(), 2);
        assert_eq!(st.midi_ports["Output/Dev2"].name, name);
        assert_eq!(st.midi_ports["Input/Dev1"].presence_topic, topic("midi", "midi:Keystation"));
        assert!(st.midi_hardware_present());
    }

    #[test]
    fn a_ptp_clock_record_draws_as_the_plugin_rows() {
        let mut st = test_state(60);
        live(&mut st);
        say_now(&mut st, "ptp", &serde_json::json!({
            "schemaVersion": 1, "protocol": "ptp", "deviceId": "ptp:00_0A_92_FF_FE_01_56_A3-1-d0", "deviceClass": "Clock",
            "make": "-", "model": "PTP Clock", "serial": "00_0A_92_FF_FE_01_56_A3-1-d0", "address": "00_0A_92_FF_FE_01_56_A3-1-d0",
            "status": "identified", "firstSeen": "2026-10-31T10:00:00.000Z", "lastSeen": "2026-10-31T10:00:00.000Z",
            "extra": {"ptp": {"clockIdentity": "00:0A:92:FF:FE:01:56:A3", "domain": 0, "port": 1, "messageTypes": ["Pdelay_Req", "Sync"]}}}));
        let rows = st.ptp_plugin_rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["clock_identity"], "00:0A:92:FF:FE:01:56:A3");
        assert_eq!(rows[0]["port"], 1);
        assert_eq!(rows[0]["alive"], true);
        assert_eq!(rows[0]["detail"]["delay_mechanism"], "P2P");
    }

    #[test]
    fn hardware_extras_keep_the_tabs_shape() {
        let mut st = test_state(60);
        live(&mut st);
        say_now(&mut st, "nic", &record("nic", "nic:34-5a-60-be-6f-e8", "34:5a:60:be:6f:e8", "eth0 — igb", serde_json::json!({
            "nicInterface": {"key": "34_5a_60_be_6f_e8", "name": "eth0", "ipv4": "44.44.44.168/16", "partnerSystem": "core-sw-1"}})));
        say_now(&mut st, "bluetooth", &record("bluetooth", "bluetooth:D2-cd", "D2:cd", "x", serde_json::json!({
            "bluetoothController": {"key": "hci0", "adapter": "hci0", "name": "box"}})));
        say_now(&mut st, "bluetooth", &record("bluetooth", "bluetooth:D2-ee", "D2:ee", "x", serde_json::json!({
            "bluetoothPeer": {"key": "D2_ee", "name": "Headphones", "adapter": "hci0", "addressType": "random"}})));
        let now = now_secs();
        let v = st.hardware_json(now);
        let i = &v["nic"]["interfaces"][0];
        assert_eq!((i["key"].as_str(), i["name"].as_str(), i["partner_system"].as_str()), (Some("34_5a_60_be_6f_e8"), Some("eth0"), Some("core-sw-1")));
        assert!(i.get("first_seen").is_some() && i.get("age_secs").is_some());
        assert_eq!(v["bluetooth"]["peers"][0]["address_type"], "random");
        assert_eq!(v["bluetooth"]["controllers"][0]["peers"], "1", "counted from the peers it hears");
        assert_eq!(v["wifi"]["networks"].as_array().unwrap().len(), 0);
        assert_eq!(st.hardware_count("nic", "interfaces"), 1);
    }

    #[test]
    fn a_serial_visa_record_is_filed_by_its_adapter_and_a_lan_one_is_not_here() {
        let mut st = test_state(60);
        live(&mut st);
        let mut rec = record("visa", "visa:ASRL-dev-ttyUSB0::INSTR", "ASRL/dev/ttyUSB0::INSTR", "34401A", serde_json::json!({
            "visa": {"resource": "ASRL/dev/ttyUSB0::INSTR", "port": "/dev/ttyUSB0", "usbSerial": "EGCQb2A8J14"}}));
        rec["make"] = "HEWLETT-PACKARD".into();
        rec["rawIdn"] = "HEWLETT-PACKARD,34401A,0,11-5-3".into();
        say_now(&mut st, "visa", &rec);
        let d = st.serial_instruments.values().next().expect("an instrument");
        assert_eq!((d.id.as_str(), d.ip.as_str()), ("usb:EGCQb2A8J14", "/dev/ttyUSB0"));
        assert!(d.is_online);
        let mut lan = record("visa", "visa:MY1", "TCPIP0::44.44.44.152::INSTR", "33220A", serde_json::json!({
            "visa": {"resource": "TCPIP0::44.44.44.152::INSTR"}}));
        lan["rawIdn"] = "Agilent,33220A,MY1,2".into();
        say_now(&mut st, "visa", &lan);
        assert_eq!(st.serial_instruments.len(), 1, "the engine probes the LAN itself");
        assert_eq!(usb_key("USB0::0x0957::0xFFEF::CN03480580::INSTR").as_deref(), Some("0957:ffef:CN03480580"));
    }
}
