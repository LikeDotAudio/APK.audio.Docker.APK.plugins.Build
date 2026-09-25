// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Dante, as the engine hears it FROM THE BUS — the Dante controller's
//! (`apkaudio-dante`, container `Plugin-DANTE`) retained device snapshots,
//! its routing matrix and its event stream, read back into engine-local types.
//!
//! Owns: the topic contract the engine consumes (which topics, what a
//! zero-length payload means, which leaves a Dante device owns so a death can
//! erase them) and the tolerant parse of the controller's JSON into
//! [`DanteDeviceEntry`] / [`DanteRoute`]. Must not: talk to a Dante device, or
//! link `apkaudio-dante`.
//!
//! WHY NOT DEPEND ON THE DANTE CRATE. The bus is the only coupling between the
//! controller and the engine, and it stays that way on purpose: the engine is a
//! supervisor that kills and relaunches that plugin, and a supervisor that
//! cannot build while the thing it supervises is mid-edit is not supervising
//! anything. So the controller's `model::Device` is read here as
//! `serde_json::Value` and pulled apart by field name — every field optional,
//! every unknown field ignored. A controller that adds a field breaks nothing;
//! one that renames a field blanks one column, not the engine.
//!
//! THE TOPICS (contract: `DANTE_CONTRACT.md`, "MQTT topic contract"):
//!   · `APK.audio/System/Protocols/dante/Device/{seg}/snapshot` — retained JSON
//!     of one `model::Device`. `{seg}` is `sanitize_segment(name)`. A
//!     zero-length retained publish CLEARS it (rename, or an erase — ours).
//!     `"online": false` is the controller saying the device LEFT.
//!   · `APK.audio/System/Protocols/dante/Routing` — retained JSON array of
//!     `model::Subscription`, the whole matrix every time.
//!   · `APK.audio/System/Protocols/dante/Event` — ephemeral, one JSON object
//!     per controller hook event: `{kind, device, ts, …}`.
//!
//! AND ONE THE ENGINE WRITES — the flows (see [`DanteFlowEntry`]):
//!   · `APK.audio/Discovery/dante/_flow/{seg}/{tx|rx}-{id}` — retained JSON of
//!     one flow the device REPORTED, channels nested, routing joined in.
//!   · `APK.audio/Discovery/dante/_flow/{seg}/rx-from-{peer seg}` — retained
//!     JSON of one flow the engine INFERRED from the device's subscriptions
//!     (`"origin": "inferred"`), because modern devices list their receive
//!     flows without the channels in them.
//!   · `APK.audio/Discovery/dante/_flows` — retained JSON array, one summary
//!     row per flow, channels counted rather than nested.

use apkaudio_contracts::topics::sanitize_segment;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Everything under the controller's branch.
pub const DANTE_ROOT: &str = "APK.audio/System/Protocols/dante";
/// One retained `model::Device` per device.
pub const SNAPSHOT_FILTER: &str = "APK.audio/System/Protocols/dante/Device/+/snapshot";
/// The whole routing matrix, retained.
pub const ROUTING_TOPIC: &str = "APK.audio/System/Protocols/dante/Routing";
/// One ephemeral JSON object per controller event.
pub const EVENT_TOPIC: &str = "APK.audio/System/Protocols/dante/Event";

/// Where the engine files each flow it derives, one retained JSON per flow.
pub const FLOW_TOPIC_ROOT: &str = "APK.audio/Discovery/dante/_flow";
/// One retained array summarising every flow.
pub const FLOWS_SUMMARY_TOPIC: &str = "APK.audio/Discovery/dante/_flows";
/// `origin` of a flow the device listed itself.
pub const ORIGIN_REPORTED: &str = "reported";
/// `origin` of a flow the engine grouped out of subscriptions. Never shown as
/// if the device had said it.
pub const ORIGIN_INFERRED: &str = "inferred";

/// What the engine subscribes to, in one place so `/api/looking-for`, the
/// README and the connection thread cannot disagree.
pub const SUBSCRIPTIONS: [&str; 3] = [SNAPSHOT_FILTER, ROUTING_TOPIC, EVENT_TOPIC];

/// The per-device leaves the Dante plugin keeps retained beside the snapshot
/// (`plugin:DANTE/SRC/src/lib.rs` `DEVICE_KEYS`). A death erases every one of
/// them — the retained tree answers "what is on this network now".
pub const DEVICE_LEAVES: [&str; 14] = [
    "device", "manufacturer", "model", "discovery", "services", "channels",
    "addresses", "mac", "vendor", "port", "hostname", "status", "last_online",
    "online_since",
];

/// The per-channel leaves (`CHANNEL_KEYS` there), under `.../Channel/{ch}/`.
pub const CHANNEL_LEAVES: [&str; 11] = [
    "channel", "device", "id", "sample_rate", "bit_depth", "latency_ms",
    "frames_per_packet", "flow_channels", "redundancy", "last_online",
    "online_since",
];

/// One message off the Dante branch, already classified and parsed.
#[derive(Debug, Clone)]
pub enum DanteMsg {
    /// `payload: None` is the zero-length clear.
    Snapshot { segment: String, payload: Option<Value>, retained: bool },
    /// `routes: None` is the zero-length clear.
    Routing { routes: Option<Vec<DanteRoute>>, retained: bool },
    Event { event: Value, retained: bool },
}

/// Read one publish. `None` for a topic that is not ours, or a payload that is
/// not the JSON the contract promises — a malformed message is dropped, never
/// allowed to invent a device.
///
/// `retained` is the MQTT RETAIN flag AS RECEIVED: set only on the broker's
/// replay when we subscribe, clear on a live forward. That difference is the
/// whole of the "is this evidence?" question — see `DiscoveryState::record_dante`.
pub fn classify(topic: &str, payload: &[u8], retained: bool) -> Option<DanteMsg> {
    let empty = payload.iter().all(|b| b.is_ascii_whitespace());
    if topic == ROUTING_TOPIC {
        if empty {
            return Some(DanteMsg::Routing { routes: None, retained });
        }
        let v: Value = serde_json::from_slice(payload).ok()?;
        return Some(DanteMsg::Routing { routes: Some(parse_routes(&v)?), retained });
    }
    if topic == EVENT_TOPIC {
        if empty {
            return None;
        }
        let v: Value = serde_json::from_slice(payload).ok()?;
        return v.is_object().then_some(DanteMsg::Event { event: v, retained });
    }
    let rest = topic.strip_prefix(DANTE_ROOT)?.strip_prefix("/Device/")?;
    let segment = rest.strip_suffix("/snapshot")?;
    if segment.is_empty() || segment.contains('/') {
        return None;
    }
    if empty {
        return Some(DanteMsg::Snapshot { segment: segment.to_string(), payload: None, retained });
    }
    let v: Value = serde_json::from_slice(payload).ok()?;
    v.is_object().then(|| DanteMsg::Snapshot { segment: segment.to_string(), payload: Some(v), retained })
}

