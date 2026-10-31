// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Capture points, DISCOVERED FROM THE BUS — no list of devices, no rule per
//! protocol, nothing hand-built.
//!
//! Owns: the copy of every plugin's device tree the engine holds, and the one
//! derivation that turns a topic tree into devices and points.
//! Must not: name a protocol, a vendor or a device type. Whatever a plugin
//! publishes under `APK.audio/System/Protocols/{protocol}/Device/…` is the
//! inventory, and it appears, changes and goes as its topics do. The capture
//! points used to be 28 JSON files written by a 1,400-line builder of rules;
//! the builder was deleted and the files froze for 23 days.
//!
//! THE SHAPE IS THE TYPE:
//!   · A NODE is a topic path below `Device/`. Its FIELDS are its leaf
//!     children (`…/Basement_speaker/model = "Google Nest Mini"`), plus the
//!     keys of a JSON-object payload published AT the node itself
//!     (`visa/Device/DMM/34401A/Dev0 = {"model": …}`).
//!   · A DEVICE is the shallowest node on a branch that has fields.
//!   · The segments above it that carry no fields are its TYPE
//!     (`chromecast/Device/Speaker_Group/…` → type `Speaker_Group`).
//!   · Its POINTS are the nodes below it that have fields (MIDI ports, stream
//!     leaves, a VISA `Write`/`Read` pair), and the members of any array or
//!     object-of-objects inside a JSON document (Dante channels, SAP
//!     sessions). A device with none is one point: itself.
//!   · SIDE is read from the words on the path: `in`/`rx`/`input`/`read`
//!     → input, `out`/`tx`/`output`/`write` → output.
//!
//! LIVENESS is what the bus says, in this order: a presence document at the
//! device's `presence_topic` (lastOnline vs lastOffline), a `last_online` of
//! `-1` (the contracts' "announcing now"), a `status` field, an address that
//! answered Plugin-PING, and finally how recently anything under the device
//! was said LIVE (not replayed from the retained store).

use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::bus_topics::{DISCOVERY as PRESENCE, PROTOCOLS};

/// Every device tree and every presence document — roots from the contract
/// (`crate::bus_topics`).
pub static SUBSCRIPTIONS: std::sync::LazyLock<[&'static str; 2]> = std::sync::LazyLock::new(|| {
    [
        crate::bus_topics::leak(format!("{}+/Device/#", *crate::bus_topics::PROTOCOLS)),
        crate::bus_topics::leak(format!("{}+/+", *crate::bus_topics::DISCOVERY)),
    ]
});
/// A branch the bus has not restated LIVE for this long is stale.
pub const STALE_SECS: u64 = 600;
/// Keep the copy bounded: a runaway publisher must not eat the engine.
pub const MAX_TOPICS: usize = 60_000;

/// One topic as the engine last heard it.
#[derive(Debug, Clone)]
pub struct Leaf {
    pub value: String,
    pub last_seen: u64,
    /// Last heard as a live publish (not a retained replay), when.
    pub last_live: Option<u64>,
}

/// `true` for a topic this module keeps.
pub fn wants(topic: &str) -> bool {
    topic.strip_prefix(PROTOCOLS.as_str()).is_some_and(|r| r.contains("/Device/"))
        || topic.strip_prefix(PRESENCE.as_str()).is_some_and(|r| r.matches('/').count() == 1 && !r.starts_with('_'))
}

