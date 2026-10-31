// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! THE SETUP: every live device as a full input and output list — what SPOG
//! builds its console from.
//!
//! The engine already knows each device and what it carries, in pieces: the
//! roster (who is there), the Dante controller (tx and rx channels, and what
//! feeds each rx), the RAVENNA/SDP sessions (the streams a host advertises),
//! the cast and VISA hunters. This joins the pieces per device into one
//! document and publishes it RETAINED at
//!
//!     APK.audio/Discovery/_engine/setup/<key>
//!
//! (`topics::discovery_engine("setup", [key])`), and serves the same list at
//! `GET /api/setup`. SPOG subscribes to `…/_engine/setup/+` and builds itself
//! from what arrives: a device's OUTPUTS are its sources, its INPUTS its
//! destinations.
//!
//! IDENTITY IS SERIAL OR MAC, NEVER IP. `id` is `mac:<mac>` when the device has
//! one, else the instrument's contract id (`presence_device_id`), else the
//! roster key. `key` is `id` folded to one topic segment. `serial` and `mac`
//! are carried so a consumer can join the device's GUI panel
//! (`System/Gui/Panels/<k>`, whose `device.serial` is the same value).
//!
//! UNREACHABLE IS DEAD. Only a device the engine trusts as online right now is
//! in the setup; one that stops being trusted has its retained setup erased
//! (an empty payload) on the next tick. A setup is a claim about NOW.
//!
//! ONLY ON CHANGE. `setup_publications` remembers what it last said, topic →
//! payload, exactly as `dante_flow_publications` does, so a 10 s tick that
//! changed nothing sends nothing.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use crate::state::DiscoveryState;

/// The `_engine` leaf the setups hang under.
pub const SETUP_LEAF: &str = "setup";

/// How often every live setup is re-sent whole, changed or not. The public
/// bridge (DATABUS.Broker.MQTT mosquitto_public_bridge.conf) strips retain, so a
/// page that opens on the public broker sees a device only when it is next
/// said; and SPOG treats a setup not refreshed for five of these as gone —
/// nothing unverified for five minutes is trusted.
pub const SETUP_RESEND_SECS: u64 = 60;

/// Records about THIS machine's own hardware — its NICs, Wi-Fi and Bluetooth
/// controller — are the bench's interfaces, not devices on it.
const LOCAL_HARDWARE: [&str; 4] = ["nic_interface", "wifi", "wifi_interface", "bluetooth"];
/// Records that only ever name a device the roster already holds.
const ENRICH_ONLY: [&str; 3] = ["ping", "nic", "dnssd"];
/// Records for things that share an address by nature — an NMOS node hosts many
/// Devices, so a record of one joins only by identity, never by address.
const MANY_PER_ADDRESS: [&str; 1] = ["nmos_device"];

/// `urn:x-nmos:format:audio` → `audio`; video and data likewise; mux and
/// anything unsaid are data.
fn nmos_kind(format: Option<&str>) -> &'static str {
    match format.and_then(|f| f.rsplit(':').next()) {
        Some("audio") => "audio",
        Some("video") => "video",
        _ => "data",
    }
}

/// Devices a media stream is cast to: one input each.
const MEDIA_SINKS: [&str; 4] = ["chromecast", "appletv", "airplay", "googlecast"];