/// One channel, as much as the status page draws.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DanteChannelEntry {
    pub number: u16,
    pub name: String,
    /// Receive side only: the subscription status label.
    pub status: Option<String>,
    pub signal: Option<bool>,
}

/// How a device's receive side is doing, counted.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DanteSubscriptionSummary {
    pub total: usize,
    pub connected: usize,
    pub unresolved: usize,
    pub in_progress: usize,
    pub failed: usize,
}

/// One RX ← TX route, the unit of the matrix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DanteRoute {
    pub rx_device: String,
    pub rx_channel: u16,
    pub rx_channel_name: String,
    pub tx_device: String,
    pub tx_channel_name: String,
    /// The controller's status word (`connected_unicast`, `unresolved`,
    /// `failed(12)`, …) — kept verbatim, never guessed at.
    pub status: String,
    /// `connected` | `unresolved` | `in_progress` | `failed` | `none`.
    pub category: String,
}

/// One Dante device, as the controller last described it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DanteDeviceEntry {
    /// The topic segment — the map key, because a zero-length clear carries
    /// nothing else to find the entry by.
    pub segment: String,
    pub name: String,
    pub manufacturer: String,
    pub model: String,
    pub model_id: String,
    pub software_version: String,
    pub firmware_version: String,
    pub mac: String,
    pub vendor: String,
    pub addresses: Vec<String>,
    pub hostname: String,
    /// Advertised mDNS service tags: `arc`, `cmc`, `dbc`, `chan`, `video`.
    pub services: Vec<String>,
    pub arc_port: Option<u16>,
    pub tx_count: u16,
    pub rx_count: u16,
    pub tx_channels: Vec<DanteChannelEntry>,
    pub rx_channels: Vec<DanteChannelEntry>,
    pub sample_rate: Option<u32>,
    pub encoding: Option<u8>,
    pub latency_us: Option<u32>,
    pub aes67: Option<bool>,
    /// `leader` | `follower` | `passive` | `unknown`.
    pub clock_role: String,
    pub clock_locked: Option<bool>,
    pub preferred_leader: Option<bool>,
    pub clock_leader_id: Option<String>,
    pub subscriptions: DanteSubscriptionSummary,
    /// This device's own receive routes, from the snapshot — the fallback
    /// matrix when the `Routing` topic has not been heard.
    pub routes: Vec<DanteRoute>,
    /// Every flow on this device: the ones it reported, then the receive
    /// flows inferred from its subscriptions. TX `destinations` are empty
    /// here — they need the whole matrix, and are joined by
    /// `DiscoveryState::dante_flows_view`.
    pub flows: Vec<DanteFlowEntry>,
    /// What the controller says. `false` is a departure.
    pub online: bool,
    /// Engine clock: first and latest FRESH evidence from the bus (a live
    /// forward, never a broker replay — see `DiscoveryState::record_dante`).
    pub first_seen: u64,
    pub last_seen: u64,
    /// The controller's own clocks, carried for display.
    pub controller_last_seen: u64,
    pub last_interrogated: u64,
    pub last_error: Option<String>,
    /// `online:false` arrived as a live forward, i.e. from a RUNNING
    /// controller. Only such a departure may orphan `Plugin-DANTE`.
    pub left_reported_live: bool,
}

fn s(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").trim().to_string()
}

fn opt_u64(v: &Value, key: &str) -> Option<u64> {
    v.get(key).and_then(Value::as_u64)
}

/// A `SubscriptionStatus` as serde writes it: a bare word for the unit
/// variants, `{"failed": n}` / `{"unknown": n}` for the two that carry a code.
pub fn status_label(v: Option<&Value>) -> (String, &'static str) {
    let label = match v {
        None | Some(Value::Null) => "none".to_string(),
        Some(Value::String(word)) => word.clone(),
        Some(Value::Object(map)) => match map.iter().next() {
            Some((k, code)) => format!("{k}({code})"),
            None => "unknown".to_string(),
        },
        Some(other) => other.to_string(),
    };
    let category = if label.starts_with("connected") || label == "self_loop" {
        "connected"
    } else if label == "unresolved" {
        "unresolved"
    } else if label == "in_progress" {
        "in_progress"
    } else if label.starts_with("failed") {
        "failed"
    } else if label == "none" {
        "none"
    } else {
        // An unknown code is not a working route; saying "failed" would be a
        // guess, so it is counted with the routes that are not connected.
        "unresolved"
    };
    (label, category)
}

/// One `model::Subscription`. `None` when it names no receiver.
pub fn parse_route(v: &Value) -> Option<DanteRoute> {
    let rx_device = s(v, "rx_device");
    let rx_channel = u16::try_from(opt_u64(v, "rx_channel")?).ok()?;
    if rx_device.is_empty() {
        return None;
    }
    let (status, category) = status_label(v.get("status"));
    Some(DanteRoute {
        rx_device,
        rx_channel,
        rx_channel_name: s(v, "rx_channel_name"),
        tx_device: s(v, "tx_device"),
        tx_channel_name: s(v, "tx_channel_name"),
        status,
        category: category.to_string(),
    })
}

/// The `Routing` payload: a JSON array of subscriptions. Anything else is not
/// a matrix and is refused whole rather than read as an empty one.
pub fn parse_routes(v: &Value) -> Option<Vec<DanteRoute>> {
    let arr = v.as_array()?;
    let mut routes: Vec<DanteRoute> = arr.iter().filter_map(parse_route).collect();
    routes.sort_by(|a, b| a.rx_device.cmp(&b.rx_device).then(a.rx_channel.cmp(&b.rx_channel)));
    Some(routes)
}