/// Fold one message into the copy. An empty payload retracts the topic.
pub fn record(tree: &mut BTreeMap<String, Leaf>, topic: &str, payload: &[u8], retained: bool, now: u64) {
    if payload.is_empty() {
        tree.remove(topic);
        return;
    }
    if tree.len() >= MAX_TOPICS && !tree.contains_key(topic) {
        return;
    }
    let value = String::from_utf8_lossy(payload).into_owned();
    let e = tree.entry(topic.to_string()).or_insert(Leaf { value: String::new(), last_seen: now, last_live: None });
    e.value = value;
    e.last_seen = now;
    if !retained {
        e.last_live = Some(now);
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Point {
    /// The topic the point lives at — its identity.
    pub id: String,
    pub protocol: String,
    /// The fieldless segments above the device, joined (`Speaker_Group`).
    pub r#type: String,
    pub device: String,
    pub device_id: String,
    /// What the point is called, relative to its device (`Input/Dev0`,
    /// `tx_channels/3`, or the device itself).
    pub point: String,
    /// `input` | `output` | `` — from the words on the path.
    pub side: String,
    pub address: Option<String>,
    pub status: String,
    /// Why `status` says what it says.
    pub verdict: String,
    pub last_seen: u64,
    pub last_live: Option<u64>,
    /// Every scalar field the point carries, as the bus said it.
    pub fields: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Device {
    pub id: String,
    pub protocol: String,
    pub r#type: String,
    pub name: String,
    pub address: Option<String>,
    pub status: String,
    pub verdict: String,
    pub points: usize,
    pub last_seen: u64,
    pub last_live: Option<u64>,
    pub fields: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Category {
    /// `protocol` or `protocol/type`.
    pub key: String,
    pub protocol: String,
    pub r#type: String,
    pub devices: usize,
    pub points: usize,
    pub online: usize,
    /// Every field name its points carry — the page's columns.
    pub fields: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct View {
    pub categories: Vec<Category>,
    pub devices: Vec<Device>,
    pub points: Vec<Point>,
    pub topics: usize,
}

#[derive(Default)]
struct Node {
    fields: BTreeMap<String, Value>,
    last_seen: u64,
    last_live: Option<u64>,
}

fn scalar(raw: &str) -> Value {
    let t = raw.trim();
    match serde_json::from_str::<Value>(t) {
        Ok(v @ (Value::Number(_) | Value::Bool(_) | Value::Null)) => v,
        Ok(Value::String(s)) => Value::String(s),
        _ => Value::String(t.to_string()),
    }
}

/// `input` / `output` / `` from path words — whole words, case-blind.
pub fn side_of(path: &str) -> &'static str {
    let words: Vec<String> = path
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_ascii_lowercase())
        .collect();
    let has = |set: &[&str]| words.iter().any(|w| set.iter().any(|s| w == s || w.starts_with(&format!("{s}_"))));
    let input = has(&["in", "input", "inputs", "rx", "read", "receive", "receiver", "recvonly", "sink"]);
    let output = has(&["out", "output", "outputs", "tx", "write", "transmit", "transmitter", "sendonly", "source"]);
    match (input, output) {
        (true, false) => "input",
        (false, true) => "output",
        _ => "",
    }
}

/// The first field that reads as a name, else the last path segment.
fn name_of(fields: &BTreeMap<String, Value>, fallback: &str) -> String {
    for (k, v) in fields {
        let k = k.to_ascii_lowercase();
        if (k == "name" || k.ends_with("_name") || k == "friendly_name") && v.as_str().is_some_and(|s| !s.trim().is_empty()) {
            return v.as_str().unwrap().trim().to_string();
        }
    }
    for key in ["model", "hostname", "stream", "session"] {
        if let Some(s) = fields.get(key).and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
            return s.trim().to_string();
        }
    }
    fallback.replace('_', " ")
}

/// The first usable IPv4 address in a piece of text.
fn ip_in(text: &str) -> Option<String> {
    text.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .filter_map(|t| t.parse::<std::net::Ipv4Addr>().ok())
        .find(|ip| !ip.is_unspecified() && !ip.is_loopback() && !ip.is_multicast())
        .map(|ip| ip.to_string())
}

/// Any IPv4 address in any field (addresses, ip, host, resource, origin…).
fn address_of(fields: &BTreeMap<String, Value>) -> Option<String> {
    let mut texts: Vec<String> = Vec::new();
    for v in fields.values() {
        match v {
            Value::String(s) => texts.push(s.clone()),
            Value::Array(a) => texts.extend(a.iter().filter_map(|x| x.as_str().map(str::to_string))),
            _ => {}
        }
    }
    texts.iter().find_map(|t| ip_in(t))
}

/// Liveness from what the bus says. See the module header for the order.
fn liveness(
    fields: &BTreeMap<String, Value>,
    presence: &HashMap<String, Value>,
    pinged: &dyn Fn(&str) -> Option<bool>,
    address: Option<&str>,
    last_live: Option<u64>,
    now: u64,
) -> (String, String) {
    if let Some(doc) = fields.get("presence_topic").and_then(|v| v.as_str()).and_then(|t| presence.get(t)) {
        let on = doc.get("lastOnline").and_then(|v| v.as_str()).unwrap_or("");
        let off = doc.get("lastOffline").and_then(|v| v.as_str()).unwrap_or("");
        if !on.is_empty() && (off.is_empty() || on > off) {
            return ("online".into(), "presence says online".into());
        }
        if !off.is_empty() {
            return ("offline".into(), format!("presence says offline since {off}"));
        }
    }
    let text = |k: &str| fields.get(k).map(|v| match v { Value::String(s) => s.clone(), other => other.to_string() });
    if text("last_online").as_deref() == Some("-1") {
        return ("online".into(), "announcing now (last_online -1)".into());
    }
    if let Some(s) = text("status").map(|s| s.to_ascii_lowercase()) {
        if matches!(s.as_str(), "online" | "identified" | "connected" | "up" | "live" | "active" | "listening") {
            return ("online".into(), format!("status {s}"));
        }
        if matches!(s.as_str(), "offline" | "down" | "gone" | "lost" | "dead" | "unavailable") {
            return ("offline".into(), format!("status {s}"));
        }
    }
    if let Some(ip) = address {
        match pinged(ip) {
            Some(true) => return ("online".into(), format!("{ip} answers Plugin-PING")),
            Some(false) => return ("offline".into(), format!("{ip} stopped answering Plugin-PING")),
            None => {}
        }
    }
    match last_live {
        Some(t) if now.saturating_sub(t) <= STALE_SECS => ("online".into(), "said live on the bus".into()),
        Some(_) => ("stale".into(), "not restated live in 10 min".into()),
        None => ("unknown".into(), "retained only — nothing said live since the engine started".into()),
    }
}

/// Turn the copy into devices and points. `pinged(ip)` is Plugin-PING's
/// word: `Some(alive)` for an address it has, `None` for one it has not.
pub fn derive(tree: &BTreeMap<String, Leaf>, now: u64, pinged: &dyn Fn(&str) -> Option<bool>) -> View {
    // Presence documents, by topic.
    let presence: HashMap<String, Value> = tree
        .iter()
        .filter(|(t, _)| t.starts_with(PRESENCE.as_str()))
        .filter_map(|(t, l)| serde_json::from_str::<Value>(&l.value).ok().filter(Value::is_object).map(|v| (t.clone(), v)))
        .collect();

    // protocol → node path (below Device/) → node.
    let mut protos: BTreeMap<String, BTreeMap<String, Node>> = BTreeMap::new();
    let mut docs: Vec<(String, String, String, Value)> = Vec::new(); // (protocol, node path, key, doc)
    for (topic, leaf) in tree.range(PROTOCOLS.to_string()..) {
        let Some(rest) = topic.strip_prefix(PROTOCOLS.as_str()) else { break };
        let Some((protocol, below)) = rest.split_once("/Device/") else { continue };
        if protocol.contains('/') || below.is_empty() {
            continue;
        }
        let nodes = protos.entry(protocol.to_string()).or_default();
        let parsed = serde_json::from_str::<Value>(leaf.value.trim()).ok();
        let touch = |n: &mut Node| {
            n.last_seen = n.last_seen.max(leaf.last_seen);
            n.last_live = match (n.last_live, leaf.last_live) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
        };
        if let Some(Value::Object(obj)) = &parsed {
            // A document AT this node: its scalar keys are the node's fields;
            // its collections become points below it.
            let n = nodes.entry(below.to_string()).or_default();
            touch(n);
            for (k, v) in obj {
                match v {
                    Value::Array(a) if a.iter().any(Value::is_object) => {
                        docs.push((protocol.to_string(), below.to_string(), k.clone(), v.clone()))
                    }
                    Value::Object(o) if o.values().any(Value::is_object) => {
                        docs.push((protocol.to_string(), below.to_string(), k.clone(), v.clone()))
                    }
                    Value::Object(_) => {}
                    other => {
                        n.fields.insert(k.clone(), other.clone());
                    }
                }
            }
            continue;
        }
        let (parent, key) = below.rsplit_once('/').unwrap_or(("", below));
        if parent.is_empty() {
            // A value directly under Device/ with no node of its own — a
            // single-leaf device.
            let n = nodes.entry(below.to_string()).or_default();
            touch(n);
            n.fields.insert("value".into(), scalar(&leaf.value));
            continue;
        }
        let n = nodes.entry(parent.to_string()).or_default();
        touch(n);
        n.fields.insert(key.to_string(), scalar(&leaf.value));
    }

    let mut devices: Vec<Device> = Vec::new();
    let mut points: Vec<Point> = Vec::new();
    for (protocol, nodes) in &protos {
        let with_fields: BTreeSet<&String> = nodes.iter().filter(|(_, n)| !n.fields.is_empty()).map(|(p, _)| p).collect();
        // A device: has fields, and no ancestor has fields.
        let is_ancestor_with_fields = |path: &str| {
            let mut p = path;
            while let Some((up, _)) = p.rsplit_once('/') {
                if with_fields.contains(&up.to_string()) {
                    return true;
                }
                p = up;
            }
            false
        };
        for path in with_fields.iter().filter(|p| !is_ancestor_with_fields(p)) {
            let node = &nodes[*path];
            let (ty, leaf_seg) = path.rsplit_once('/').unwrap_or(("", path));
            let dev_topic = format!("{}{protocol}/Device/{path}", *PROTOCOLS);
            let name = name_of(&node.fields, leaf_seg);
            // A plugin that files a device under its address (SAP) says it
            // in the path, not in a field.
            let address = address_of(&node.fields).or_else(|| ip_in(&path.replace('_', ".")));
            let mut dev_last_seen = node.last_seen;
            let mut dev_last_live = node.last_live;

            // Points: descendant nodes with fields, then document collections.
            let prefix = format!("{path}/");
            let mut own: Vec<Point> = Vec::new();
            for (sub, n) in nodes.range(prefix.clone()..).take_while(|(p, _)| p.starts_with(&prefix)) {
                if n.fields.is_empty() {
                    continue;
                }
                let rel = &sub[prefix.len()..];
                dev_last_seen = dev_last_seen.max(n.last_seen);
                dev_last_live = dev_last_live.max(n.last_live);
                let addr = address_of(&n.fields).or_else(|| address.clone());
                let mut merged = node.fields.clone();
                merged.extend(n.fields.clone());
                let (status, verdict) = liveness(&merged, &presence, pinged, addr.as_deref(), n.last_live.or(node.last_live), now);
                own.push(Point {
                    id: format!("{}{protocol}/Device/{sub}", *PROTOCOLS),
                    protocol: protocol.clone(),
                    r#type: ty.to_string(),
                    device: name.clone(),
                    device_id: dev_topic.clone(),
                    point: match name_of(&n.fields, "") {
                        l if l.is_empty() || l == rel => rel.to_string(),
                        l => format!("{rel} · {l}"),
                    },
                    side: match side_of(rel) { "" => side_of(sub), s => s }.to_string(),
                    address: addr,
                    status,
                    verdict,
                    last_seen: n.last_seen,
                    last_live: n.last_live,
                    fields: n.fields.clone(),
                });
            }
            for (proto, at, key, doc) in docs.iter().filter(|(p, at, _, _)| p == protocol && (at == *path || at.starts_with(&prefix))) {
                let members: Vec<(String, Value)> = match doc {
                    Value::Array(a) => a.iter().enumerate().filter(|(_, v)| v.is_object()).map(|(i, v)| (i.to_string(), v.clone())).collect(),
                    Value::Object(o) => o.iter().filter(|(_, v)| v.is_object()).map(|(k, v)| (k.clone(), v.clone())).collect(),
                    _ => Vec::new(),
                };
                for (idx, m) in members {
                    let mut fields: BTreeMap<String, Value> = BTreeMap::new();
                    if let Value::Object(o) = &m {
                        for (k, v) in o {
                            if !v.is_object() && !v.is_array() {
                                fields.insert(k.clone(), v.clone());
                            }
                        }
                    }
                    let rel = format!("{}{}/{}", if at == *path { String::new() } else { format!("{}/", &at[prefix.len()..]) }, key, idx);
                    let label = name_of(&fields, &idx);
                    let addr = address_of(&fields).or_else(|| address.clone());
                    let mut merged = node.fields.clone();
                    merged.extend(fields.clone());
                    let (status, verdict) = liveness(&merged, &presence, pinged, addr.as_deref(), node.last_live, now);
                    own.push(Point {
                        id: format!("{}{proto}/Device/{at}#{key}/{idx}", *PROTOCOLS),
                        protocol: protocol.clone(),
                        r#type: ty.to_string(),
                        device: name.clone(),
                        device_id: dev_topic.clone(),
                        point: format!("{key} · {label}"),
                        side: match side_of(&format!("{rel} {label}")) { "" => side_of(path), s => s }.to_string(),
                        address: addr,
                        status,
                        verdict,
                        last_seen: node.last_seen,
                        last_live: node.last_live,
                        fields,
                    });
                }
            }
            let (status, verdict) = liveness(&node.fields, &presence, pinged, address.as_deref(), dev_last_live, now);
            if own.is_empty() {
                own.push(Point {
                    id: dev_topic.clone(),
                    protocol: protocol.clone(),
                    r#type: ty.to_string(),
                    device: name.clone(),
                    device_id: dev_topic.clone(),
                    point: name.clone(),
                    // The device IS the point: its side is its path's.
                    side: side_of(path).to_string(),
                    address: address.clone(),
                    status: status.clone(),
                    verdict: verdict.clone(),
                    last_seen: dev_last_seen,
                    last_live: dev_last_live,
                    fields: node.fields.clone(),
                });
            }
            devices.push(Device {
                id: dev_topic,
                protocol: protocol.clone(),
                r#type: ty.to_string(),
                name,
                address,
                status,
                verdict,
                points: own.len(),
                last_seen: dev_last_seen,
                last_live: dev_last_live,
                fields: node.fields.clone(),
            });
            points.extend(own);
        }
    }

    // Categories: whatever protocol/type pairs the bus produced.
    let mut cats: BTreeMap<String, Category> = BTreeMap::new();
    let mut cat_fields: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for d in &devices {
        let key = if d.r#type.is_empty() { d.protocol.clone() } else { format!("{}/{}", d.protocol, d.r#type) };
        let c = cats.entry(key.clone()).or_insert_with(|| Category {
            key: key.clone(),
            protocol: d.protocol.clone(),
            r#type: d.r#type.clone(),
            devices: 0,
            points: 0,
            online: 0,
            fields: Vec::new(),
        });
        c.devices += 1;
    }
    for p in &points {
        let key = if p.r#type.is_empty() { p.protocol.clone() } else { format!("{}/{}", p.protocol, p.r#type) };
        if let Some(c) = cats.get_mut(&key) {
            c.points += 1;
            if p.status == "online" {
                c.online += 1;
            }
        }
        cat_fields.entry(key).or_default().extend(p.fields.keys().cloned());
    }
    for (k, c) in cats.iter_mut() {
        c.fields = cat_fields.remove(k).map(|s| s.into_iter().collect()).unwrap_or_default();
    }

    View { categories: cats.into_values().collect(), devices, points, topics: tree.len() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(entries: &[(&str, &str)]) -> BTreeMap<String, Leaf> {
        let mut t = BTreeMap::new();
        for (topic, v) in entries {
            record(&mut t, topic, v.as_bytes(), false, 1000);
        }
        t
    }
    const P: &str = "APK.audio/System/Protocols/";

    #[test]
    fn a_leaf_device_under_a_type_grouping_is_one_device_one_point() {
        let t = tree(&[
            (&format!("{P}chromecast/Device/Speaker/Garage_speaker/friendly_name"), "Garage speaker"),
            (&format!("{P}chromecast/Device/Speaker/Garage_speaker/addresses"), "[\"44.44.44.172\"]"),
            (&format!("{P}chromecast/Device/Speaker/Garage_speaker/last_online"), "-1"),
        ]);
        let v = derive(&t, 1000, &|_| None);
        assert_eq!(v.devices.len(), 1);
        let d = &v.devices[0];
        assert_eq!((d.protocol.as_str(), d.r#type.as_str(), d.name.as_str()), ("chromecast", "Speaker", "Garage speaker"));
        assert_eq!(d.address.as_deref(), Some("44.44.44.172"));
        assert_eq!(d.status, "online");
        assert_eq!(v.points.len(), 1);
        assert_eq!(v.categories[0].key, "chromecast/Speaker");
    }

    #[test]
    fn sub_nodes_are_points_and_their_side_comes_from_the_path() {
        let t = tree(&[
            (&format!("{P}ravenna/Device/WBS_local/presence_topic"), "APK.audio/Discovery/ravenna/x"),
            (&format!("{P}ravenna/Device/WBS_local/STREAM-1/destination"), "239.1.44.176"),
            (&format!("{P}ravenna/Device/WBS_local/STREAM-1/direction"), "recvonly"),
            (&format!("{P}midi/Device/Input/Dev0/name"), "Arturia MicroLab"),
            ("APK.audio/Discovery/ravenna/x", r#"{"lastOnline":"2026-09-26T04:22:59Z","lastOffline":null}"#),
        ]);
        let v = derive(&t, 1000, &|_| None);
        let rav: Vec<_> = v.points.iter().filter(|p| p.protocol == "ravenna").collect();
        assert_eq!(rav.len(), 1);
        assert_eq!(rav[0].status, "online");
        assert_eq!(rav[0].verdict, "presence says online");
        let midi = v.points.iter().find(|p| p.protocol == "midi").unwrap();
        assert_eq!((midi.r#type.as_str(), midi.side.as_str()), ("Input", "input"));
    }

    #[test]
    fn a_json_document_is_fields_and_its_collections_are_points() {
        let doc = r#"{"model":"34401A","resource":"TCPIP::44.44.44.222::INSTR","status":"identified",
                      "channels":[{"name":"IN","direction":"input"},{"name":"OUT"}]}"#;
        let t = tree(&[(&format!("{P}visa/Device/DMM/34401A/Dev0"), doc), (&format!("{P}visa/Device/DMM/34401A/Dev0/Write"), "x")]);
        let v = derive(&t, 1000, &|_| None);
        assert_eq!(v.devices.len(), 1);
        assert_eq!(v.devices[0].r#type, "DMM/34401A");
        assert_eq!(v.devices[0].address.as_deref(), Some("44.44.44.222"));
        // `Dev0/Write` is a LEAF of Dev0 (a command topic), so a field, not a
        // point; the two channel members are the points.
        assert_eq!(v.points.len(), 2);
        assert_eq!(v.devices[0].fields.get("Write"), Some(&Value::String("x".into())));
        assert!(v.points.iter().any(|p| p.point == "channels · IN" && p.side == "input"));
        assert!(v.points.iter().any(|p| p.point == "channels · OUT" && p.side == "output"));
    }

    #[test]
    fn retraction_and_liveness_fallbacks() {
        let mut t = tree(&[(&format!("{P}sap/Device/44.44.44.151/name"), "Desk")]);
        let v = derive(&t, 1000 + STALE_SECS + 1, &|ip| (ip == "44.44.44.151").then_some(false));
        assert_eq!(v.devices[0].status, "offline");
        record(&mut t, &format!("{P}sap/Device/44.44.44.151/name"), b"", false, 2000);
        assert!(derive(&t, 2000, &|_| None).devices.is_empty());
        assert_eq!(side_of("tx_channels"), "output");
        assert_eq!(side_of("inbound"), "");
    }
}