/// A record's name as a person would say it, or None when it carries none.
/// Per protocol where the protocol says where the name lives; then a device
/// that says its own name first (`PS5-760 at 44.44.44.166`); then make and
/// model; then the id, when the id is a word rather than a serial.
fn record_name(proto: &str, device_id: &str, notes: &str, make: &str, model: &str) -> Option<String> {
    let make = match make.trim() { "-" => "", m => m };
    let model = model.split_whitespace().collect::<Vec<_>>().join(" ");
    let notes = notes.trim();
    let tail = device_id.strip_prefix(&format!("{proto}:")).unwrap_or(device_id).trim_end_matches(".local");
    let serialish = |s: &str| s.chars().filter(|c| c.is_ascii_hexdigit()).count() >= 12 && !s.contains(' ');
    let word = |s: &str| (!s.is_empty() && !serialish(s)).then(|| s.replace(['-', '_'], " "));
    let own = match proto {
        // A cast device's notes are the friendly name its owner gave it; an
        // NMOS Device's are its IS-04 label.
        "chromecast" | "googlecast" | "nmos_device" => (!notes.is_empty()).then(|| notes.to_string()),
        // Apple's id is the name it advertises (`Living-Room.local`).
        "appletv" | "airplay" => word(tail),
        // A MIDI model is `client:port <client>:<port>`; the port is the name.
        "midi" => model.split(':').nth(1).map(|p| match p.trim().rsplit_once(' ') {
            Some((name, n)) if n.chars().all(|c| c.is_ascii_digit()) => name.to_string(),
            _ => p.trim().to_string(),
        }),
        _ => None,
    };
    own.filter(|n| !n.is_empty())
        .or_else(|| notes.split_once(" at ").map(|(n, _)| n.trim()).filter(|n| !n.is_empty() && !n.contains(' ')).map(str::to_string))
        .or_else(|| {
            let mm = if make.is_empty() || model.to_lowercase().contains(&make.to_lowercase()) || make.len() > 12 {
                model.clone()
            } else {
                format!("{make} {model}")
            };
            (!mm.trim().is_empty()).then(|| mm.trim().to_string())
        })
        .or_else(|| word(tail))
}

fn lower(s: &str) -> String {
    s.trim().to_lowercase()
}

/// `aa:bb:…` lowercased, or None for an empty / all-zero MAC.
fn mac_of(raw: Option<&str>) -> Option<String> {
    let m = lower(raw?);
    let digits: String = m.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    (digits.len() == 12 && digits.chars().any(|c| c != '0')).then_some(m)
}

/// A host name without its `.local` / `_local`, lowercased — how SDP hosts and
/// roster names are compared.
fn host_stem(s: &str) -> String {
    let l = lower(s);
    l.trim_end_matches(".local").trim_end_matches("_local").to_string()
}

/// One device, being assembled.
#[derive(Default)]
struct Draft {
    id: String,
    name: String,
    make: String,
    model: String,
    serial: String,
    mac: Option<String>,
    address: String,
    wires: BTreeSet<String>,
    outputs: Vec<Value>,
    inputs: Vec<Value>,
    control: Option<String>,
    last_seen: u64,
    /// How sure the name is: 0 an address (or nothing), 1 ping/NIC/dnssd,
    /// 2 a roster hostname, 3 the device's own identity (Dante, a VISA *IDN?,
    /// a plugin's record). A name is only ever replaced by a surer one.
    name_rank: u8,
}

impl Draft {
    fn document(&self) -> Value {
        json!({
            "id": self.id,
            "key": apkaudio_contracts::topics::sanitize_segment(&self.id),
            "name": self.name,
            "make": self.make,
            "model": self.model,
            "serial": self.serial,
            "mac": self.mac,
            "address": self.address,
            "wires": self.wires,
            "online": true,
            "outputs": self.outputs,
            "inputs": self.inputs,
            "control": self.control,
            "last_seen": self.last_seen,
        })
    }
}