/// Count a set of routes. A route whose status is `none` is an empty receive
/// channel, not a subscription, and is not counted.
pub fn summarise(routes: &[DanteRoute]) -> DanteSubscriptionSummary {
    let mut sum = DanteSubscriptionSummary::default();
    for r in routes {
        match r.category.as_str() {
            "none" => continue,
            "connected" => sum.connected += 1,
            "in_progress" => sum.in_progress += 1,
            "failed" => sum.failed += 1,
            _ => sum.unresolved += 1,
        }
        sum.total += 1;
    }
    sum
}

/// `{"1": {...}, "2": {...}}` — a serde `BTreeMap<u16, Channel>` — as a list.
fn channels(v: Option<&Value>, rx: bool) -> Vec<DanteChannelEntry> {
    let Some(map) = v.and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut out: Vec<DanteChannelEntry> = map
        .iter()
        .filter_map(|(k, ch)| {
            let number = ch
                .get("number")
                .and_then(Value::as_u64)
                .or_else(|| k.parse().ok())
                .and_then(|n| u16::try_from(n).ok())?;
            Some(DanteChannelEntry {
                number,
                name: s(ch, "name"),
                status: if rx {
                    ch.get("status").filter(|x| !x.is_null()).map(|x| status_label(Some(x)).0)
                } else {
                    None
                },
                signal: ch.get("signal").and_then(Value::as_bool),
            })
        })
        .collect();
    out.sort_by_key(|c| c.number);
    out
}

impl DanteDeviceEntry {
    /// Read one snapshot. `segment` is the topic's, and wins as the key; the
    /// name comes from the body and falls back to the segment. The engine
    /// clocks (`first_seen`, `last_seen`) are stamped `now` here and adjusted
    /// by the caller, which knows whether this was fresh evidence.
    pub fn from_snapshot(segment: &str, v: &Value, now: u64) -> Self {
        let name = Some(s(v, "name")).filter(|n| !n.is_empty()).unwrap_or_else(|| segment.to_string());
        let endpoints = v.get("endpoints").cloned().unwrap_or(Value::Null);
        let settings = v.get("settings").cloned().unwrap_or(Value::Null);
        let clock = v.get("clock").cloned().unwrap_or(Value::Null);

        let addresses: Vec<String> = endpoints
            .get("addresses")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        let services: Vec<String> = endpoints
            .get("services")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();

        let tx_channels = channels(v.get("tx"), false);
        let rx_channels = channels(v.get("rx"), true);

        // The snapshot's own subscriptions are this device's receive side.
        let mut routes: Vec<DanteRoute> = v
            .get("subscriptions")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(parse_route).collect())
            .unwrap_or_default();
        routes.sort_by_key(|r| r.rx_channel);

        // A rate on the device's settings is the device's; failing that, the
        // first channel that states one speaks for the rest.
        let sample_rate = settings
            .get("sample_rate")
            .and_then(Value::as_u64)
            .or_else(|| {
                ["tx", "rx"].iter().find_map(|dir| {
                    v.get(*dir)?
                        .as_object()?
                        .values()
                        .find_map(|c| c.get("sample_rate").and_then(Value::as_u64))
                })
            })
            .and_then(|r| u32::try_from(r).ok());

        let count = |key: &str, fallback: usize| -> u16 {
            opt_u64(v, key)
                .and_then(|n| u16::try_from(n).ok())
                .filter(|n| *n > 0)
                .unwrap_or_else(|| u16::try_from(fallback).unwrap_or(u16::MAX))
        };
        let flows = parse_flows(&name, segment, v, &tx_channels, &rx_channels, &routes);
        let clock_role = Some(s(&clock, "role")).filter(|r| !r.is_empty()).unwrap_or_else(|| "unknown".to_string());

        Self {
            segment: segment.to_string(),
            name,
            manufacturer: s(v, "manufacturer"),
            model: s(v, "model"),
            model_id: s(v, "model_id"),
            software_version: s(v, "software_version"),
            firmware_version: s(v, "firmware_version"),
            mac: s(v, "mac"),
            vendor: s(v, "vendor"),
            addresses,
            hostname: s(&endpoints, "hostname"),
            services,
            arc_port: endpoints.get("arc_port").and_then(Value::as_u64).and_then(|p| u16::try_from(p).ok()),
            tx_count: count("tx_count", tx_channels.len()),
            rx_count: count("rx_count", rx_channels.len()),
            subscriptions: summarise(&routes),
            tx_channels,
            rx_channels,
            sample_rate,
            encoding: settings.get("encoding").and_then(Value::as_u64).and_then(|e| u8::try_from(e).ok()),
            latency_us: settings.get("latency_us").and_then(Value::as_u64).and_then(|l| u32::try_from(l).ok()),
            aes67: settings.get("aes67_enabled").and_then(Value::as_bool),
            clock_role,
            clock_locked: clock.get("locked").and_then(Value::as_bool),
            preferred_leader: clock.get("preferred_leader").and_then(Value::as_bool),
            clock_leader_id: clock.get("leader_id").and_then(Value::as_str).map(str::to_string),
            routes,
            flows,
            // Absent means the controller did not say it left: a snapshot is
            // published for a device it knows, and it says `false` on purpose.
            online: v.get("online").and_then(Value::as_bool).unwrap_or(true),
            first_seen: now,
            last_seen: now,
            controller_last_seen: opt_u64(v, "last_seen").unwrap_or(0),
            last_interrogated: opt_u64(v, "last_interrogated").unwrap_or(0),
            last_error: v.get("last_error").and_then(Value::as_str).map(str::to_string),
            left_reported_live: false,
        }
    }

    /// The address the roster files this device under: first IPv4, else the
    /// first of any family — the same rule as `model::Device::primary_address`.
    pub fn primary_address(&self) -> Option<&str> {
        self.addresses
            .iter()
            .find(|a| a.parse::<std::net::Ipv4Addr>().is_ok())
            .or_else(|| self.addresses.first())
            .map(String::as_str)
    }

    /// Every retained topic this device owns on the controller's branch —
    /// what a death erases. The snapshot, the fourteen device leaves, and the
    /// channel leaves for every TRANSMIT channel: the plugin files channels
    /// by their `_netaudio-chan` instance name, which is the tx channel's name.
    ///
    /// NOT the presence document at `APK.audio/Discovery/dante/{id}`: that one
    /// belongs to the plugin's presence tracker, which records the departure
    /// as `lastOffline` (PLAN-3318.01) — a status that must outlive the device,
    /// where these mirrors must not.
    pub fn owned_topics(&self) -> Vec<String> {
        let base = format!("{DANTE_ROOT}/Device/{}", self.segment);
        let mut topics = vec![format!("{base}/snapshot")];
        topics.extend(DEVICE_LEAVES.iter().map(|leaf| format!("{base}/{leaf}")));
        for ch in &self.tx_channels {
            if ch.name.is_empty() {
                continue;
            }
            let cbase = format!("{base}/Channel/{}", sanitize_segment(&ch.name));
            topics.extend(CHANNEL_LEAVES.iter().map(|leaf| format!("{cbase}/{leaf}")));
        }
        topics.extend(self.flow_topics());
        topics
    }

    /// The engine's own retained flow topics for this device — part of what
    /// it owns, so a death erases them with the rest.
    pub fn flow_topics(&self) -> Vec<String> {
        self.flows.iter().map(DanteFlowEntry::topic).collect()
    }

    /// The roster's service kinds for this device, in the mDNS vocabulary the
    /// other wires use, so one box heard over mDNS and controlled over Dante
    /// reads as the same thing twice rather than two things.
    pub fn service_kinds(&self) -> Vec<String> {
        if self.services.is_empty() {
            return vec!["_netaudio-arc._udp".to_string()];
        }
        self.services
            .iter()
            .map(|tag| match tag.as_str() {
                "video" => "_dantevideo._udp".to_string(),
                t => format!("_netaudio-{t}._udp"),
            })
            .collect()
    }
}

