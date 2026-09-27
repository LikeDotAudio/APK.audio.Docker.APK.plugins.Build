// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Reading one controller snapshot into a `DanteDeviceEntry`, and how the
//! roster names that device.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::dante::json::{opt_u64, s};
use crate::dante::{parse_flows, parse_route, status_label, summarise, DanteFlowEntry, DanteRoute, DanteSubscriptionSummary};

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dante::tests::stagebox_json;
    use serde_json::json;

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
}