impl DiscoveryState {
    /// Every live device's setup, sorted by name. `GET /api/setup`.
    pub fn setup_json(&self, now: u64) -> Vec<Value> {
        let mut drafts: Vec<Draft> = Vec::new();

        // DANTE first: the controller's word is the richest — named channels
        // both ways, and the routing that feeds each rx channel.
        let ttl = self.dante_ttl();
        let routes = self.dante_routing_view();
        let mut dante_names: BTreeSet<String> = BTreeSet::new();
        let mut dante_macs: BTreeSet<String> = BTreeSet::new();
        for e in self.dante_devices.values() {
            let fresh = self.dante_freshness(e);
            if !(e.online && now.saturating_sub(fresh) <= ttl && self.trusted(fresh)) {
                continue;
            }
            let mac = mac_of(Some(&e.mac));
            let rate = e.sample_rate.map(|r| format!("{r} Hz"));
            let outputs = e
                .tx_channels
                .iter()
                .map(|c| {
                    json!({
                        "id": format!("dante:tx:{}", c.number),
                        "name": c.name,
                        "kind": "audio",
                        "wire": "dante",
                        "channel": c.number,
                        "format": rate,
                    })
                })
                .collect();
            let inputs = e
                .rx_channels
                .iter()
                .map(|c| {
                    let feed = routes
                        .iter()
                        .find(|r| r.rx_device == e.name && r.rx_channel == c.number && !r.tx_device.is_empty());
                    json!({
                        "id": format!("dante:rx:{}", c.number),
                        "name": c.name,
                        "kind": "audio",
                        "wire": "dante",
                        "channel": c.number,
                        "format": rate,
                        "from": feed.map(|r| json!({
                            "device": r.tx_device,
                            "channel": r.tx_channel_name,
                            "status": r.status,
                        })),
                    })
                })
                .collect();
            dante_names.insert(lower(&e.name));
            if let Some(m) = &mac {
                dante_macs.insert(m.clone());
            }
            drafts.push(Draft {
                id: mac.as_ref().map(|m| format!("mac:{m}")).unwrap_or_else(|| format!("dante:{}", e.name)),
                name: e.name.clone(),
                make: if e.manufacturer.is_empty() { e.vendor.clone() } else { e.manufacturer.clone() },
                model: e.model.clone(),
                serial: mac.clone().unwrap_or_default(),
                mac,
                address: self.dante_current_address(e, now).map(|(a, _)| a).unwrap_or_default(),
                wires: ["dante".to_string()].into_iter().collect(),
                outputs,
                inputs,
                control: Some(crate::bus_topics::protocol_path(
                    "dante",
                    &["Device", &apkaudio_contracts::topics::sanitize_segment(&e.name), "Control"],
                )),
                last_seen: fresh,
                name_rank: 3,
            });
        }

        // EVERY OTHER LIVE DEVICE off the roster, with what its services say
        // it carries. A roster entry that IS one of the Dante devices above is
        // that device, not a second one.
        for d in self.roster(now, self.presence_ttl()) {
            if !d.is_online {
                continue;
            }
            let mac = mac_of(d.mac.as_deref());
            if mac.as_ref().is_some_and(|m| dante_macs.contains(m)) || dante_names.contains(&lower(&d.name)) {
                continue;
            }
            let mut draft = Draft {
                name_rank: if d.identity.is_some() { 3 } else if d.name.parse::<std::net::IpAddr>().is_ok() { 0 } else { 2 },
                name: d.name.clone(),
                make: d.vendor.clone().unwrap_or_default(),
                mac: mac.clone(),
                address: d.address.clone(),
                last_seen: d.last_seen,
                ..Draft::default()
            };
            if let Some(ident) = &d.identity {
                draft.make = ident.make.clone();
                draft.model = ident.model.clone();
                draft.serial = ident.serial.clone();
            }
            draft.id = match (&mac, &d.identity) {
                (Some(m), _) => format!("mac:{m}"),
                (None, Some(ident)) => crate::reporter::presence_device_id(ident),
                _ => d.key.clone(),
            };
            if draft.serial.is_empty() {
                draft.serial = mac.clone().unwrap_or_default();
            }
            for s in d.services.iter().filter(|s| !s.stale) {
                let wire = lower(&s.wire);
                draft.wires.insert(wire.clone());
                match wire.as_str() {
                    "chromecast" | "cast" | "googlecast" | "airplay" | "appletv" => {
                        if !draft.inputs.iter().any(|i| i["wire"] == json!(wire)) {
                            let video = lower(&s.kind).contains("video") || lower(&d.name).contains("tv");
                            draft.inputs.push(json!({
                                "id": format!("{wire}:in"),
                                "name": if video { "Cast (video)" } else { "Cast (audio)" },
                                "kind": if video { "video" } else { "audio" },
                                "wire": wire,
                            }));
                        }
                    }
                    "visa" => {
                        if !draft.outputs.iter().any(|o| o["wire"] == json!("visa")) {
                            draft.outputs.push(json!({
                                "id": "visa:reading",
                                "name": "Reading",
                                "kind": "data",
                                "wire": "visa",
                                "resource": s.kind,
                            }));
                        }
                    }
                    _ => {}
                }
            }
            drafts.push(draft);
        }

        // EVERY REPORTED THING, aligned. Each plugin's `Discovery/<proto>/<id>`
        // record (state/wires/reported.rs) — cast speakers and groups, Apple TV,
        // printers, MIDI, SNMP, the trunk sites — joins the device it IS (same
        // MAC, same address, or the "reachable at <ip>" its notes give) and
        // names it, or becomes a device of its own. Alive by the lifecycle's one
        // judgement, never by this file's.
        self.merge_reported(&mut drafts, now);

        // STREAMS a host advertises (RAVENNA RTSP / SAP-SDP) are that host's
        // outputs. A host the roster does not know is still a device: it is on
        // the wire, saying so.
        for s in self.sdp_sessions_json(now) {
            if s["live"] != json!(true) {
                continue;
            }
            let host = s["host"].as_str().unwrap_or_default().to_string();
            let session = s["session"].as_str().unwrap_or_default().to_string();
            if host.is_empty() || session.is_empty() {
                continue;
            }
            let stem = host_stem(&host);
            let output = json!({
                "id": format!("stream:{}", apkaudio_contracts::topics::sanitize_segment(&session)),
                "name": session,
                "kind": "audio",
                "wire": "aes67",
                "format": s["format"],
                "address": s["destination"],
                "port": s["rtp_port"],
            });
            let owner = drafts.iter_mut().find(|d| {
                host_stem(&d.name) == stem || host_stem(&d.address) == stem
            });
            match owner {
                Some(d) => {
                    d.wires.insert("aes67".to_string());
                    if !d.outputs.iter().any(|o| o["id"] == output["id"]) {
                        d.outputs.push(output);
                    }
                }
                None => drafts.push(Draft {
                    id: format!("host:{stem}"),
                    name: host.clone(),
                    address: host.clone(),
                    wires: ["aes67".to_string()].into_iter().collect(),
                    outputs: vec![output],
                    last_seen: s["last_seen"].as_u64().unwrap_or(now),
                    name_rank: 1,
                    ..Draft::default()
                }),
            }
        }

        drafts.sort_by_key(|d| (lower(&d.name), d.id.clone()));
        let mut seen = BTreeSet::new();
        drafts
            .iter()
            .filter(|d| seen.insert(d.id.clone()))
            .map(Draft::document)
            .collect()
    }