// ── FLOWS ────────────────────────────────────────────────────────────────────
//
// A Dante flow is what actually goes on the wire: one RTP stream carrying up to
// N channels, unicast to one receiver or multicast to a group. The controller
// reports each device's flows as `model::Flow` — `{id, direction, multicast,
// address, port, channels: [channel numbers in slot order], sample_rate,
// encoding, latency_us, peer}` — and says nothing about which channel is which
// or who is listening. That is joined here: names from the device's own
// channel maps, the receive side's sources from its own subscriptions, and the
// transmit side's receivers from the whole routing matrix.
//
// REPORTED VS INFERRED. Modern Dante firmware lists its RX flows with an
// EMPTY channel list, and some devices list no flows at all. The receive side
// is still knowable — the subscriptions say which rx channel listens to which
// tx channel on which device — so those subscriptions are grouped by
// transmitter into one `rx-from-{peer}` row each. Such a row is marked
// `origin: "inferred"` everywhere it appears: it describes the routing, not a
// packet stream the device vouched for (a unicast subscription to one peer
// could in truth span two flows, or ride a multicast one).

/// One end of a route, seen from a flow channel: `endpoint` is the
/// `channel@device` spelling people read; the parts are kept for filtering.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DanteFlowLink {
    pub endpoint: String,
    pub device: String,
    pub channel: String,
    /// The controller's status word, verbatim (`connected_unicast`, …).
    pub status: String,
    /// `connected` | `unresolved` | `in_progress` | `failed`.
    pub category: String,
}

/// One slot of one flow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DanteFlowChannel {
    /// 1-based position in the flow.
    pub slot: u16,
    /// The device's channel number in that slot.
    pub number: u16,
    /// Resolved from the device's tx/rx map; `Ch{n}` when it has none.
    pub name: String,
    /// RX flows: the tx channel this rx channel subscribes to.
    pub source: Option<DanteFlowLink>,
    /// TX flows: every rx channel subscribed to this tx channel.
    pub destinations: Vec<DanteFlowLink>,
}

/// One flow on one device. See the section comment for `origin`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DanteFlowEntry {
    /// `{device}:{tx|rx}:{id}`, or `{device}:rx-from:{peer}` when inferred.
    pub key: String,
    pub device: String,
    /// The device's topic segment, for the retained topic.
    pub device_segment: String,
    /// `tx` | `rx`.
    pub direction: String,
    /// The device's flow id; `None` on an inferred flow, which has none.
    pub id: Option<u16>,
    /// `reported` | `inferred`.
    pub origin: String,
    /// `None` when unknown — always so on an inferred flow.
    pub multicast: Option<bool>,
    pub address: Option<String>,
    pub port: Option<u16>,
    pub sample_rate: Option<u32>,
    pub encoding: Option<u8>,
    pub latency_us: Option<u32>,
    /// The device at the other end, when the flow (or the inference) names one.
    pub peer: Option<String>,
    pub channel_count: usize,
    pub channels: Vec<DanteFlowChannel>,
}

impl DanteFlowEntry {
    /// The last topic level: `tx-3`, `rx-1`, or `rx-from-Desk`.
    pub fn topic_leaf(&self) -> String {
        match (self.origin.as_str(), self.id) {
            (ORIGIN_REPORTED, Some(id)) => format!("{}-{id}", self.direction),
            _ => format!("rx-from-{}", sanitize_segment(self.peer.as_deref().unwrap_or("unknown"))),
        }
    }

    /// Where the engine files this flow, retained.
    pub fn topic(&self) -> String {
        format!("{FLOW_TOPIC_ROOT}/{}/{}", self.device_segment, self.topic_leaf())
    }

    /// The row in `_flows`: everything but the nested channels.
    pub fn summary_json(&self) -> Value {
        serde_json::json!({
            "key": self.key,
            "topic": self.topic(),
            "device": self.device,
            "direction": self.direction,
            "id": self.id,
            "origin": self.origin,
            "multicast": self.multicast,
            "address": self.address,
            "port": self.port,
            "sample_rate": self.sample_rate,
            "encoding": self.encoding,
            "latency_us": self.latency_us,
            "peer": self.peer,
            "channel_count": self.channel_count,
        })
    }
}

fn channel_name(map: &[DanteChannelEntry], number: u16) -> String {
    map.iter()
        .find(|c| c.number == number && !c.name.is_empty())
        .map(|c| c.name.clone())
        .unwrap_or_else(|| format!("Ch{number}"))
}

