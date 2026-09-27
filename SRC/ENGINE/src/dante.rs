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

mod flows;
mod json;
mod route;
mod topics;

pub use flows::{join_destinations, parse_flows, DanteFlowEntry, ORIGIN_INFERRED};
pub use route::{parse_route, parse_routes, status_label, summarise, DanteRoute, DanteSubscriptionSummary};
pub use topics::*;

use json::{opt_u64, s};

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
    fn metering_is_evidence_but_not_news() {
        assert!(!event_is_news("metering"));
        assert!(!event_is_news("device_updated"));
        assert!(event_is_news("subscription_changed"));
        assert!(event_is_news("device_left"));
    }
}