    /// Every live setup, whole, when `SETUP_RESEND_SECS` have passed since the
    /// last resend — and nothing otherwise. Never an erase: those went out once,
    /// at the death, from `setup_publications`.
    pub fn setup_resend_due(&mut self, now: u64) -> Vec<(String, Vec<u8>)> {
        if now.saturating_sub(self.setup_resent_at) < SETUP_RESEND_SECS {
            return Vec::new();
        }
        self.setup_resent_at = now;
        self.setup_published.iter().map(|(t, p)| (t.clone(), p.clone().into_bytes())).collect()
    }

    fn merge_reported(&self, drafts: &mut Vec<Draft>, now: u64) {
        // Every NMOS sender, by id → (its Device's label, its own label), so a
        // receiver's subscription can say where it is fed from — as Dante's do.
        let mut nmos_senders: std::collections::HashMap<String, (String, String)> = Default::default();
        for t in self.reported.values() {
            let Some(rec) = &t.record else { continue };
            if let Some(n) = rec.extra.as_ref().and_then(|e| e.nmos.as_ref()) {
                let device = rec.notes.clone().unwrap_or_else(|| rec.device_id.to_string());
                for s in &n.senders {
                    nmos_senders.insert(s.id.clone(), (device.clone(), s.label.clone()));
                }
            }
        }
        for t in self.reported.values() {
            let Some(rec) = &t.record else { continue };
            let proto = lower(&t.protocol);
            if LOCAL_HARDWARE.contains(&proto.as_str()) || !self.reported_alive(t, now) {
                continue;
            }
            let notes = rec.notes.clone().unwrap_or_default();
            let reachable = notes.strip_prefix("reachable at ").map(|s| s.trim().to_string());
            let addrs: Vec<String> = [Some(rec.address.clone()), reachable].into_iter().flatten()
                .filter(|a| !a.is_empty()).map(|a| lower(&a)).collect();
            let serial = rec.serial.clone().unwrap_or_default();
            let mac = mac_of(Some(&serial));
            let name = record_name(&proto, rec.device_id.as_str(), &notes, &rec.make, &rec.model);
            let make = if rec.make.trim() == "-" { String::new() } else { rec.make.trim().to_string() };
            let by_address = !MANY_PER_ADDRESS.contains(&proto.as_str());
            let own_id = rec.device_id.to_string();
            let at = drafts.iter().position(|d| {
                d.id == own_id
                    || mac.is_some() && d.mac == mac
                    || by_address && addrs.iter().any(|a| lower(&d.address) == *a || host_stem(&d.name) == host_stem(a))
            });
            let d = match at {
                Some(i) => &mut drafts[i],
                // Ping, NIC neighbours and dnssd only ever name a device the
                // roster already has; on their own they are an address, not a box.
                None if ENRICH_ONLY.contains(&proto.as_str()) => continue,
                None => {
                    drafts.push(Draft {
                        id: mac.as_ref().map(|m| format!("mac:{m}")).unwrap_or_else(|| rec.device_id.to_string()),
                        address: addrs.first().cloned().unwrap_or_default(),
                        name: addrs.first().cloned().unwrap_or_default(),
                        last_seen: now,
                        ..Draft::default()
                    });
                    drafts.last_mut().expect("just pushed")
                }
            };
            // A name only ever gives way to a surer one (see Draft::name_rank):
            // the device's own record beats a roster hostname, which beats what
            // ping, a NIC neighbour or dnssd happened to say.
            let rank = if ENRICH_ONLY.contains(&proto.as_str()) { 1 } else { 3 };
            if let Some(n) = &name {
                if rank > d.name_rank {
                    d.name = n.clone();
                    d.name_rank = rank;
                }
            }
            if d.make.is_empty() { d.make = make.clone(); }
            if d.model.is_empty() { d.model = rec.model.split_whitespace().collect::<Vec<_>>().join(" "); }
            // The record's own serial is the one its panel carries (device.serial);
            // a MAC stays in `mac`, where it already is.
            if !serial.is_empty() && mac.is_none() { d.serial = serial.clone(); }
            d.wires.insert(proto.clone());
            // NMOS: the Device's senders are its outputs, its receivers its
            // inputs, each receiver saying which sender feeds it.
            if let Some(n) = rec.extra.as_ref().and_then(|e| e.nmos.as_ref()) {
                d.wires.insert("nmos".to_string());
                for s in &n.senders {
                    let id = format!("nmos:tx:{}", s.id);
                    if d.outputs.iter().any(|o| o["id"] == json!(id)) { continue; }
                    d.outputs.push(json!({
                        "id": id, "name": s.label, "kind": nmos_kind(s.format.as_deref()), "wire": "nmos",
                        "format": s.format, "transport": s.transport, "flow": s.flow_id,
                    }));
                }
                for r in &n.receivers {
                    let id = format!("nmos:rx:{}", r.id);
                    if d.inputs.iter().any(|i| i["id"] == json!(id)) { continue; }
                    let from = r.subscribed_sender.as_ref().map(|sid| match nmos_senders.get(sid) {
                        Some((device, label)) => json!({"device": device, "channel": label, "status": "subscribed"}),
                        None => json!({"device": "", "channel": sid, "status": "subscribed to a sender not in the registry"}),
                    });
                    d.inputs.push(json!({
                        "id": id, "name": r.label, "kind": nmos_kind(r.format.as_deref()), "wire": "nmos",
                        "format": r.format, "transport": r.transport, "from": from,
                    }));
                }
            }
            if MEDIA_SINKS.contains(&proto.as_str()) && !d.inputs.iter().any(|i| i["wire"] == json!(proto)) {
                let video = lower(&rec.device_class).contains("tv") || lower(&rec.model).contains("tv")
                    || lower(&rec.device_class).contains("video") || lower(&rec.device_class).contains("media player");
                d.inputs.push(json!({
                    "id": format!("{proto}:in"),
                    "name": if video { "Cast (video)" } else { "Cast (audio)" },
                    "kind": if video { "video" } else { "audio" },
                    "wire": proto,
                }));
            }
        }
    }