/// A route seen from its receiving end: the tx channel it listens to.
fn source_link(r: &DanteRoute) -> DanteFlowLink {
    DanteFlowLink {
        endpoint: format!("{}@{}", r.tx_channel_name, r.tx_device),
        device: r.tx_device.clone(),
        channel: r.tx_channel_name.clone(),
        status: r.status.clone(),
        category: r.category.clone(),
    }
}

/// A route seen from its transmitting end: the rx channel listening.
fn destination_link(r: &DanteRoute) -> DanteFlowLink {
    let channel = if r.rx_channel_name.is_empty() {
        format!("Ch{}", r.rx_channel)
    } else {
        r.rx_channel_name.clone()
    };
    DanteFlowLink {
        endpoint: format!("{channel}@{}", r.rx_device),
        device: r.rx_device.clone(),
        channel,
        status: r.status.clone(),
        category: r.category.clone(),
    }
}

/// A route that is a subscription (not an empty rx channel) to a named device.
fn is_live_route(r: &DanteRoute) -> bool {
    r.category != "none" && !r.tx_device.is_empty()
}

fn opt_num<T: TryFrom<u64>>(v: &Value, key: &str) -> Option<T> {
    v.get(key).and_then(Value::as_u64).and_then(|n| T::try_from(n).ok())
}

/// Every flow on one device: its `flows` array, read tolerantly (a flow with
/// no id or no recognisable direction is skipped — it could not be filed), then
/// one inferred RX flow per transmitter for every live subscription whose rx
/// channel no reported RX flow carries.
pub fn parse_flows(
    device: &str,
    segment: &str,
    v: &Value,
    tx: &[DanteChannelEntry],
    rx: &[DanteChannelEntry],
    routes: &[DanteRoute],
) -> Vec<DanteFlowEntry> {
    let mut out: Vec<DanteFlowEntry> = Vec::new();
    for f in v.get("flows").and_then(Value::as_array).into_iter().flatten() {
        let Some(id) = opt_num::<u16>(f, "id") else { continue };
        let direction = s(f, "direction").to_ascii_lowercase();
        if direction != "tx" && direction != "rx" {
            continue;
        }
        let key = format!("{device}:{direction}:{id}");
        // Two flows with one id and direction would share a topic; the first wins.
        if out.iter().any(|e| e.key == key) {
            continue;
        }
        let numbers: Vec<u16> = f
            .get("channels")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_u64).filter_map(|n| u16::try_from(n).ok()).collect())
            .unwrap_or_default();
        let channels: Vec<DanteFlowChannel> = numbers
            .iter()
            .enumerate()
            .map(|(i, &number)| {
                let is_tx = direction == "tx";
                DanteFlowChannel {
                    slot: u16::try_from(i + 1).unwrap_or(u16::MAX),
                    number,
                    name: channel_name(if is_tx { tx } else { rx }, number),
                    source: if is_tx {
                        None
                    } else {
                        routes.iter().find(|r| r.rx_channel == number && is_live_route(r)).map(source_link)
                    },
                    destinations: Vec::new(),
                }
            })
            .collect();
        let peer = Some(s(f, "peer")).filter(|p| !p.is_empty());
        out.push(DanteFlowEntry {
            key,
            device: device.to_string(),
            device_segment: segment.to_string(),
            direction,
            id: Some(id),
            origin: ORIGIN_REPORTED.to_string(),
            multicast: f.get("multicast").and_then(Value::as_bool),
            address: Some(s(f, "address")).filter(|a| !a.is_empty()),
            port: opt_num(f, "port"),
            sample_rate: opt_num(f, "sample_rate"),
            encoding: opt_num(f, "encoding"),
            latency_us: opt_num(f, "latency_us"),
            peer,
            channel_count: channels.len(),
            channels,
        });
    }

    // Receive channels some reported RX flow already accounts for.
    let covered: Vec<u16> = out
        .iter()
        .filter(|f| f.direction == "rx")
        .flat_map(|f| f.channels.iter().map(|c| c.number))
        .collect();
    let mut by_peer: std::collections::BTreeMap<&str, Vec<&DanteRoute>> = std::collections::BTreeMap::new();
    for r in routes.iter().filter(|r| is_live_route(r) && !covered.contains(&r.rx_channel)) {
        by_peer.entry(r.tx_device.as_str()).or_default().push(r);
    }
    for (peer, mut subs) in by_peer {
        subs.sort_by_key(|r| r.rx_channel);
        subs.dedup_by_key(|r| r.rx_channel);
        let channels: Vec<DanteFlowChannel> = subs
            .iter()
            .enumerate()
            .map(|(i, r)| DanteFlowChannel {
                slot: u16::try_from(i + 1).unwrap_or(u16::MAX),
                number: r.rx_channel,
                // The device's own map first, then the name the route carries.
                name: rx
                    .iter()
                    .find(|c| c.number == r.rx_channel && !c.name.is_empty())
                    .map(|c| c.name.clone())
                    .or_else(|| Some(r.rx_channel_name.clone()).filter(|n| !n.is_empty()))
                    .unwrap_or_else(|| format!("Ch{}", r.rx_channel)),
                source: Some(source_link(r)),
                destinations: Vec::new(),
            })
            .collect();
        out.push(DanteFlowEntry {
            key: format!("{device}:rx-from:{peer}"),
            device: device.to_string(),
            device_segment: segment.to_string(),
            direction: "rx".to_string(),
            id: None,
            origin: ORIGIN_INFERRED.to_string(),
            multicast: None,
            address: None,
            port: None,
            sample_rate: None,
            encoding: None,
            latency_us: None,
            peer: Some(peer.to_string()),
            channel_count: channels.len(),
            channels,
        });
    }
    out
}

/// Fill every TX flow channel's `destinations` from the routing matrix:
/// each live route whose tx side is this device and this channel's name
/// (Dante subscribes by NAME, compared as Dante does, ignoring ASCII case).
pub fn join_destinations(flows: &mut [DanteFlowEntry], routing: &[DanteRoute]) {
    for f in flows.iter_mut().filter(|f| f.direction == "tx") {
        for ch in &mut f.channels {
            ch.destinations = routing
                .iter()
                .filter(|r| {
                    is_live_route(r)
                        && r.tx_device.eq_ignore_ascii_case(&f.device)
                        && r.tx_channel_name.eq_ignore_ascii_case(&ch.name)
                })
                .map(destination_link)
                .collect();
        }
    }
}