    /// The setup topics to (re)publish since the last call: changed ones with
    /// their document, vanished ones with an empty payload (the erase).
    pub fn setup_publications(&mut self, now: u64) -> Vec<(String, Vec<u8>)> {
        let mut want: BTreeMap<String, String> = BTreeMap::new();
        for doc in self.setup_json(now) {
            let key = doc["key"].as_str().unwrap_or_default().to_string();
            let Ok(topic) = apkaudio_contracts::topics::discovery_engine(SETUP_LEAF, &[key.as_str()]) else {
                continue;
            };
            // `last_seen` ticks every sweep; it is not a change in the setup.
            let mut stable = doc.clone();
            stable["last_seen"] = Value::Null;
            want.insert(topic, stable.to_string());
        }
        let mut out = Vec::new();
        for topic in self.setup_published.keys() {
            if !want.contains_key(topic) {
                out.push((topic.clone(), Vec::new()));
            }
        }
        for (topic, payload) in &want {
            if self.setup_published.get(topic) != Some(payload) {
                out.push((topic.clone(), payload.clone().into_bytes()));
            }
        }
        self.setup_published = want;
        out
    }
}

#[cfg(test)]
mod tests {
    use crate::mdns::MdnsDiscovered;
    use crate::state::now_secs;
    use crate::state::test_support::*;

    /// A Dante box is one device with its channels both ways — the roster row
    /// mDNS made for the same box folds into it rather than becoming a second.
    #[test]
    fn a_dante_box_is_one_device_with_its_inputs_and_outputs() {
        let mut st = test_state(120);
        st.record_mdns(&MdnsDiscovered {
            service_type: "_netaudio-arc._sub._audinate._udp".to_string(),
            plugin_token: "dante".to_string(),
            device_name: "dante:192.168.1.40".to_string(),
            source_ip: "192.168.1.40".to_string(),
        });
        st.record_dante(snapshot(true, false));

        let setup = st.setup_json(now_secs());
        assert_eq!(setup.len(), 1, "one box, one setup: {setup:#?}");
        let d = &setup[0];
        assert_eq!(d["id"], "mac:00:1d:c1:12:34:56", "identity is the MAC, never the IP");
        assert_eq!(d["key"], "mac_00_1d_c1_12_34_56");
        assert_eq!(d["name"], "Stagebox");
        let outs: Vec<&str> = d["outputs"].as_array().unwrap().iter().map(|o| o["name"].as_str().unwrap()).collect();
        assert_eq!(outs, ["Mic 1", "Mic 2"]);
        let ins = d["inputs"].as_array().unwrap();
        assert_eq!(ins.len(), 2);
        let out_l = ins.iter().find(|i| i["name"] == "Out L").unwrap();
        assert_eq!(out_l["from"]["device"], "Desk");
        assert_eq!(out_l["from"]["channel"], "Main L");
        assert_eq!(d["control"], "APK.audio/System/Protocols/dante/Device/Stagebox/Control");
    }