/// Is this event kind worth a line in the activity log? Metering is a
/// firehose and `device_updated` fires on every re-read; both still count as
/// evidence, they are just not news.
pub fn event_is_news(kind: &str) -> bool {
    let k = kind.to_ascii_lowercase();
    !(k.contains("meter") || k == "device_updated" || k == "deviceupdated")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;

    /// A `model::Device` as `serde_json` writes it, with the fields the
    /// controller fills after a full interrogation.
    pub(crate) fn stagebox_json(online: bool) -> Value {
        json!({
            "name": "Stagebox",
            "default_name": "AVIO-1234",
            "manufacturer": "Audinate",
            "model": "AVIO USB",
            "model_id": "DAI2",
            "software_version": "4.2.1",
            "firmware_version": "1.0.3",
            "mac": "00:1d:c1:12:34:56",
            "vendor": "Audinate Pty Ltd",
            "endpoints": {
                "addresses": ["fe80::1", "192.168.1.40"],
                "hostname": "Stagebox.local",
                "arc_port": 4440, "cmc_port": 8800, "dbc_port": null,
                "services": ["arc", "cmc", "chan"]
            },
            "settings": {"sample_rate": 48000, "pull_up": null, "encoding": 24,
                         "latency_us": 1000, "aes67_enabled": false, "locked": null},
            "clock": {"role": "leader", "preferred_leader": true, "locked": true,
                      "leader_id": "00:1d:c1:ff:fe:12:34:56", "domain": 0, "source": null},
            "tx_count": 2, "rx_count": 2,
            "tx": {"1": {"number": 1, "name": "Mic 1", "default_name": null, "sample_rate": 48000,
                         "encoding": 24, "status": null, "signal": true, "level_dbfs": null},
                   "2": {"number": 2, "name": "Mic 2", "default_name": null, "sample_rate": null,
                         "encoding": null, "status": null, "signal": null, "level_dbfs": null}},
            "rx": {"1": {"number": 1, "name": "Out L", "default_name": null, "sample_rate": null,
                         "encoding": null, "status": "connected_unicast", "signal": null, "level_dbfs": null},
                   "2": {"number": 2, "name": "Out R", "default_name": null, "sample_rate": null,
                         "encoding": null, "status": {"failed": 12}, "signal": null, "level_dbfs": null}},
            "subscriptions": [
                {"rx_device": "Stagebox", "rx_channel": 2, "rx_channel_name": "Out R",
                 "tx_device": "Desk", "tx_channel_name": "Main R", "status": {"failed": 12}},
                {"rx_device": "Stagebox", "rx_channel": 1, "rx_channel_name": "Out L",
                 "tx_device": "Desk", "tx_channel_name": "Main L", "status": "connected_unicast"}
            ],
            "flows": [],
            "txt": {},
            "online": online,
            "first_seen": 1000, "last_seen": 2000, "last_interrogated": 1990,
            "last_error": null
        })
    }

    #[test]
    fn a_snapshot_reads_into_an_entry() {
        let e = DanteDeviceEntry::from_snapshot("Stagebox", &stagebox_json(true), 5000);
        assert_eq!(e.name, "Stagebox");
        assert_eq!(e.manufacturer, "Audinate");
        assert_eq!(e.model, "AVIO USB");
        assert_eq!(e.mac, "00:1d:c1:12:34:56");
        assert_eq!((e.tx_count, e.rx_count), (2, 2));
        assert_eq!(e.sample_rate, Some(48000));
        assert_eq!(e.encoding, Some(24));
        assert_eq!(e.clock_role, "leader");
        assert_eq!(e.clock_locked, Some(true));
        assert_eq!(e.arc_port, Some(4440));
        assert!(e.online);
        // IPv4 wins even when it is listed second.
        assert_eq!(e.primary_address(), Some("192.168.1.40"));
        // The failed route carries its code; the summary counts it as failed.
        assert_eq!(e.routes[0].rx_channel, 1, "routes are sorted by rx channel");
        assert_eq!(e.routes[1].status, "failed(12)");
        assert_eq!(e.subscriptions, DanteSubscriptionSummary {
            total: 2, connected: 1, unresolved: 0, in_progress: 0, failed: 1,
        });
        assert_eq!(e.rx_channels[1].status.as_deref(), Some("failed(12)"));
        assert_eq!(e.controller_last_seen, 2000);
    }

    #[test]
    fn a_thin_snapshot_still_reads() {
        // Before interrogation the controller knows a name and not much else.
        let e = DanteDeviceEntry::from_snapshot("Desk", &json!({"tx": {"1": {"name": "A"}}}), 7);
        assert_eq!(e.name, "Desk", "no name in the body — the segment speaks for it");
        assert_eq!(e.tx_count, 1, "counted from the channel map when the count is absent");
        assert_eq!(e.clock_role, "unknown");
        assert!(e.online, "a snapshot that does not say it left is a device that is here");
        assert_eq!(e.service_kinds(), vec!["_netaudio-arc._udp".to_string()]);
    }

    #[test]
    fn classify_reads_the_three_topics_and_nothing_else() {
        let snap = serde_json::to_vec(&stagebox_json(true)).unwrap();
        match classify("APK.audio/System/Protocols/dante/Device/Stagebox/snapshot", &snap, true) {
            Some(DanteMsg::Snapshot { segment, payload: Some(_), retained: true }) => {
                assert_eq!(segment, "Stagebox")
            }
            other => panic!("not a snapshot: {other:?}"),
        }
        // Zero-length is the MQTT erase.
        assert!(matches!(
            classify("APK.audio/System/Protocols/dante/Device/Stagebox/snapshot", b"", false),
            Some(DanteMsg::Snapshot { payload: None, .. })
        ));
        // A leaf is not a snapshot; a nested path is not a device.
        assert!(classify("APK.audio/System/Protocols/dante/Device/Stagebox/model", b"x", false).is_none());
        assert!(classify("APK.audio/System/Protocols/dante/Device/A/Channel/B/snapshot", b"{}", false).is_none());
        // Garbage is dropped, not turned into a device.
        assert!(classify("APK.audio/System/Protocols/dante/Device/X/snapshot", b"not json", false).is_none());
        assert!(classify("APK.audio/System/Protocols/dante/Device/X/snapshot", b"[1]", false).is_none());

        let routing = br#"[{"rx_device":"B","rx_channel":2,"rx_channel_name":"r2","tx_device":"A","tx_channel_name":"t","status":"unresolved"},
                           {"rx_device":"A","rx_channel":1,"rx_channel_name":"r1","tx_device":"B","tx_channel_name":"t","status":"in_progress"}]"#;
        match classify(ROUTING_TOPIC, routing, false) {
            Some(DanteMsg::Routing { routes: Some(r), retained: false }) => {
                assert_eq!(r.len(), 2);
                assert_eq!(r[0].rx_device, "A", "sorted by receiver");
                assert_eq!(r[1].category, "unresolved");
            }
            other => panic!("not routing: {other:?}"),
        }
        assert!(matches!(classify(ROUTING_TOPIC, b"", true), Some(DanteMsg::Routing { routes: None, .. })));
        assert!(classify(ROUTING_TOPIC, b"{}", false).is_none(), "an object is not a matrix");

        assert!(matches!(
            classify(EVENT_TOPIC, br#"{"kind":"device_left","device":"A","ts":1}"#, false),
            Some(DanteMsg::Event { .. })
        ));
        assert!(classify("APK.audio/System/Protocols/ptp/Device/x/snapshot", b"{}", false).is_none());
    }

    #[test]
    fn status_words_map_to_categories() {
        assert_eq!(status_label(Some(&json!("connected_multicast"))).1, "connected");
        assert_eq!(status_label(Some(&json!("self_loop"))).1, "connected");
        assert_eq!(status_label(Some(&json!({"unknown": 99}))), ("unknown(99)".to_string(), "unresolved"));
        assert_eq!(status_label(None).1, "none");
        assert_eq!(summarise(&[]).total, 0);
    }

    #[test]
    fn a_device_owns_its_snapshot_leaves_and_channel_leaves() {
        let e = DanteDeviceEntry::from_snapshot("Stagebox", &stagebox_json(true), 1);
        let t = e.owned_topics();
        assert_eq!(t[0], "APK.audio/System/Protocols/dante/Device/Stagebox/snapshot");
        assert!(t.contains(&"APK.audio/System/Protocols/dante/Device/Stagebox/last_online".to_string()));
        // "Mic 1" is filed as `Mic_1`, exactly as the plugin sanitises it.
        assert!(t.contains(&"APK.audio/System/Protocols/dante/Device/Stagebox/Channel/Mic_1/sample_rate".to_string()));
        // Plus the engine's own flow topic: its two subscriptions to Desk,
        // grouped into one inferred flow (it reports no flows of its own).
        assert_eq!(t.len(), 1 + DEVICE_LEAVES.len() + 2 * CHANNEL_LEAVES.len() + 1);
        assert!(t.contains(&"APK.audio/Discovery/dante/_flow/Stagebox/rx-from-Desk".to_string()));
        assert!(
            !t.iter().any(|x| x.starts_with("APK.audio/Discovery/") && !x.starts_with(FLOW_TOPIC_ROOT)),
            "presence is the plugin's"
        );
        assert_eq!(
            e.service_kinds(),
            vec!["_netaudio-arc._udp", "_netaudio-cmc._udp", "_netaudio-chan._udp"]
        );
    }

    /// A device that lists its flows the old way: a TX multicast flow and a
    /// unicast RX flow WITH its channels, and a modern-style RX flow without.
    pub(crate) fn desk_json() -> Value {
        json!({
            "name": "Desk",
            "tx": {"1": {"number": 1, "name": "Main L"}, "2": {"number": 2, "name": "Main R"},
                   "3": {"number": 3, "name": ""}},
            "rx": {"1": {"number": 1, "name": "Talkback", "status": "connected_unicast"},
                   "2": {"number": 2, "name": "Return", "status": "unresolved"},
                   "5": {"number": 5, "name": "Spare"}},
            "subscriptions": [
                {"rx_device": "Desk", "rx_channel": 1, "rx_channel_name": "Talkback",
                 "tx_device": "Stagebox", "tx_channel_name": "Mic 1", "status": "connected_unicast"},
                {"rx_device": "Desk", "rx_channel": 2, "rx_channel_name": "Return",
                 "tx_device": "Laptop", "tx_channel_name": "Out 1", "status": "unresolved"},
                {"rx_device": "Desk", "rx_channel": 5, "rx_channel_name": "Spare",
                 "tx_device": "", "tx_channel_name": "", "status": "none"}
            ],
            "flows": [
                {"id": 3, "direction": "tx", "multicast": true, "address": "239.255.1.3", "port": 4321,
                 "channels": [2, 1, 3], "sample_rate": 48000, "encoding": 24, "latency_us": 1000, "peer": null},
                {"id": 1, "direction": "rx", "multicast": false, "address": "192.168.1.50", "port": 14336,
                 "channels": [1], "sample_rate": 48000, "encoding": 24, "latency_us": 2000, "peer": "Stagebox"},
                {"id": 2, "direction": "rx", "multicast": false, "address": null, "port": null,
                 "channels": [], "sample_rate": null, "encoding": null, "latency_us": null, "peer": "Laptop"},
                {"direction": "tx", "channels": [1]},
                {"id": 9, "direction": "sideways", "channels": []}
            ]
        })
    }

    #[test]
    fn flows_parse_with_names_slots_and_sources() {
        let e = DanteDeviceEntry::from_snapshot("Desk", &desk_json(), 1);
        let keys: Vec<&str> = e.flows.iter().map(|f| f.key.as_str()).collect();
        // The id-less and sideways flows could not be filed and are skipped;
        // the Laptop subscription is on no reported flow's channels, so it is
        // inferred — alongside the reported (empty) RX flow 2, not instead of it.
        assert_eq!(keys, vec!["Desk:tx:3", "Desk:rx:1", "Desk:rx:2", "Desk:rx-from:Laptop"]);

        let tx = &e.flows[0];
        assert_eq!(tx.origin, ORIGIN_REPORTED);
        assert_eq!((tx.multicast, tx.address.as_deref(), tx.port), (Some(true), Some("239.255.1.3"), Some(4321)));
        assert_eq!((tx.sample_rate, tx.encoding, tx.latency_us), (Some(48000), Some(24), Some(1000)));
        // Slot order is the flow's, names come from the tx map, `Ch{n}` when blank.
        let chans: Vec<(u16, u16, &str)> = tx.channels.iter().map(|c| (c.slot, c.number, c.name.as_str())).collect();
        assert_eq!(chans, vec![(1, 2, "Main R"), (2, 1, "Main L"), (3, 3, "Ch3")]);
        assert_eq!(tx.channel_count, 3);
        assert_eq!(tx.topic(), "APK.audio/Discovery/dante/_flow/Desk/tx-3");

        let rx = &e.flows[1];
        assert_eq!(rx.peer.as_deref(), Some("Stagebox"));
        assert_eq!(rx.channels[0].name, "Talkback");
        let src = rx.channels[0].source.as_ref().expect("rx channel 1 has a source");
        assert_eq!(src.endpoint, "Mic 1@Stagebox");
        assert_eq!(src.category, "connected");
        assert_eq!(rx.topic(), "APK.audio/Discovery/dante/_flow/Desk/rx-1");

        assert!(e.flows[2].channels.is_empty(), "a reported empty RX flow is kept as the device said it");

        let inf = &e.flows[3];
        assert_eq!(inf.origin, ORIGIN_INFERRED);
        assert_eq!((inf.id, inf.multicast, inf.peer.as_deref()), (None, None, Some("Laptop")));
        assert_eq!(inf.channels.len(), 1, "the empty (`none`) rx channel 5 is not a subscription");
        assert_eq!(inf.channels[0].name, "Return");
        assert_eq!(inf.channels[0].source.as_ref().map(|l| l.status.as_str()), Some("unresolved"));
        assert_eq!(inf.topic(), "APK.audio/Discovery/dante/_flow/Desk/rx-from-Laptop");
    }

    #[test]
    fn empty_channel_rx_flows_are_inferred_per_transmitter() {
        // Modern: RX flows listed, channels empty; subscriptions to two peers.
        let v = json!({
            "name": "Amp Rack",
            "rx": {"1": {"number": 1, "name": "In A"}},
            "subscriptions": [
                {"rx_device": "Amp Rack", "rx_channel": 2, "rx_channel_name": "In B",
                 "tx_device": "Desk", "tx_channel_name": "Main R", "status": "connected_multicast"},
                {"rx_device": "Amp Rack", "rx_channel": 1, "rx_channel_name": "In A",
                 "tx_device": "Desk", "tx_channel_name": "Main L", "status": "connected_multicast"},
                {"rx_device": "Amp Rack", "rx_channel": 3, "rx_channel_name": "",
                 "tx_device": "Stagebox", "tx_channel_name": "Mic 1", "status": {"failed": 12}}
            ],
            "flows": [{"id": 1, "direction": "rx", "channels": []}]
        });
        let e = DanteDeviceEntry::from_snapshot("Amp_Rack", &v, 1);
        let inferred: Vec<&DanteFlowEntry> = e.flows.iter().filter(|f| f.origin == ORIGIN_INFERRED).collect();
        assert_eq!(inferred.len(), 2, "one per transmitter");
        let desk = inferred.iter().find(|f| f.peer.as_deref() == Some("Desk")).unwrap();
        let slots: Vec<(u16, u16, &str)> = desk.channels.iter().map(|c| (c.slot, c.number, c.name.as_str())).collect();
        assert_eq!(slots, vec![(1, 1, "In A"), (2, 2, "In B")], "sorted by rx channel; name from map, else route");
        let sb = inferred.iter().find(|f| f.peer.as_deref() == Some("Stagebox")).unwrap();
        assert_eq!(sb.channels[0].name, "Ch3", "no name anywhere");
        assert_eq!(sb.channels[0].source.as_ref().unwrap().status, "failed(12)");
        assert_eq!(sb.topic(), "APK.audio/Discovery/dante/_flow/Amp_Rack/rx-from-Stagebox");
        // No flows key at all, and no subscriptions: nothing, and no panic.
        assert!(DanteDeviceEntry::from_snapshot("X", &json!({"flows": "garbage"}), 1).flows.is_empty());
    }

    #[test]
    fn tx_destinations_join_from_the_matrix() {
        let mut e = DanteDeviceEntry::from_snapshot("Desk", &desk_json(), 1);
        let routing = parse_routes(&json!([
            {"rx_device": "Amp Rack", "rx_channel": 1, "rx_channel_name": "In A",
             "tx_device": "Desk", "tx_channel_name": "main l", "status": "connected_multicast"},
            {"rx_device": "Amp Rack", "rx_channel": 2, "rx_channel_name": "",
             "tx_device": "Desk", "tx_channel_name": "Main R", "status": "in_progress"},
            {"rx_device": "Monitor", "rx_channel": 4, "rx_channel_name": "L",
             "tx_device": "Desk", "tx_channel_name": "Main L", "status": "connected_unicast"},
            {"rx_device": "Other", "rx_channel": 1, "rx_channel_name": "x",
             "tx_device": "Laptop", "tx_channel_name": "Main L", "status": "connected_unicast"}
        ]))
        .unwrap();
        join_destinations(&mut e.flows, &routing);
        let tx = &e.flows[0];
        let dests = |slot: usize| -> Vec<String> { tx.channels[slot].destinations.iter().map(|d| d.endpoint.clone()).collect() };
        assert_eq!(dests(0), vec!["Ch2@Amp Rack"], "Main R: an unnamed rx channel reads as Ch{{n}}");
        assert_eq!(dests(1), vec!["In A@Amp Rack", "L@Monitor"], "Main L, matched ignoring case; not Laptop's");
        assert!(dests(2).is_empty());
        assert_eq!(tx.channels[0].destinations[0].category, "in_progress");
        // RX flows are not touched by the join.
        assert!(e.flows[1].channels[0].destinations.is_empty());
    }

    #[test]
    fn metering_is_evidence_but_not_news() {
        assert!(!event_is_news("metering"));
        assert!(!event_is_news("device_updated"));
        assert!(event_is_news("subscription_changed"));
        assert!(event_is_news("device_left"));
    }
}