    /// Published only on change, and a device that dies is erased once.
    #[test]
    fn setups_go_out_on_change_and_a_dead_device_is_erased() {
        let mut st = test_state(120);
        st.record_dante(snapshot(true, false));
        let first = st.setup_publications(now_secs());
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].0, "APK.audio/Discovery/_engine/setup/mac_00_1d_c1_12_34_56");
        assert!(!first[0].1.is_empty());

        assert!(st.setup_publications(now_secs()).is_empty(), "nothing changed, nothing sent");

        st.record_dante(snapshot(false, false));
        let gone = st.setup_publications(now_secs());
        assert_eq!(gone, vec![(first[0].0.clone(), Vec::new())], "unreachable is dead: erased");
        assert!(st.setup_publications(now_secs()).is_empty(), "erased exactly once");
    }

    /// Every live setup is re-sent whole once a minute — the public lane keeps
    /// no retained copy — and never an erase.
    #[test]
    fn live_setups_are_resent_whole_once_a_minute() {
        let mut st = test_state(120);
        st.record_dante(snapshot(true, false));
        let now = now_secs();
        st.setup_publications(now);
        assert_eq!(st.setup_resend_due(now).len(), 1, "the first tick resends");
        assert!(st.setup_resend_due(now + 30).is_empty(), "not again inside the minute");
        let again = st.setup_resend_due(now + super::SETUP_RESEND_SECS);
        assert_eq!(again.len(), 1);
        assert!(!again[0].1.is_empty(), "a resend is never an erase");
    }

    fn rec(proto: &str, id: &str, addr: &str, make: &str, model: &str, notes: &str, serial: &str) -> serde_json::Value {
        let mut r = crate::state::wires::reported::test_feed::record(proto, id, addr, model, serde_json::Value::Null);
        r["make"] = serde_json::json!(make);
        r["notes"] = serde_json::json!(notes);
        r["deviceClass"] = serde_json::json!("Speaker Group");
        if !serial.is_empty() { r["serial"] = serde_json::json!(serial); }
        r.as_object_mut().unwrap().remove("extra");
        r
    }

    /// A reported cast group nobody else knows is a device of its own, named
    /// by its notes, keyed by its own serial (the one its panel carries), with
    /// a cast input.
    #[test]
    fn a_reported_cast_group_is_its_own_device_with_a_cast_input() {
        let mut st = test_state(120);
        let id = "chromecast:9ea09f3e-b810-4113-87ad-c9c7d3764d3a";
        crate::state::wires::reported::test_feed::say_now(&mut st, "chromecast",
            &rec("chromecast", id, "44.44.44.165", "Google", "Google Cast Group", "Basement TV And Tannoys", "9ea09f3e-b810-4113-87ad-c9c7d3764d3a"));
        let setup = st.setup_json(now_secs());
        let d = setup.iter().find(|d| d["id"] == id).expect("the cast group is in the setup");
        assert_eq!(d["name"], "Basement TV And Tannoys");
        assert_eq!(d["serial"], "9ea09f3e-b810-4113-87ad-c9c7d3764d3a");
        assert_eq!(d["inputs"][0]["wire"], "chromecast");
    }

    /// A reported printer at an address the roster only knew by IP joins that
    /// row and NAMES it — one box, one setup, aligned.
    #[test]
    fn a_reported_printer_names_the_roster_row_at_its_address() {
        let mut st = test_state(120);
        st.record_mdns(&MdnsDiscovered {
            service_type: "_ipp._tcp".to_string(),
            plugin_token: "printer".to_string(),
            device_name: "printer:44.44.44.169".to_string(),
            source_ip: "44.44.44.169".to_string(),
        });
        let before = st.setup_json(now_secs()).len();
        crate::state::wires::reported::test_feed::say_now(&mut st, "printer",
            &rec("printer", "printer:e3248000-80ce-11db-8000-44fa66e42fbf", "44.44.44.169", "Brother", "HL-L2405W", "Brother HL-L2405W", "e3248000-80ce-11db-8000-44fa66e42fbf"));
        let setup = st.setup_json(now_secs());
        assert_eq!(setup.len(), before, "the record joined the row; it did not add a second box: {setup:#?}");
        let d = setup.iter().find(|d| d["address"] == "44.44.44.169").unwrap();
        assert_eq!(d["name"], "Brother HL-L2405W");
        assert_eq!(d["model"], "HL-L2405W");
        assert!(d["wires"].as_array().unwrap().iter().any(|w| w == "printer"));
    }

    /// Withdrawn is gone: a record its agent cleared leaves the setup.
    #[test]
    fn a_withdrawn_record_leaves_the_setup() {
        let mut st = test_state(120);
        let id = "chromecast:9ea09f3e-b810-4113-87ad-c9c7d3764d3a";
        crate::state::wires::reported::test_feed::say_now(&mut st, "chromecast",
            &rec("chromecast", id, "44.44.44.165", "Google", "Google Cast Group", "Basement", "9ea09f3e"));
        assert!(st.setup_json(now_secs()).iter().any(|d| d["id"] == id));
        crate::state::wires::reported::test_feed::withdraw(&mut st, "chromecast", id);
        assert!(!st.setup_json(now_secs()).iter().any(|d| d["id"] == id));
    }

    /// NMOS Devices on one node stay separate devices; senders are outputs,
    /// receivers inputs, and a receiver says which sender (on which device)
    /// feeds it.
    #[test]
    fn nmos_devices_bring_their_senders_and_receivers() {
        use crate::state::wires::reported::test_feed::{record, say_now};
        let mut st = test_state(120);
        let mut a = record("nmos_device", "nmos_device:d1", "NMOS-Dev", "generic", serde_json::json!({"nmos": {
            "nodeId": "n1",
            "senders": [{"id": "s1", "label": "Mic 1", "format": "urn:x-nmos:format:audio"},
                        {"id": "s2", "label": "Camera", "format": "urn:x-nmos:format:video"}],
            "receivers": []}}));
        a["notes"] = serde_json::json!("Stage Left");
        let mut b = record("nmos_device", "nmos_device:d2", "NMOS-Dev", "generic", serde_json::json!({"nmos": {
            "senders": [],
            "receivers": [{"id": "r1", "label": "Monitor", "format": "urn:x-nmos:format:audio", "subscribedSender": "s1"}]}}));
        b["notes"] = serde_json::json!("Front of House");
        say_now(&mut st, "nmos-control", &a);
        say_now(&mut st, "nmos-control", &b);

        let setup = st.setup_json(now_secs());
        let left = setup.iter().find(|d| d["name"] == "Stage Left").expect("Stage Left is a device");
        let foh = setup.iter().find(|d| d["name"] == "Front of House").expect("one node, two devices — not merged by address");
        let kinds: Vec<&str> = left["outputs"].as_array().unwrap().iter().map(|o| o["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["audio", "video"]);
        assert_eq!(foh["inputs"][0]["name"], "Monitor");
        assert_eq!(foh["inputs"][0]["from"]["device"], "Stage Left");
        assert_eq!(foh["inputs"][0]["from"]["channel"], "Mic 1");
        assert!(foh["wires"].as_array().unwrap().iter().any(|w| w == "nmos"));
    }

    /// The names the bench's own records carry (measured 2026-10-31) — not the
    /// sentences in their notes.
    #[test]
    fn records_are_named_as_a_person_would_say_them() {
        use super::record_name as n;
        assert_eq!(n("snmp", "snmp:00:14:d1:1e:a0:5f", "answers SNMP at 44.44.44.161", "", "TEG-240WS                                3.02.03").as_deref(), Some("TEG-240WS 3.02.03"));
        assert_eq!(n("playstation", "playstation:b4:1f:4d:47:7c:99", "PS5-760 at 44.44.44.166, on", "Sony Interactive Entertainment Inc.", "PlayStation 5").as_deref(), Some("PS5-760"));
        assert_eq!(n("midi", "midi:Midi-Through:Midi-Through-Port-0-14:0", "MIDI input and output port", "-", "Midi Through:Midi Through Port-0 14:0").as_deref(), Some("Midi Through Port-0"));
        assert_eq!(n("appletv", "appletv:Living-Room.local", "reachable at 44.44.44.152", "Apple", "Apple TV HD (4th gen)").as_deref(), Some("Living Room"));
        assert_eq!(n("chromecast", "chromecast:9ea09f3e-b810-4113-87ad-c9c7d3764d3a", "Basement TV And Tannoys", "Google", "Google Cast Group").as_deref(), Some("Basement TV And Tannoys"));
        assert_eq!(n("printer", "printer:e3248000-80ce-11db-8000-44fa66e42fbf", "Brother HL-L2405W", "Brother", "HL-L2405W").as_deref(), Some("Brother HL-L2405W"));
        assert_eq!(n("nic", "nic:b4-1f-4d-47-7c-99", "on enp12s0", "", "").as_deref(), None, "a NIC neighbour's notes are not a name");
    }

    /// An instrument is a device with a reading, named by its contract id.
    #[test]
    fn an_instrument_offers_its_reading() {
        let mut st = test_state(120);
        st.record_device(gpib_instrument("a", "34401A", "TCPIP0::44.44.44.222::gpib7,4::INSTR"));
        let setup = st.setup_json(now_secs());
        let dmm = setup.iter().find(|d| d["model"] == "34401A").expect("the DMM is in the setup");
        assert_eq!(dmm["outputs"][0]["wire"], "visa");
        assert!(dmm["inputs"].as_array().unwrap().is_empty());
    }
}
