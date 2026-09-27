// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Shared state store and data models for APK Discovery Engine.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::dante::{self, DanteDeviceEntry, DanteMsg, DanteRoute};
use crate::launcher::PluginStatusSnapshot;
use crate::mdns::MdnsDiscovered;
use crate::net_utils::{eui64_to_mac, list_host_ips, normalize_mac, read_arp_macs};
use crate::ping::{PingSeen, PING_TTL_SECS};
use crate::ptp::PtpDiscovered;
use crate::sap::SapDiscovered;
use crate::serial::{self, SerialPort, SerialScan, UsbDevice};
use crate::scanner::{parse_arp_table, DiscoveredDevice, VERIFIED_TTL_SECS};

mod clock;
#[cfg(test)]
mod test_support;

pub use clock::{now_secs, iso_now};

/// Serialize an entry and stamp it with how close it is to being declared dead.
/// `alive` is what the dashboard colours on; `expires_in_secs` is the countdown.
/// A VISA resource that names an instrument BEHIND a LAN gateway rather than
/// the host itself: `TCPIP0::44.44.44.222::gpib7,4::INSTR`. The VXI-11 device
/// name carries the bus address; `inst0` and `SOCKET` resources are the host.
pub fn is_gateway_bus_resource(resource: &str) -> bool {
    resource
        .split("::")
        .any(|part| part.contains(',') && part.chars().next().map_or(false, |c| c.is_ascii_alphabetic()))
}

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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MdnsServiceEntry {
    pub service_type: String,
    pub plugin_token: String,
    pub device_name: String,
    pub source_ip: String,
    pub first_seen: u64,
    pub last_seen: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PtpClockEntry {
    pub clock_identity: String,
    pub domain: u8,
    /// The message type seen MOST RECENTLY. Kept because it is what the log
    /// line prints, and deliberately NOT what the role is decided from — see
    /// `messages` below.
    pub message_type: String,
    /// ⚠️ EVERY MESSAGE TYPE THIS CLOCK HAS SENT, AND HOW MANY OF EACH.
    ///
    /// The single `message_type` above is the last packet that happened to
    /// arrive, and a role cannot be read off it: a grandmaster that has just
    /// answered a Delay_Req reads `Delay_Resp` for that instant, and a follower
    /// that has never sent a Sync in its life reads `Delay_Req` forever. The
    /// table drew both as "a PTP clock" and drew the message beside them as
    /// though it were a property of the clock rather than of one packet.
    /// WHAT THE STANDARD SAYS, which is what `role` below is derived from:
    ///   · Sync (+ Follow_Up when two-step) is sent ONLY by the clock that is
    ///     currently master on that path. It is the distribution of time, and
    ///     it is the one unambiguous piece of evidence for "this is the leader".
    ///   · Announce is sent by a master-CAPABLE clock, advertising itself into
    ///     the Best Master Clock Algorithm. Announcing is standing for
    ///     election; syncing is holding office.
    ///   · Delay_Req / Pdelay_Req come from FOLLOWERS measuring path delay. A
    ///     clock that only ever sends these is a slave, and calling it a
    ///     grandmaster — as a flat list of "PTP Clocks Detected" does — is
    ///     backwards.
    pub messages: BTreeMap<String, u64>,
    /// `leader` | `announcer` | `follower` | `responder` | `unknown`.
    /// Derived from `messages` on every packet; see `ptp_role`.
    pub role: String,
    /// Follow_Up seen, so this domain is running TWO-STEP: the Sync carries no
    /// usable timestamp and the Follow_Up that chases it does.
    pub two_step: bool,
    /// When this clock's retained presence doc was last republished. PTP is a
    /// firehose — see `record_ptp` — and a retained topic rewritten eight times
    /// a second says nothing a topic rewritten twice a minute does not.
    #[serde(default)]
    pub last_announced: u64,
    pub version: u8,
    pub source_ip: String,
    pub port: u16,
    pub sequence_id: u16,
    pub first_seen: u64,
    pub last_seen: u64,
    /// WHAT KIND OF PTP, AND WHAT TIME IT SAYS — read off the packet on the
    /// first of each message type and every 100th after (`record_ptp`). A
    /// profile does not change packet to packet; checking now and then is
    /// enough, and parsing all of every Sync at eight a second is not.
    #[serde(default)]
    pub detail: PtpClockDetail,
}

/// The accumulated reading of one clock's packets. See `PtpClockEntry::detail`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PtpClockDetail {
    /// The profile this adds up to, e.g. "IEEE 1588 Default E2E profile".
    pub profile: String,
    /// "PTPv2 · IEEE 1588-2008", "PTPv1 · IEEE 1588-2002", …
    pub version_label: String,
    pub transport: String,
    pub transport_specific: u8,
    pub minor_version: u8,
    pub subdomain: Option<String>,
    /// "E2E" (Delay_Req/Resp) | "P2P" (Pdelay) | "".
    pub delay_mechanism: String,
    pub two_step: bool,
    pub ptp_timescale: bool,
    pub utc_offset_valid: bool,
    pub sync_log_interval: Option<i8>,
    pub announce_log_interval: Option<i8>,
    /// Inside AES67's permitted ranges (UDP, Sync 2^-4..2^1, Announce 2^0..2^4).
    pub aes67_compatible: Option<bool>,
    pub announce: Option<crate::ptp::AnnounceDataset>,
    pub v1_grandmaster: Option<crate::ptp::V1Grandmaster>,
    /// The time the clock last said, and when (host ms) it said it — the page
    /// ticks it forward from there.
    pub time: Option<PtpTime>,
    /// How many packets have been read in full, and when the last was.
    pub checks: u64,
    pub checked_at: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PtpTime {
    pub seconds: u64,
    pub nanoseconds: u32,
    pub received_at_ms: u64,
    /// Which message it came from (Follow_Up, Sync, Announce).
    pub from: String,
}

/// Name the profile from what the packets said. Inference, and the page says
/// so; the evidence (version, SDO, domain, rates, delay mechanism) is beside it.
pub fn ptp_profile(version: u8, domain: u8, d: &PtpClockDetail) -> String {
    if version == 1 {
        return "IEEE 1588-2002 (PTPv1)".to_string();
    }
    let base = if d.transport_specific == 1 {
        "gPTP · IEEE 802.1AS".to_string()
    } else if domain == 127 {
        "SMPTE ST 2059-2 (domain 127)".to_string()
    } else if domain == 0 && d.sync_log_interval == Some(-3) {
        "AES67 media profile".to_string()
    } else {
        match d.delay_mechanism.as_str() {
            "E2E" => "IEEE 1588 Default E2E profile".to_string(),
            "P2P" => "IEEE 1588 Default P2P profile".to_string(),
            _ => "IEEE 1588 Default profile".to_string(),
        }
    };
    if d.minor_version == 1 { format!("{base} · v2.1 (1588-2019)") } else { base }
}

/// What changed when a PTP packet arrived — and therefore what, if anything,
/// is worth SAYING about it.
///
/// ⚠️ PTP IS A FIREHOSE AND MOST OF IT IS NOT NEWS. A grandmaster on this bench
/// sends a Sync roughly eight times a second; two of them were producing 238
/// Syncs between one sweep and the next. Every single packet used to print a
/// line, publish an MQTT event, append to the Live Activity Log and rewrite a
/// retained presence document — so the log a person opens to see what the
/// engine is DOING was several hundred identical lines of "PTP Sync packet",
/// and anything else that happened was pushed off the end of a 100-entry ring.
/// The traffic is ephemeral and its value is entirely in the AGGREGATE: that
/// the clock is there, what role it is playing, and how many of each message
/// it has sent. All three live in the clock entry and are on the PTP tab.
/// So a packet is recorded ALWAYS and announced only when it is news.
#[derive(Debug, Clone, Copy)]
pub struct PtpUpdate {
    /// First time this clock has been heard on this domain.
    pub is_new: bool,
    /// Its role changed — a follower that started syncing, most usefully.
    pub role_changed: bool,
    /// Its retained presence doc is older than the refresh interval.
    pub presence_due: bool,
}

impl PtpUpdate {
    /// Worth a log line and an event. Everything else is a counter moving.
    pub fn is_news(&self) -> bool {
        self.is_new || self.role_changed
    }
}

/// How often a clock's retained presence document is rewritten, however many
/// packets arrive in between.
pub const PTP_PRESENCE_REFRESH_SECS: u64 = 30;

/// What a clock IS, from every message type it has been heard sending.
///
/// Ordered by strength of evidence, strongest first — a clock that both
/// announces and syncs is a leader, not an announcer.
pub fn ptp_role(messages: &BTreeMap<String, u64>) -> &'static str {
    let seen = |name: &str| messages.get(name).copied().unwrap_or(0) > 0;
    if seen("Sync") {
        // Holding office: it is distributing time on this domain right now.
        "leader"
    } else if seen("Announce") {
        // Standing for election, or master on a path we cannot see the Sync of.
        "announcer"
    } else if seen("Delay_Resp") || seen("Pdelay_Resp") || seen("Pdelay_Resp_Follow_Up") {
        // Answering delay measurements is master-side behaviour, but a
        // responder we have never heard Sync from is not something to draw as
        // the grandmaster of a domain.
        "responder"
    } else if seen("Delay_Req") || seen("Pdelay_Req") {
        // Asking for path delay is what a SLAVE does.
        "follower"
    } else {
        "unknown"
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PingHostEntry {
    pub host: PingSeen,
    pub first_seen: u64,
    pub last_seen: u64,
}

/// A serial port as the engine has held it: the sysfs reading plus when.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SerialPortEntry {
    #[serde(flatten)]
    pub port: SerialPort,
    pub first_seen: u64,
    pub last_seen: u64,
}

/// A USB device as the engine has held it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsbDeviceEntry {
    #[serde(flatten)]
    pub device: UsbDevice,
    pub first_seen: u64,
    pub last_seen: u64,
}

/// What one serial scan changed. Plugs are news; the unplugged come back as
/// death records the caller erases from the bus.
#[derive(Debug, Default)]
pub struct SerialChanges {
    pub plugged_ports: Vec<SerialPort>,
    pub plugged_usb: Vec<UsbDevice>,
    pub deaths: Vec<DeathRecord>,
}

impl SerialChanges {
    pub fn is_empty(&self) -> bool {
        self.plugged_ports.is_empty() && self.plugged_usb.is_empty() && self.deaths.is_empty()
    }
}

/// A key as one topic segment: `/`, `+`, `#` and spaces are the bus's.
/// `ttyUSB0 — FTDI FT232R USB UART (SN A10KXYZ)`.
pub fn serial_label(p: &SerialPort) -> String {
    let what = [p.manufacturer.as_deref(), p.product.as_deref()]
        .iter()
        .flatten()
        .copied()
        .collect::<Vec<_>>()
        .join(" ");
    let mut label = p.dev_path.clone();
    if !what.is_empty() {
        label.push_str(&format!(" — {what}"));
    } else {
        label.push_str(&format!(" — {}", p.kind));
    }
    if let Some(sn) = &p.serial {
        label.push_str(&format!(" (SN {sn})"));
    }
    label
}

/// A USB device's human name, or its class when it has none.
pub fn usb_label(d: &UsbDevice) -> String {
    match (&d.manufacturer, &d.product) {
        (Some(m), Some(p)) if p.starts_with(m.as_str()) => p.clone(),
        (Some(m), Some(p)) => format!("{m} {p}"),
        (None, Some(p)) => p.clone(),
        (Some(m), None) => format!("{m} {}", d.class_name),
        (None, None) => d.class_name.clone(),
    }
}

pub fn topic_segment(key: &str) -> String {
    key.chars().map(|c| if matches!(c, '/' | '+' | '#' | ' ') { '_' } else { c }).collect()
}

/// The identity of a PORT: the name and what is behind it. A different
/// adapter that takes over `ttyUSB0` is a different port.
pub fn serial_port_key(p: &SerialPort) -> String {
    format!("{}|{}", p.name, p.usb_key.as_deref().unwrap_or(&p.sysfs_path))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SapSessionEntry {
    pub session_name: String,
    pub source_ip: String,
    pub payload_preview: String,
    pub first_seen: u64,
    pub last_seen: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveryEventEntry {
    pub id: u64,
    pub timestamp: u64,
    pub iso_time: String,
    pub category: String, // "scanner", "ptp", "sap", "mdns", "launcher", "engine"
    pub protocol: String,
    pub summary: String,
    pub details: serde_json::Value,
}

/// A thing that was discovered and has now stopped answering.
///
/// Discovery keeps no ghosts: once an entry outlives its TTL it is removed from
/// the live maps, every retained topic it owned is erased from the broker, and
/// what is left is this record — a receipt, held in a short rolling list so the
/// dashboard and `/api/deaths` can say what died and when.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeathRecord {
    /// Map key the entry lived under.
    pub id: String,
    /// "mdns" | "ptp" | "sap" | "device"
    pub kind: String,
    /// MQTT branch it was published under (plugin token or protocol).
    pub protocol: String,
    pub label: String,
    pub ip: String,
    pub first_seen: u64,
    pub last_seen: u64,
    pub died_at: u64,
    pub iso_died: String,
    /// How long it had been silent when it was declared dead.
    pub silent_secs: u64,
    pub reason: String,
    /// Every retained topic this entry owned, to be erased.
    pub topics: Vec<String>,
    /// Set when this was the last live source for a supervised plugin, which
    /// means that plugin's container has nothing left to serve.
    pub orphaned_service: Option<String>,
}

/// What a Resurrect press did. `resurrected` is the probe's answer, never the
/// caller's wish; `sweep` tells the HTTP layer whether to kick one off.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResurrectOutcome {
    pub resurrected: bool,
    /// False when the id is not in the graveyard at all — a stale page, or a
    /// row that another tab already resurrected.
    pub known: bool,
    pub kind: String,
    pub label: String,
    pub sweep: bool,
    pub note: String,
}

/// ── ONE SERVICE A DEVICE IS OFFERING, whatever wire it was heard on.
///
/// A service is a SUBSET OF A DEVICE and this type is that sentence made
/// structural. The engine listens on four wires and used to keep four flat
/// sibling maps — `devices`, `mdns_services`, `ptp_clocks`, `sap_sessions` —
/// with nothing relating them, so one box announcing two things was two rows
/// that did not know about each other. Measured on this bench: 44.44.44.168
/// announces `_nmos-node._tcp` AND `_ravenna._tcp`, 44.44.44.150 answers
/// `_airplay._tcp` under two names, and 44.44.44.33 is a 33220A that answers
/// `*IDN?` and could never have carried a service at all.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceService {
    /// Which listener heard it: `mdns` | `ptp` | `sap` | `visa` | `dante`
    /// (the Dante controller's snapshot, read back off the bus).
    pub wire: String,
    /// What the service IS, in that wire's own vocabulary — an mDNS service
    /// type, a PTP domain, an SAP session name, a VISA resource string.
    pub kind: String,
    /// What it called itself, when it said.
    pub name: String,
    /// The plugin this service launches, or empty. Carried on the SERVICE and
    /// not on the device, because it is the service type that maps to a plugin
    /// — one box can be the reason two different plugins are running.
    pub plugin_token: String,
    /// The address this piece of evidence was heard from — not necessarily
    /// the row's `address`: a box that moved keeps the service it announced
    /// from where it was, and the page links each to the IP it names.
    #[serde(default)]
    pub address: String,
    pub first_seen: u64,
    pub last_seen: u64,
    /// Heard from an address ARP now gives to a different box (or from before
    /// that box arrived). Shown on its own box's row for the record; it makes
    /// nothing online. See `DiscoveryState::place`.
    #[serde(default)]
    pub stale: bool,
}

/// Where one piece of evidence is filed in the roster — see `place`.
#[derive(Debug, Clone)]
struct Placement {
    key: String,
    address: String,
    mac: Option<String>,
    current: bool,
    stale: bool,
}

/// ── A DEVICE: ONE ADDRESS, AND EVERYTHING HEARD FROM IT.
///
/// Keyed on the address because that is the only identity all four wires share
/// — an mDNS announcement, a PTP Sync and an `*IDN?` reply agree on nothing
/// else. NOT a replacement for the four maps: those are the OBSERVATIONS, one
/// per wire, and each listener keeps writing to its own. This is the reading of
/// them, folded, and it is derived on demand so it can never drift from them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchDevice {
    /// The row's own key — `mac:…`, `res:…` (an instrument behind a gateway)
    /// or `addr:…` — stable across polls, so the page can link to the device
    /// itself rather than to whichever address it holds this minute.
    #[serde(default)]
    pub key: String,
    pub address: String,
    /// Every address any evidence on this row was heard from, current first.
    #[serde(default)]
    pub addresses: Vec<String>,
    /// Who made the box: the MAC's OUI (Plugin-PING's lookup), else what the
    /// Dante controller or `*IDN?` says the manufacturer is.
    #[serde(default)]
    pub vendor: Option<String>,
    /// Reverse DNS, when Plugin-PING resolved one.
    #[serde(default)]
    pub hostname: Option<String>,
    /// The box's MAC when anything established it — the row's real key.
    #[serde(default)]
    pub mac: Option<String>,
    /// `address` is where it is NOW (verified inside its TTL) rather than
    /// where it was last seen. A row that is not online never has this.
    #[serde(default)]
    pub address_current: bool,
    /// The best name anything has given it, or the address when nothing has.
    pub name: String,
    /// The SCPI/VISA identity, when this device has ever answered `*IDN?`.
    /// `None` is the ordinary case: most things on a bench are not instruments.
    pub identity: Option<DiscoveredDevice>,
    pub services: Vec<DeviceService>,
    pub first_seen: u64,
    /// The most recent moment ANY of its services or its identity was seen.
    pub last_seen: u64,
    /// True when the probed identity is answering, or any service is inside its
    /// TTL. A device is as alive as the liveliest thing it is doing.
    pub is_online: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortProbeTarget {
    pub port: u16,
    pub protocol: String,
    pub probe_method: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveCirclerTarget {
    pub interval_secs: u64,
    pub monitored_subnets: Vec<String>,
    pub candidate_sources: Vec<String>,
    pub probed_ports: Vec<PortProbeTarget>,
    pub instrument_families: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PassiveSnifferTarget {
    pub protocol: String,
    pub name: String,
    pub ports: Vec<u16>,
    pub multicast_groups: Vec<String>,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MdnsTargetService {
    pub service_type: String,
    pub plugin_token: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SupervisedPluginTarget {
    pub service_name: String,
    pub container_name: String,
    pub trigger: String,
}

/// One RAVENNA / AES67 stream as Plugin-RAVENNA describes it (`ravenna_bus.rs`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RavennaStreamEntry {
    /// The sanitized topic segments, as the plugin files them.
    pub host: String,
    pub stream: String,
    /// `format`, `destination`, `rtp_port`, `refclk`, … as last restated.
    pub fields: BTreeMap<String, String>,
    pub first_seen: u64,
    pub last_seen: u64,
}

/// One MIDI port as Plugin-MIDI describes it on the bus (`midi_bus.rs`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MidiPortEntry {
    /// `{Input|Output}/Dev{n}` — the plugin's index, not an identity.
    pub key: String,
    pub direction: String,
    pub name: String,
    pub presence_topic: String,
    pub first_seen: u64,
    pub last_seen: u64,
}

/// A topic the engine SUBSCRIBES to — the fifth "wire", where a plugin that
/// talks to devices tells the engine what it found.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BusSubscriptionTarget {
    pub topic: String,
    pub retained: bool,
    /// Who publishes it.
    pub source: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhatLookingFor {
    pub active_circler: ActiveCirclerTarget,
    pub passive_sniffers: Vec<PassiveSnifferTarget>,
    pub mdns_registered_services: Vec<MdnsTargetService>,
    pub supervised_plugins: Vec<SupervisedPluginTarget>,
    /// What the engine reads back off the bus. Today: the Dante controller.
    pub bus_subscriptions: Vec<BusSubscriptionTarget>,
}

/// What one Dante message changed, for the caller to act on.
#[derive(Debug, Clone, Default)]
pub struct DanteOutcome {
    /// A LIVE FORWARD from a running controller about a device that is here.
    /// The caller refreshes `Plugin-DANTE`'s idle timer on it (never launches
    /// it — see `record_dante`). A broker replay is never evidence.
    pub evidence: bool,
    /// Something worth putting on the engine's own `_event` stream.
    pub announce: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveryCounters {
    pub total_devices: usize,
    pub online_devices: usize,
    pub offline_devices: usize,
    pub mdns_services: usize,
    pub ptp_clocks: usize,
    pub sap_sessions: usize,
    pub visa_instruments: usize,
    pub active_plugins: usize,
    pub total_plugins: usize,
    pub sweep_count: u64,
    pub arp_hosts: usize,
    pub events_count: usize,
    /// Everything that has been declared dead and erased since boot.
    pub deaths_total: u64,
    /// Live entries whose last sighting is already past half their TTL.
    pub dying_entries: usize,
    /// Dante devices the controller has described on the bus.
    pub dante_devices: usize,
    /// Dante receive channels with a subscription on them (any status).
    pub dante_subscriptions: usize,
    /// Dante flows, reported and inferred (`DiscoveryState::dante_flows_view`).
    pub dante_flows: usize,
    /// Channel slots across those flows.
    pub dante_flow_channels: usize,
}

pub struct DiscoveryState {
    pub started_at: u64,
    pub http_port: u16,
    pub broker_host: String,
    pub broker_port: u16,
    pub circling_interval_secs: u64,
    pub inactivity_timeout_secs: u64,
    /// Silence past this many seconds and a discovered entry is dead.
    pub presence_ttl_secs: u64,
    pub compose_file: String,

    pub sweep_in_progress: bool,
    pub last_sweep_at: Option<u64>,
    pub sweep_count: u64,

    pub host_ips: Vec<String>,
    pub arp_entries_count: usize,

    pub devices: HashMap<String, DiscoveredDevice>,
    pub mdns_services: HashMap<String, MdnsServiceEntry>,
    pub ptp_clocks: HashMap<String, PtpClockEntry>,
    pub sap_sessions: HashMap<String, SapSessionEntry>,
    /// Hosts that answered Plugin-PING's echo, keyed by address.
    pub ping_hosts: HashMap<String, PingHostEntry>,
    /// ── SERIAL INSTRUMENTS, READ OFF THE BUS (`visa_bus.rs`), keyed by topic.
    /// Their own map because `devices` is the sweep's, overwritten whole at
    /// the end of every pass — a row put there would last one pass.
    pub serial_instruments: HashMap<String, DiscoveredDevice>,
    /// ── THE SERIAL WIRE: this machine's own ports and USB bus, read out of
    /// sysfs by `serial.rs`. Keyed by `serial_port_key` / `UsbDevice::key`.
    pub serial_ports: BTreeMap<String, SerialPortEntry>,
    pub usb_devices: BTreeMap<String, UsbDeviceEntry>,
    pub serial_scans: u64,
    pub serial_last_scan: Option<u64>,
    /// ── MIDI PORTS, READ OFF THE BUS (`midi_bus.rs`), keyed `{Input|Output}/Dev{n}`
    /// — Plugin-MIDI's attribute topics, one leaf at a time.
    pub midi_ports: BTreeMap<String, MidiPortEntry>,
    /// Plugin-MIDI's presence documents, keyed by topic. They outlive the port.
    pub midi_presence: BTreeMap<String, serde_json::Value>,
    /// ── RAVENNA STREAMS, READ OFF THE BUS (`ravenna_bus.rs`), keyed `{host}/{stream}`.
    /// Unretained and restated every 30 s: `last_seen` is the liveness.
    pub ravenna_streams: BTreeMap<String, RavennaStreamEntry>,
    /// Host segment → its presence topic.
    pub ravenna_host_presence: BTreeMap<String, String>,
    /// Plugin-RAVENNA's presence documents, keyed by topic.
    pub ravenna_presence: BTreeMap<String, serde_json::Value>,
    /// ── CLOCKS PLUGIN-PTP HEARD (`ptp_bus.rs`), keyed by topic segment: its
    /// leaves as last said, plus when the engine last heard any of them.
    pub ptp_plugin_clocks: BTreeMap<String, (BTreeMap<String, String>, u64)>,
    /// ── EVERY PLUGIN'S DEVICE TREE, as the bus said it (`capture.rs`). The
    /// capture points are derived from this on every request — nothing about
    /// them is stored or hand-built.
    pub capture_tree: BTreeMap<String, crate::capture::Leaf>,
    /// A person's "check this point now": point id → (alive, when, how).
    pub capture_checks: HashMap<String, (bool, u64, String)>,
    pub plugins: Vec<PluginStatusSnapshot>,

    pub events: Vec<DiscoveryEventEntry>,
    pub next_event_id: u64,

    /// Rolling list of the most recent deaths, newest first.
    pub deaths: Vec<DeathRecord>,
    pub deaths_total: u64,

    /// ── DANTE, AS THE CONTROLLER DESCRIBES IT ON THE BUS. Keyed by the topic
    /// segment (`sanitize_segment(name)`), because a zero-length clear names
    /// the device by its topic and by nothing else.
    pub dante_devices: HashMap<String, DanteDeviceEntry>,
    /// The last `Routing` matrix, verbatim.
    pub dante_routing: Vec<DanteRoute>,
    /// When `Routing` was last heard; `None` means never (or cleared), and the
    /// matrix is then read off the device snapshots instead.
    pub dante_routing_at: Option<u64>,
    /// The controller's recent events, newest first, capped.
    pub dante_events: Vec<serde_json::Value>,
    /// What the engine last published under `dante::FLOW_TOPIC_ROOT`, topic →
    /// payload, so a flow goes out only when it changed and one that vanished
    /// is erased exactly once. See `dante_flow_publications`.
    pub dante_published_flows: BTreeMap<String, String>,
    /// The last `dante::FLOWS_SUMMARY_TOPIC` payload published.
    pub dante_published_flow_summary: Option<String>,

    /// Address → MAC, complete ARP entries only, as of the last sweep. What
    /// the roster asks "who is at this address now". Written by
    /// `observe_arp`; tests set it directly.
    pub arp_macs: HashMap<String, String>,
    /// Address → (MAC, since when it has held it). `since` is 0 for the MAC
    /// first seen there (no idea how long), and the engine clock when the
    /// address CHANGED hands — evidence heard before that is somebody else's.
    pub arp_history: HashMap<String, (String, u64)>,

    /// ── "SWEEP NETWORK NOW" REVOKES ALL TRUST. Evidence last heard before
    /// this moment proves nothing: not online, address last-known, until it
    /// is heard again. 0 = never revoked. See `revoke_trust`.
    pub trust_epoch: u64,
    /// Set by `revoke_trust`, taken by the circling loop, which revokes the
    /// scanner's own records before the sweep and asks the VISA hunter to
    /// rescan.
    pub revoke_pending: bool,
}

impl DiscoveryState {
    pub fn new(
        http_port: u16,
        broker_host: String,
        broker_port: u16,
        circling_interval_secs: u64,
        inactivity_timeout_secs: u64,
        presence_ttl_secs: u64,
        compose_file: String,
    ) -> Self {
        let mut state = Self {
            started_at: now_secs(),
            http_port,
            broker_host,
            broker_port,
            circling_interval_secs,
            inactivity_timeout_secs,
            presence_ttl_secs,
            compose_file,
            sweep_in_progress: false,
            last_sweep_at: None,
            sweep_count: 0,
            host_ips: Vec::new(),
            arp_entries_count: 0,
            devices: HashMap::new(),
            mdns_services: HashMap::new(),
            ptp_clocks: HashMap::new(),
            sap_sessions: HashMap::new(),
            ping_hosts: HashMap::new(),
            serial_instruments: HashMap::new(),
            serial_ports: BTreeMap::new(),
            usb_devices: BTreeMap::new(),
            serial_scans: 0,
            serial_last_scan: None,
            midi_ports: BTreeMap::new(),
            midi_presence: BTreeMap::new(),
            ravenna_streams: BTreeMap::new(),
            ravenna_host_presence: BTreeMap::new(),
            ravenna_presence: BTreeMap::new(),
            ptp_plugin_clocks: BTreeMap::new(),
            capture_tree: BTreeMap::new(),
            capture_checks: HashMap::new(),
            plugins: Vec::new(),
            events: Vec::new(),
            next_event_id: 1,
            deaths: Vec::new(),
            deaths_total: 0,
            dante_devices: HashMap::new(),
            dante_routing: Vec::new(),
            dante_routing_at: None,
            dante_events: Vec::new(),
            dante_published_flows: BTreeMap::new(),
            dante_published_flow_summary: None,
            arp_macs: HashMap::new(),
            arp_history: HashMap::new(),
            trust_epoch: 0,
            revoke_pending: false,
        };
        state.update_network_info();
        state.add_event(
            "engine",
            "system",
            "Discovery Engine initialized",
            serde_json::json!({
                "http_port": http_port,
                "circling_interval_secs": circling_interval_secs,
                "presence_ttl_secs": presence_ttl_secs,
            }),
        );
        state
    }

    pub fn update_network_info(&mut self) {
        self.host_ips = list_host_ips().into_iter().map(|ip| ip.to_string()).collect();
        self.arp_entries_count = parse_arp_table().len();
        self.observe_arp(read_arp_macs(), now_secs());
    }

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
    fn trusted_liveness<T: Serialize>(&self, entry: &T, last_seen: u64, ttl: u64, now: u64) -> serde_json::Value {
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

    /// Take a fresh ARP reading. An address whose MAC CHANGED is stamped with
    /// `now`; an address missing from the table keeps its history (an entry
    /// expiring is not a new box).
    pub fn observe_arp(&mut self, macs: HashMap<String, String>, now: u64) {
        for (ip, mac) in &macs {
            match self.arp_history.get(ip) {
                Some((old, _)) if old == mac => {}
                Some(_) => {
                    self.arp_history.insert(ip.clone(), (mac.clone(), now));
                }
                None => {
                    self.arp_history.insert(ip.clone(), (mac.clone(), 0));
                }
            }
        }
        self.arp_macs = macs;
    }

    pub fn record_ptp(&mut self, ptp: &PtpDiscovered) -> PtpUpdate {
        let now = now_secs();
        let key = format!("{}:{}", ptp.clock_identity, ptp.domain);
        let is_new = !self.ptp_clocks.contains_key(&key);
        let entry = self.ptp_clocks.entry(key).or_insert_with(|| PtpClockEntry {
            clock_identity: ptp.clock_identity.clone(),
            domain: ptp.domain,
            message_type: ptp.message_type.clone(),
            messages: BTreeMap::new(),
            role: "unknown".to_string(),
            two_step: false,
            last_announced: 0,
            version: ptp.version,
            source_ip: ptp.source_ip.clone(),
            port: ptp.port,
            sequence_id: ptp.sequence_id,
            first_seen: now,
            last_seen: now,
            detail: PtpClockDetail::default(),
        });
        entry.last_seen = now;
        entry.message_type = ptp.message_type.clone();
        entry.sequence_id = ptp.sequence_id;
        // THE TALLY IS THE RECORD; the role is read back off it every time, so
        // a clock that starts syncing is promoted on the packet that proves it
        // rather than whenever something remembers to re-evaluate.
        *entry.messages.entry(ptp.message_type.clone()).or_insert(0) += 1;
        if ptp.message_type == "Follow_Up" {
            entry.two_step = true;
        }
        // ── THE FULL READ, on the 1st, 101st, 201st… packet of each type.
        let nth = entry.messages.get(&ptp.message_type).copied().unwrap_or(0);
        if nth % 100 == 1 && !ptp.raw.is_empty() {
            let pd = crate::ptp::parse_detail(&ptp.raw, ptp.version);
            let d = &mut entry.detail;
            d.checks += 1;
            d.checked_at = now;
            d.transport_specific = pd.transport_specific;
            d.minor_version = pd.minor_version;
            if pd.subdomain.is_some() {
                d.subdomain = pd.subdomain.clone();
            }
            if matches!(ptp.message_type.as_str(), "Sync" | "Follow_Up") {
                d.two_step |= pd.two_step || ptp.message_type == "Follow_Up";
            }
            if ptp.message_type == "Sync" && pd.log_interval.is_some() {
                d.sync_log_interval = pd.log_interval;
            }
            if let Some(a) = pd.announce {
                d.announce_log_interval = pd.log_interval;
                d.ptp_timescale = pd.ptp_timescale;
                d.utc_offset_valid = pd.utc_offset_valid;
                d.announce = Some(a);
            }
            if let Some(g) = pd.v1_grandmaster {
                d.sync_log_interval = Some(g.sync_interval);
                d.v1_grandmaster = Some(g);
            }
            if let Some((seconds, nanoseconds)) = pd.timestamp {
                // A Follow_Up is the precise one; a coarser source does not
                // replace it.
                let better = d.time.as_ref().map(|t| t.from != "Follow_Up" || ptp.message_type == "Follow_Up").unwrap_or(true);
                if better {
                    let ms = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|x| x.as_millis() as u64)
                        .unwrap_or(0);
                    d.time = Some(PtpTime { seconds, nanoseconds, received_at_ms: ms, from: ptp.message_type.clone() });
                }
            }
        }
        {
            let seen = |k: &str| entry.messages.get(k).copied().unwrap_or(0) > 0;
            let (e2e, p2p) = (seen("Delay_Req") || seen("Delay_Resp"), seen("Pdelay_Req") || seen("Pdelay_Resp"));
            let d = &mut entry.detail;
            d.version_label = match (ptp.version, d.minor_version) {
                (1, _) => "PTPv1 · IEEE 1588-2002".to_string(),
                (_, 1) => "PTPv2.1 · IEEE 1588-2019".to_string(),
                _ => "PTPv2 · IEEE 1588-2008".to_string(),
            };
            d.transport = "UDP/IPv4 · 319/320".to_string();
            d.delay_mechanism = if p2p { "P2P" } else if e2e { "E2E" } else { "" }.to_string();
            d.aes67_compatible = (ptp.version == 2 && d.transport_specific == 0).then(|| {
                d.sync_log_interval.is_none_or(|v| (-4..=1).contains(&v))
                    && d.announce_log_interval.is_none_or(|v| (0..=4).contains(&v))
            });
            d.profile = ptp_profile(ptp.version, ptp.domain, d);
        }
        let was = std::mem::replace(&mut entry.role, ptp_role(&entry.messages).to_string());
        let role_changed = !is_new && was != entry.role;
        let presence_due =
            now.saturating_sub(entry.last_announced) >= PTP_PRESENCE_REFRESH_SECS;
        if presence_due {
            entry.last_announced = now;
        }
        PtpUpdate { is_new, role_changed, presence_due }
    }

    pub fn record_sap(&mut self, sap: &SapDiscovered) {
        let now = now_secs();
        let key = format!("{}:{}", sap.source_ip, sap.session_name);
        let preview = sap.payload.lines().take(5).collect::<Vec<&str>>().join("\n");
        let entry = self.sap_sessions.entry(key).or_insert_with(|| SapSessionEntry {
            session_name: sap.session_name.clone(),
            source_ip: sap.source_ip.clone(),
            payload_preview: preview,
            first_seen: now,
            last_seen: now,
        });
        entry.last_seen = now;
    }

    pub fn record_visa_bus(&mut self, msg: crate::visa_bus::VisaBusMsg) {
        match msg {
            crate::visa_bus::VisaBusMsg::Seen(topic, dev) => {
                self.serial_instruments.insert(topic, dev);
            }
            crate::visa_bus::VisaBusMsg::Gone(topic) => {
                self.serial_instruments.remove(&topic);
            }
        }
    }

    pub fn record_midi_bus(&mut self, msg: crate::midi_bus::MidiBusMsg) {
        use crate::midi_bus::MidiBusMsg;
        let now = now_secs();
        match msg {
            // An empty `name` is Plugin-MIDI retracting the port at that index.
            MidiBusMsg::Leaf { key, leaf, value } if leaf == "name" && value.is_empty() => {
                if let Some(gone) = self.midi_ports.remove(&key) {
                    self.add_event("midi", "midi", &format!("MIDI port gone: {}", gone.name),
                        serde_json::json!({"action": "midi_port_gone", "port": gone.name, "direction": gone.direction}));
                }
            }
            MidiBusMsg::Leaf { key, leaf, value } => {
                let direction = if key.starts_with("Input/") { "input" } else { "output" };
                let entry = self.midi_ports.entry(key.clone()).or_insert_with(|| MidiPortEntry {
                    key,
                    direction: direction.to_string(),
                    name: String::new(),
                    presence_topic: String::new(),
                    first_seen: now,
                    last_seen: now,
                });
                entry.last_seen = now;
                match leaf.as_str() {
                    "name" if entry.name != value => {
                        let was_new = entry.name.is_empty();
                        entry.name = value.clone();
                        if was_new {
                            let dir = entry.direction.clone();
                            self.add_event("midi", "midi", &format!("MIDI {dir} port: {value}"),
                                serde_json::json!({"action": "midi_port_seen", "port": value, "direction": dir}));
                        }
                    }
                    "type" if matches!(value.as_str(), "input" | "output") => entry.direction = value,
                    "presence_topic" => entry.presence_topic = value,
                    _ => {}
                }
            }
            MidiBusMsg::Presence { topic, doc: Some(doc) } => {
                self.midi_presence.insert(topic, doc);
            }
            MidiBusMsg::Presence { topic, doc: None } => {
                self.midi_presence.remove(&topic);
            }
        }
    }

    /// True while Plugin-MIDI describes a port that is not the kernel's
    /// loopback — what keeps its idle timer honest (a touch, never a launch).
    pub fn midi_hardware_present(&self) -> bool {
        self.midi_ports.values().any(|p| !p.name.is_empty() && !crate::midi_bus::is_through(&p.name))
    }

    /// The MIDI tab: the ports Plugin-MIDI has attached, inputs first, each
    /// with its presence document; then the presence documents no current port
    /// claims — ports that were here and left.
    pub fn midi_json(&self) -> serde_json::Value {
        let mut ports: Vec<&MidiPortEntry> = self.midi_ports.values().filter(|p| !p.name.is_empty()).collect();
        ports.sort_by(|a, b| (a.direction != "input", &a.key).cmp(&(b.direction != "input", &b.key)));
        let claimed: std::collections::HashSet<&str> = ports.iter().map(|p| p.presence_topic.as_str()).collect();
        let ports_json: Vec<serde_json::Value> = ports
            .iter()
            .map(|p| {
                serde_json::json!({
                    "key": p.key,
                    "direction": p.direction,
                    "name": p.name,
                    "through": crate::midi_bus::is_through(&p.name),
                    "presence_topic": p.presence_topic,
                    "presence": self.midi_presence.get(&p.presence_topic),
                    "first_seen": p.first_seen,
                    "last_seen": p.last_seen,
                })
            })
            .collect();
        let departed: Vec<serde_json::Value> = self
            .midi_presence
            .iter()
            .filter(|(t, _)| !claimed.contains(t.as_str()))
            .map(|(t, doc)| serde_json::json!({"topic": t, "presence": doc}))
            .collect();
        serde_json::json!({ "ports": ports_json, "departed": departed })
    }

    pub fn record_ravenna_bus(&mut self, msg: crate::ravenna_bus::RavennaBusMsg) {
        use crate::ravenna_bus::RavennaBusMsg;
        let now = now_secs();
        match msg {
            RavennaBusMsg::Field { host, stream, key, value } => {
                let id = format!("{host}/{stream}");
                if !self.ravenna_streams.contains_key(&id) {
                    self.add_event("ravenna", "ravenna", &format!("RAVENNA stream: {stream} on {host}"),
                        serde_json::json!({"action": "ravenna_stream_seen", "host": host, "stream": stream}));
                }
                let entry = self.ravenna_streams.entry(id).or_insert_with(|| RavennaStreamEntry {
                    host,
                    stream,
                    fields: BTreeMap::new(),
                    first_seen: now,
                    last_seen: now,
                });
                entry.last_seen = now;
                entry.fields.insert(key, value);
            }
            RavennaBusMsg::HostPresence { host, topic } if topic.is_empty() => {
                self.ravenna_host_presence.remove(&host);
            }
            RavennaBusMsg::HostPresence { host, topic } => {
                self.ravenna_host_presence.insert(host, topic);
            }
            RavennaBusMsg::Presence { topic, doc: Some(doc) } => {
                self.ravenna_presence.insert(topic, doc);
            }
            RavennaBusMsg::Presence { topic, doc: None } => {
                self.ravenna_presence.remove(&topic);
            }
        }
        // A stream unsaid for ten TTLs is not coming back as the same row.
        self.ravenna_streams
            .retain(|_, s| now.saturating_sub(s.last_seen) <= crate::ravenna_bus::STREAM_TTL_SECS * 10);
    }

    /// Streams restated inside the TTL — what the tab and the badge call live,
    /// and what keeps Plugin-RAVENNA's idle timer honest.
    pub fn ravenna_live_streams(&self, now: u64) -> usize {
        self.ravenna_streams
            .values()
            .filter(|s| now.saturating_sub(s.last_seen) <= crate::ravenna_bus::STREAM_TTL_SECS)
            .count()
    }

    /// The capture-point view: devices and points derived from the bus copy,
    /// Plugin-PING's reachability, and any check a person asked for since.
    pub fn capture_view(&self) -> crate::capture::View {
        let now = now_secs();
        let pinged = |ip: &str| {
            self.ping_hosts.get(ip).map(|e| now.saturating_sub(e.last_seen) <= PING_TTL_SECS)
        };
        let mut v = crate::capture::derive(&self.capture_tree, now, &pinged);
        for p in v.points.iter_mut() {
            if let Some((alive, at, how)) = self.capture_checks.get(&p.id) {
                // A check newer than anything the bus said wins.
                if p.last_live.is_none_or(|l| *at >= l) {
                    p.status = if *alive { "online" } else { "offline" }.to_string();
                    p.verdict = how.clone();
                }
            }
        }
        v
    }

    /// The discovery sweep, as the capture-point panel draws it — the ENGINE's
    /// sweep: its count, when it last finished and next runs, and what the
    /// derived points add up to. The shape `SweepStatus.jsx` reads.
    pub fn sweep_status_json(&self) -> serde_json::Value {
        let now = now_secs();
        let v = self.capture_view();
        let count = |s: &str| v.points.iter().filter(|p| p.status == s).count();
        let boxes: std::collections::BTreeSet<&str> =
            v.devices.iter().filter_map(|d| d.address.as_deref()).collect();
        // Of those addresses, the ones Plugin-PING has heard answer inside its TTL.
        let checked = boxes
            .iter()
            .filter(|ip| self.ping_hosts.get(**ip).is_some_and(|e| now.saturating_sub(e.last_seen) <= PING_TTL_SECS))
            .count();
        let next_at = self.last_sweep_at.map(|t| t + self.circling_interval_secs);
        serde_json::json!({
            "by": "apk-discovery-engine",
            "state": if self.sweep_in_progress { "validating" } else if self.sweep_count == 0 { "starting" } else { "idle" },
            "sweep": self.sweep_count,
            "interval_s": self.circling_interval_secs,
            "finished_at": self.last_sweep_at,
            "next_at": next_at,
            "devices": v.devices.len(),
            "points": v.points.len(),
            "online": count("online"),
            "offline": count("offline"),
            "unasked": count("unknown") + count("stale"),
            "boxes": boxes.len(),
            "checked": checked,
            "categories": v.categories.len(),
            "topics": v.topics,
            "changed": [],
            "note": "",
            "now": now,
        })
    }

    pub fn record_ptp_bus(&mut self, leaf: crate::ptp_bus::PtpLeaf) {
        let now = now_secs();
        let entry = self.ptp_plugin_clocks.entry(leaf.seg).or_insert_with(|| (BTreeMap::new(), now));
        entry.1 = now;
        if leaf.value.is_empty() {
            entry.0.remove(&leaf.leaf);
        } else {
            entry.0.insert(leaf.leaf, leaf.value);
        }
        self.ptp_plugin_clocks.retain(|_, (leaves, _)| leaves.contains_key("clock_id"));
    }

    /// Plugin-PTP's clocks in the shape the PTP table draws, minus any the
    /// engine's own UDP sniffer already has. Live while the plugin says
    /// `last_online = -1` (heard now), per `apkaudio_contracts::presence`.
    pub fn ptp_plugin_rows(&self) -> Vec<serde_json::Value> {
        let own: std::collections::HashSet<String> =
            self.ptp_clocks.values().map(|c| crate::ptp_bus::norm_identity(&c.clock_identity)).collect();
        self.ptp_plugin_clocks
            .values()
            .filter_map(|(l, last_seen)| {
                let id = l.get("clock_id")?;
                if own.contains(&crate::ptp_bus::norm_identity(id)) {
                    return None;
                }
                let messages = crate::ptp_bus::parse_messages(l.get("messages").map(String::as_str).unwrap_or(""));
                let alive = l.get("last_online").map(|v| v == "-1").unwrap_or(false);
                Some(serde_json::json!({
                    "clock_identity": id,
                    "domain": l.get("domain").and_then(|d| d.parse::<u8>().ok()).unwrap_or(0),
                    "role": ptp_role(&messages),
                    "messages": messages,
                    "source_ip": "L2 · Plugin-PTP",
                    "port": l.get("port").and_then(|p| p.parse::<u16>().ok()),
                    "last_seen": last_seen,
                    "alive": alive, "dying": false, "untrusted": false,
                    "expires_in_secs": 90u64.saturating_sub(now_secs().saturating_sub(*last_seen)),
                    "via": "Plugin-PTP (Layer 2 / gPTP)",
                    // Layer 2 with peer delay is gPTP's shape; the plugin does
                    // not publish the SDO byte, so this is read from transport.
                    "detail": {
                        "profile": "gPTP · IEEE 802.1AS",
                        "version_label": "PTPv2 · IEEE 1588-2008",
                        "transport": "Ethernet L2 · 0x88F7 (01:80:C2:00:00:0E)",
                        "delay_mechanism": if messages.contains_key("Pdelay_Req") || messages.contains_key("Pdelay_Resp") { "P2P" } else { "" },
                        "two_step": messages.contains_key("Follow_Up"),
                        "inferred_from": "Layer-2 transport (Plugin-PTP)",
                    },
                }))
            })
            .collect()
    }

    /// PTP clocks the streams NAME, read from each SDP's `a=ts-refclk`
    /// (`ptp=IEEE1588-2008:00-07-F5-FF-FE-42-06-A2:44`): a grandmaster and a
    /// domain per distinct pair, with the streams that follow it. Not heard —
    /// described. The PTP tab shows them apart from the clocks the sniffer
    /// heard, so a wire that carries no PTP to this host still says which
    /// clock the audio on it is locked to.
    pub fn sdp_clocks_json(&self, now: u64) -> Vec<serde_json::Value> {
        let ttl = crate::ravenna_bus::STREAM_TTL_SECS;
        let mut by: BTreeMap<(String, String, String), (Vec<String>, u64, bool)> = BTreeMap::new();
        for s in self.ravenna_streams.values() {
            let Some(refclk) = s.fields.get("refclk") else { continue };
            let Some(rest) = refclk.strip_prefix("ptp=") else { continue };
            let mut parts = rest.split(':');
            let version = parts.next().unwrap_or("").to_string();
            let identity = parts.next().unwrap_or("").to_string();
            let domain = parts.next().unwrap_or("").to_string();
            if identity.is_empty() {
                continue;
            }
            let e = by.entry((identity, domain, version)).or_insert((Vec::new(), 0, false));
            e.0.push(format!("{} / {}", s.host.replace("_local", ".local"), s.stream));
            e.1 = e.1.max(s.last_seen);
            e.2 |= now.saturating_sub(s.last_seen) <= ttl;
        }
        by.into_iter()
            .map(|((identity, domain, version), (streams, last_seen, live))| {
                serde_json::json!({
                    "clock_identity": identity, "domain": domain, "version": version,
                    "streams": streams, "last_seen": last_seen, "live": live,
                    "heard": self.ptp_clocks.values().map(|c| c.clock_identity.clone())
                        .chain(self.ptp_plugin_clocks.values().filter_map(|(l, _)| l.get("clock_id").cloned()))
                        .any(|c| crate::ptp_bus::norm_identity(&c) == crate::ptp_bus::norm_identity(&identity)),
                })
            })
            .collect()
    }

    /// AES67 sessions known from their SDP, fetched over RTSP by Plugin-RAVENNA
    /// — what SAP would have announced. Shown on the SAP tab apart from the
    /// announcements actually heard on 239.255.255.255:9875.
    pub fn sdp_sessions_json(&self, now: u64) -> Vec<serde_json::Value> {
        let ttl = crate::ravenna_bus::STREAM_TTL_SECS;
        self.ravenna_streams
            .values()
            .map(|s| {
                serde_json::json!({
                    "session": s.fields.get("stream").cloned().unwrap_or_else(|| s.stream.clone()),
                    "host": s.host.replace("_local", ".local"),
                    "format": s.fields.get("format"),
                    "destination": s.fields.get("destination"),
                    "rtp_port": s.fields.get("rtp_port"),
                    "clock": s.fields.get("clock_domain"),
                    "via": "RTSP (RAVENNA)",
                    "last_seen": s.last_seen,
                    "live": now.saturating_sub(s.last_seen) <= ttl,
                })
            })
            .collect()
    }

    /// The RAVENNA tab: every stream, live first, each with its host's presence.
    pub fn ravenna_json(&self, now: u64) -> serde_json::Value {
        let ttl = crate::ravenna_bus::STREAM_TTL_SECS;
        let mut streams: Vec<&RavennaStreamEntry> = self.ravenna_streams.values().collect();
        streams.sort_by_key(|s| (now.saturating_sub(s.last_seen) > ttl, s.host.clone(), s.stream.clone()));
        let rows: Vec<serde_json::Value> = streams
            .iter()
            .map(|s| {
                let presence = self
                    .ravenna_host_presence
                    .get(&s.host)
                    .and_then(|t| self.ravenna_presence.get(t));
                serde_json::json!({
                    "host": s.host,
                    "stream": s.stream,
                    "fields": s.fields,
                    "live": now.saturating_sub(s.last_seen) <= ttl,
                    "first_seen": s.first_seen,
                    "last_seen": s.last_seen,
                    "presence": presence,
                })
            })
            .collect();
        let devices: Vec<serde_json::Value> = self
            .ravenna_presence
            .iter()
            .map(|(t, doc)| serde_json::json!({"topic": t, "presence": doc}))
            .collect();
        serde_json::json!({ "streams": rows, "devices": devices, "ttl_secs": ttl })
    }

    pub fn record_ping(&mut self, host: PingSeen) {
        let now = now_secs();
        let entry = self.ping_hosts.entry(host.ip.clone()).or_insert_with(|| PingHostEntry {
            host: host.clone(),
            first_seen: now,
            last_seen: now,
        });
        // A different MAC at the address is a different box that took the
        // lease: its spell starts now.
        if entry.host.mac.is_some() && host.mac.is_some() && entry.host.mac != host.mac {
            entry.first_seen = now;
        }
        entry.host = host;
        entry.last_seen = now;
    }

    /// Fold one sysfs reading in. What is new is plugged; what is missing was
    /// UNPLUGGED — the kernel removed its node, so absence is proof and there
    /// is no TTL to wait out. The unplugged go to the graveyard like any death.
    pub fn record_serial(&mut self, scan: SerialScan) -> SerialChanges {
        self.record_serial_at(scan, now_secs())
    }

    pub fn record_serial_at(&mut self, scan: SerialScan, now: u64) -> SerialChanges {
        let mut changes = SerialChanges::default();
        let first_scan = self.serial_scans == 0;
        self.serial_scans += 1;
        self.serial_last_scan = Some(now);

        let mut seen_ports = std::collections::BTreeSet::new();
        for port in scan.ports {
            let key = serial_port_key(&port);
            seen_ports.insert(key.clone());
            match self.serial_ports.get_mut(&key) {
                Some(e) => {
                    e.port = port;
                    e.last_seen = now;
                }
                None => {
                    changes.plugged_ports.push(port.clone());
                    self.serial_ports.insert(key, SerialPortEntry { port, first_seen: now, last_seen: now });
                }
            }
        }
        let mut seen_usb = std::collections::BTreeSet::new();
        for dev in scan.usb {
            let key = dev.key.clone();
            seen_usb.insert(key.clone());
            match self.usb_devices.get_mut(&key) {
                Some(e) => {
                    e.device = dev;
                    e.last_seen = now;
                }
                None => {
                    changes.plugged_usb.push(dev.clone());
                    self.usb_devices.insert(key, UsbDeviceEntry { device: dev, first_seen: now, last_seen: now });
                }
            }
        }

        let gone_ports: Vec<String> = self.serial_ports.keys().filter(|k| !seen_ports.contains(*k)).cloned().collect();
        let gone_usb: Vec<String> = self.usb_devices.keys().filter(|k| !seen_usb.contains(*k)).cloned().collect();
        let ports_left = !self.serial_ports.is_empty() && gone_ports.len() < self.serial_ports.len();
        let iso = iso_now();
        for key in gone_ports {
            let e = self.serial_ports.remove(&key).unwrap();
            changes.deaths.push(DeathRecord {
                id: key.clone(),
                kind: "serial".to_string(),
                protocol: serial::SERVICE.to_string(),
                label: serial_label(&e.port),
                ip: "—".to_string(),
                first_seen: e.first_seen,
                last_seen: e.last_seen,
                died_at: now,
                iso_died: iso.clone(),
                silent_secs: 0,
                reason: "unplugged — its node left sysfs".to_string(),
                topics: vec![format!("APK.audio/Discovery/{}/{}", serial::SERVICE, topic_segment(&key))],
                orphaned_service: if ports_left { None } else { Some(serial::SERVICE.to_string()) },
            });
        }
        for key in gone_usb {
            let e = self.usb_devices.remove(&key).unwrap();
            let d = &e.device;
            changes.deaths.push(DeathRecord {
                id: key.clone(),
                kind: "usb".to_string(),
                protocol: "usb".to_string(),
                label: format!("{} (USB {}:{} at {})", usb_label(d), d.vendor_id, d.product_id, d.sysfs_id),
                ip: "—".to_string(),
                first_seen: e.first_seen,
                last_seen: e.last_seen,
                died_at: now,
                iso_died: iso.clone(),
                silent_secs: 0,
                reason: "unplugged — its node left sysfs".to_string(),
                topics: vec![format!("APK.audio/Discovery/usb/{}", topic_segment(&key))],
                orphaned_service: None,
            });
        }

        // THE FIRST SCAN IS AN INVENTORY, NOT A HOTPLUG STORM: one line for
        // what was already there, then one line per plug or unplug.
        if first_scan {
            let summary = format!(
                "Serial inventory: {} port(s) [{}], {} USB device(s)",
                self.serial_ports.len(),
                self.serial_ports.values().map(|e| e.port.name.as_str()).collect::<Vec<_>>().join(", "),
                self.usb_devices.values().filter(|e| !e.device.is_root_hub).count()
            );
            self.add_event("serial", serial::SERVICE, &summary, serde_json::json!({"action": "inventory"}));
        } else {
            for p in &changes.plugged_ports {
                self.add_event(
                    "serial",
                    serial::SERVICE,
                    &format!("Serial port appeared: {}", serial_label(p)),
                    serde_json::json!({"action": "plugged", "port": p.name, "by_id": p.by_id}),
                );
            }
            for d in &changes.plugged_usb {
                self.add_event(
                    "serial",
                    "usb",
                    &format!("USB plugged in: {} ({}:{} at {})", usb_label(d), d.vendor_id, d.product_id, d.sysfs_id),
                    serde_json::json!({"action": "plugged", "usb": d.key}),
                );
            }
        }
        for rec in &changes.deaths {
            self.deaths_total += 1;
            self.add_event(
                "death",
                &rec.protocol,
                &format!("UNPLUGGED: {}", rec.label),
                serde_json::json!({"action": "death", "kind": rec.kind, "id": rec.id,
                                   "orphaned_service": rec.orphaned_service}),
            );
            self.deaths.insert(0, rec.clone());
        }
        if self.deaths.len() > 50 {
            self.deaths.truncate(50);
        }
        changes
    }

    pub fn record_mdns(&mut self, mdns: &MdnsDiscovered) {
        let now = now_secs();
        let key = format!("{}:{}:{}", mdns.plugin_token, mdns.device_name, mdns.source_ip);
        let entry = self.mdns_services.entry(key).or_insert_with(|| MdnsServiceEntry {
            service_type: mdns.service_type.clone(),
            plugin_token: mdns.plugin_token.clone(),
            device_name: mdns.device_name.clone(),
            source_ip: mdns.source_ip.clone(),
            first_seen: now,
            last_seen: now,
        });
        entry.last_seen = now;
    }

    /// ── ONE MESSAGE FROM THE DANTE CONTROLLER.
    ///
    /// EVIDENCE IS A LIVE FORWARD, NEVER A REPLAY. On subscribe the broker
    /// replays every retained snapshot with the RETAIN flag set, including
    /// those of devices — and of a controller — that died while the engine was
    /// down. A replay may CREATE an entry (so the page is not empty for the
    /// minutes before the controller next speaks), stamped with the engine's
    /// clock so it gets one full `dante_ttl` to be confirmed; it never
    /// REFRESHES one. Anything no wire confirms in that window dies and is
    /// erased, which is how the ghosts of a dead controller leave the tree.
    ///
    /// A ZERO-LENGTH SNAPSHOT IS A RETIREMENT, NOT A DEATH: the controller
    /// clears the old name on a rename, and the engine's own erasure after a
    /// death echoes back the same way. Either way the entry simply goes.
    ///
    /// `online:false` IS A DEPARTURE. It is kept on the map until the next
    /// reap, which turns it into a death record — one path for every death.
    pub fn record_dante(&mut self, msg: DanteMsg) -> DanteOutcome {
        let now = now_secs();
        match msg {
            DanteMsg::Snapshot { segment, payload: None, .. } => {
                match self.dante_devices.remove(&segment) {
                    Some(gone) => {
                        self.add_event(
                            "dante",
                            "dante",
                            &format!("Dante device '{}' retired from the bus (snapshot cleared)", gone.name),
                            serde_json::json!({"device": gone.name, "action": "cleared"}),
                        );
                        DanteOutcome {
                            evidence: false,
                            announce: Some(serde_json::json!({
                                "protocol": "dante", "action": "dante_device_cleared", "device": gone.name,
                            })),
                        }
                    }
                    None => DanteOutcome::default(),
                }
            }

            DanteMsg::Snapshot { segment, payload: Some(v), retained } => {
                let mut entry = DanteDeviceEntry::from_snapshot(&segment, &v, now);
                let prev = self.dante_devices.get(&segment);
                let was_online = prev.map(|p| p.online);
                if let Some(p) = prev {
                    entry.first_seen = p.first_seen;
                    entry.last_seen = if retained { p.last_seen } else { now };
                    entry.left_reported_live = p.left_reported_live;
                }
                if entry.online {
                    entry.left_reported_live = false;
                } else if !retained {
                    entry.left_reported_live = true;
                }

                let addr = entry.primary_address().unwrap_or("-").to_string();
                let details = serde_json::json!({
                    "protocol": "dante",
                    "device": entry.name,
                    "manufacturer": entry.manufacturer,
                    "model": entry.model,
                    "address": addr,
                    "tx": entry.tx_count,
                    "rx": entry.rx_count,
                    "clock_role": entry.clock_role,
                    "online": entry.online,
                    "replayed": retained,
                });
                let (summary, action) = match (was_online, entry.online) {
                    (None, true) => (
                        format!(
                            "Dante device found: '{}' ({} {}) at {} — {} tx / {} rx, clock {}",
                            entry.name, entry.manufacturer, entry.model, addr,
                            entry.tx_count, entry.rx_count, entry.clock_role
                        ),
                        Some("dante_device_found"),
                    ),
                    (Some(true), false) | (None, false) => (
                        format!("Dante controller reports '{}' left ({})", entry.name, addr),
                        Some("dante_device_left"),
                    ),
                    (Some(false), true) => (
                        format!("Dante device '{}' is back ({})", entry.name, addr),
                        Some("dante_device_back"),
                    ),
                    _ => (String::new(), None),
                };
                let evidence = !retained && entry.online;
                self.dante_devices.insert(segment, entry);
                let announce = action.map(|a| {
                    self.add_event("dante", "dante", &summary, details.clone());
                    let mut d = details;
                    d["action"] = serde_json::json!(a);
                    d
                });
                DanteOutcome { evidence, announce }
            }

            DanteMsg::Routing { routes, retained } => {
                let before = dante::summarise(&self.dante_routing_view());
                match routes {
                    Some(r) => {
                        self.dante_routing = r;
                        self.dante_routing_at = Some(now);
                    }
                    None => {
                        self.dante_routing.clear();
                        self.dante_routing_at = None;
                    }
                }
                // Every receiver the matrix names is a device the controller
                // is talking to right now.
                if !retained {
                    let rx: Vec<String> = self.dante_routing.iter().map(|r| r.rx_device.clone()).collect();
                    for name in rx {
                        self.touch_dante(&name, now);
                    }
                }
                let after = dante::summarise(&self.dante_routing_view());
                if after != before {
                    self.add_event(
                        "dante",
                        "dante",
                        &format!(
                            "Dante routing: {} subscription(s) — {} connected, {} unresolved, {} failed",
                            after.total, after.connected, after.unresolved, after.failed
                        ),
                        serde_json::json!({"subscriptions": after, "replayed": retained}),
                    );
                }
                DanteOutcome { evidence: !retained && !self.dante_routing.is_empty(), announce: None }
            }

            DanteMsg::Event { event, retained } => {
                // The event stream is ephemeral by contract; a retained one is
                // a stale leftover and says nothing about now.
                if retained {
                    return DanteOutcome::default();
                }
                let kind = event.get("kind").and_then(|k| k.as_str()).unwrap_or("event").to_string();
                let device = event.get("device").and_then(|d| d.as_str()).unwrap_or("").to_string();
                let evidence = !device.is_empty() && self.touch_dante(&device, now);

                let mut stamped = event.clone();
                if let Some(obj) = stamped.as_object_mut() {
                    obj.insert("received_at".to_string(), serde_json::json!(now));
                }
                self.dante_events.insert(0, stamped);
                self.dante_events.truncate(50);

                if dante::event_is_news(&kind) {
                    let detail = event
                        .get("detail")
                        .and_then(|d| d.as_str())
                        .map(|d| format!(" — {d}"))
                        .unwrap_or_default();
                    let on = if device.is_empty() { String::new() } else { format!(" on '{device}'") };
                    self.add_event("dante", "dante", &format!("Dante {kind}{on}{detail}"), event);
                }
                DanteOutcome { evidence, announce: None }
            }
        }
    }

    /// Fresh bus evidence for one device, by name or topic segment. True when
    /// the device is known and online (the evidence counted).
    fn touch_dante(&mut self, name: &str, now: u64) -> bool {
        let key = self.dante_key_for(name);
        match key.and_then(|k| self.dante_devices.get_mut(&k)) {
            Some(e) if e.online => {
                e.last_seen = e.last_seen.max(now);
                true
            }
            _ => false,
        }
    }

    fn dante_key_for(&self, name: &str) -> Option<String> {
        let seg = apkaudio_contracts::topics::sanitize_segment(name);
        if self.dante_devices.contains_key(&seg) {
            return Some(seg);
        }
        self.dante_devices.iter().find(|(_, e)| e.name == name).map(|(k, _)| k.clone())
    }

    /// Silence past this and a Dante device is dead: three presence TTLs.
    ///
    /// LONGER THAN THE OTHER WIRES ON PURPOSE. The controller publishes a
    /// snapshot when something CHANGES, not on a clock, so a quiet, healthy
    /// device can go minutes without a word on the bus. Its freshness is not
    /// only the bus, though — see `dante_freshness` — and a Dante box is never
    /// quiet on PTP.
    pub fn dante_ttl(&self) -> u64 {
        self.presence_ttl().saturating_mul(3)
    }

    /// The last moment ANYTHING vouched for this Dante device: a live bus
    /// message about it, a `dante` mDNS announcement from its address or name,
    /// or a PTP packet from its address (every Dante device is a PTP clock,
    /// leader or follower, and talks on 319/320 constantly).
    ///
    /// THIS IS WHAT KEEPS THE LIVENESS LOOP HONEST. If the only evidence were
    /// the plugin's own snapshots, the plugin's liveness and its devices'
    /// liveness would be the same fact seen twice. The wires the engine hears
    /// itself are independent of the plugin, so a box that is really there
    /// stays alive whether or not the controller is up to say so.
    ///
    /// ⚠️ ONLY FROM ADDRESSES THAT ARE STILL ITS OWN. The controller's address
    /// list outlives a DHCP move; wire evidence from an address ARP now gives
    /// to another box is that box's, and a clock whose EUI-64 names another
    /// MAC is another clock.
    pub fn dante_freshness(&self, e: &DanteDeviceEntry) -> u64 {
        let mac = normalize_mac(&e.mac);
        let own = |ip: &str| e.addresses.iter().any(|a| a == ip) && !self.arp_contradicts(ip, mac.as_deref());
        let mut t = e.last_seen;
        for svc in self.mdns_services.values() {
            if svc.plugin_token == "dante" && (own(&svc.source_ip) || svc.device_name == e.name) {
                t = t.max(svc.last_seen);
            }
        }
        for clock in self.ptp_clocks.values() {
            if self.ptp_clock_is_dante(clock, e, mac.as_deref()) && !self.arp_contradicts(&clock.source_ip, mac.as_deref()) {
                t = t.max(clock.last_seen);
            }
        }
        t
    }

    /// Does supervised plugin `token` still have something live to serve?
    ///
    /// For every plugin that is "some mDNS service with its token". For
    /// `dante` it is also "a Dante device the controller says is online" — a
    /// running controller with devices under control is not orphaned because
    /// the engine's own mDNS sniffer missed an announcement.
    pub fn service_has_live_source(&self, token: &str) -> bool {
        self.mdns_services.values().any(|e| e.plugin_token == token)
            || (token == "dante" && self.dante_devices.values().any(|d| d.online))
            // The same veto for the plugins whose own output proves the source
            // is still there. mDNS says a steady RAVENNA node once; its record
            // lapsing executed Plugin-RAVENNA while both streams were live. A
            // CRASHED plugin stops restating, so the veto lapses with it — this
            // cannot keep a dead plugin alive, only a serving one.
            || (token == "ravenna" && self.ravenna_live_streams(now_secs()) > 0)
            // A USB keyboard is not on mDNS; an `_apple-midi` session ending
            // must not take the bridge serving it down.
            || (token == "midi" && self.midi_hardware_present())
    }

    /// The routing matrix: the controller's `Routing` topic when it has been
    /// heard, else every device snapshot's own receive routes.
    pub fn dante_routing_view(&self) -> Vec<DanteRoute> {
        if self.dante_routing_at.is_some() {
            return self.dante_routing.clone();
        }
        let mut routes: Vec<DanteRoute> =
            self.dante_devices.values().flat_map(|d| d.routes.iter().cloned()).collect();
        routes.sort_by(|a, b| a.rx_device.cmp(&b.rx_device).then(a.rx_channel.cmp(&b.rx_channel)));
        routes
    }

    /// Every Dante flow, reported and inferred, with the TX side's receivers
    /// joined from the routing matrix. Derived on demand from the device
    /// entries — never stored, so it cannot drift from them.
    pub fn dante_flows_view(&self) -> Vec<dante::DanteFlowEntry> {
        let routing = self.dante_routing_view();
        let mut flows: Vec<dante::DanteFlowEntry> =
            self.dante_devices.values().flat_map(|d| d.flows.iter().cloned()).collect();
        dante::join_destinations(&mut flows, &routing);
        flows.sort_by(|a, b| {
            a.device
                .to_lowercase()
                .cmp(&b.device.to_lowercase())
                .then(a.direction.cmp(&b.direction))
                .then(a.origin.cmp(&b.origin))
                .then(a.id.cmp(&b.id))
                .then(a.peer.cmp(&b.peer))
        });
        flows
    }

    /// The flow topics to publish now: `(topic, payload)`, an EMPTY payload
    /// being the retained erase. Diffs the current view against what was last
    /// published and records the new state, so calling it after every Dante
    /// message and every reap publishes only what changed. A flow whose
    /// device died was already erased by the death (it is in `owned_topics`)
    /// and was forgotten there, so it is not erased twice.
    pub fn dante_flow_publications(&mut self) -> Vec<(String, Vec<u8>)> {
        let flows = self.dante_flows_view();
        let mut out: Vec<(String, Vec<u8>)> = Vec::new();
        let mut want: BTreeMap<String, String> = BTreeMap::new();
        for f in &flows {
            want.insert(f.topic(), serde_json::to_string(f).unwrap_or_default());
        }
        for topic in self.dante_published_flows.keys() {
            if !want.contains_key(topic) {
                out.push((topic.clone(), Vec::new()));
            }
        }
        for (topic, payload) in &want {
            if self.dante_published_flows.get(topic) != Some(payload) {
                out.push((topic.clone(), payload.clone().into_bytes()));
            }
        }
        self.dante_published_flows = want;

        let summary = serde_json::Value::Array(flows.iter().map(|f| f.summary_json()).collect()).to_string();
        if self.dante_published_flow_summary.as_deref() != Some(summary.as_str()) {
            out.push((dante::FLOWS_SUMMARY_TOPIC.to_string(), summary.clone().into_bytes()));
            self.dante_published_flow_summary = Some(summary);
        }
        out
    }

    /// `/api/dante` and the `dante` key of `/api/status`.
    pub fn dante_json(&self, now: u64) -> serde_json::Value {
        let ttl = self.dante_ttl();
        let mut list: Vec<&DanteDeviceEntry> = self.dante_devices.values().collect();
        list.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        let flows = self.dante_flows_view();
        let devices: Vec<serde_json::Value> = list
            .iter()
            .map(|e| {
                let fresh = self.dante_freshness(e);
                let mut v = self.trusted_liveness(*e, fresh, ttl, now);
                if let Some(obj) = v.as_object_mut() {
                    obj.insert("effective_last_seen".to_string(), serde_json::json!(fresh));
                    // The device's flows WITH the routing joined, in place of
                    // the entry's own (whose TX receivers are not filled in).
                    let own: Vec<&dante::DanteFlowEntry> =
                        flows.iter().filter(|f| f.device_segment == e.segment).collect();
                    obj.insert("flow_count".to_string(), serde_json::json!(own.len()));
                    obj.insert(
                        "inferred_flow_count".to_string(),
                        serde_json::json!(own.iter().filter(|f| f.origin == dante::ORIGIN_INFERRED).count()),
                    );
                    obj.insert("flows".to_string(), serde_json::json!(own));
                    // WHERE IT IS HEARD NOW, not the first remembered address.
                    let at = self.dante_current_address(e, now);
                    obj.insert("address".to_string(), serde_json::json!(at.as_ref().map(|(a, _)| a)));
                    obj.insert(
                        "address_current".to_string(),
                        serde_json::json!(at.as_ref().is_some_and(|(_, current)| *current)),
                    );
                    // Online on the controller's word AND inside the TTL.
                    obj.insert(
                        "alive".to_string(),
                        serde_json::json!(e.online && now.saturating_sub(fresh) <= ttl && self.trusted(fresh)),
                    );
                }
                v
            })
            .collect();
        let routing = self.dante_routing_view();
        let tx_devices: Vec<serde_json::Value> = list
            .iter()
            .filter(|e| e.tx_count > 0 || !e.tx_channels.is_empty())
            .map(|e| {
                serde_json::json!({
                    "device": e.name,
                    "tx_count": e.tx_count,
                    "channels": e.tx_channels.iter().map(|c| &c.name).collect::<Vec<_>>(),
                })
            })
            .collect();
        let controller = self.plugins.iter().find(|p| p.service_name == "dante");
        serde_json::json!({
            "controller": {
                "service": "dante",
                "container": "Plugin-DANTE",
                "package": "apkaudio-dante",
                "active": controller.map(|p| p.is_active).unwrap_or(false),
                "docker_status": controller.map(|p| p.docker_status.clone()),
            },
            "ttl_secs": ttl,
            "topics": dante::SUBSCRIPTIONS,
            "devices": devices,
            "routing_source": if self.dante_routing_at.is_some() {
                "routing_topic"
            } else if routing.is_empty() {
                "none"
            } else {
                "device_snapshots"
            },
            "routing_at": self.dante_routing_at,
            "routing": routing,
            "summary": dante::summarise(&routing),
            "tx_devices": tx_devices,
            "flow_topics": dante::FLOW_TOPIC_ROOT,
            "flows_summary_topic": dante::FLOWS_SUMMARY_TOPIC,
            "flows": flows,
            "events": self.dante_events,
        })
    }

    /// The address a MAC holds in the ARP table now. Lowest first, so a box
    /// with two addresses on one NIC is filed the same way every time.
    pub fn address_of_mac(&self, mac: &str) -> Option<String> {
        self.arp_macs.iter().filter(|(_, m)| m.as_str() == mac).map(|(ip, _)| ip.clone()).min()
    }

    /// Does ARP give this address to a box OTHER than `mac` right now?
    fn arp_contradicts(&self, address: &str, mac: Option<&str>) -> bool {
        matches!((mac, self.arp_macs.get(address)), (Some(m), Some(n)) if m != n)
    }

    /// ── WHERE ONE PIECE OF EVIDENCE BELONGS, by the box at its address NOW.
    ///
    /// Evidence that names its own MAC (an instrument stamped at verification,
    /// a PTP clock's EUI-64, the Dante controller's `mac`) is filed under that
    /// MAC. If ARP puts a DIFFERENT box at the address it was heard on — or
    /// puts its own MAC somewhere else — it is STALE: it is not attached to
    /// the box that holds that address now, it does not make anything online,
    /// and its row shows where its MAC is now (or the old address, last-known).
    /// Evidence with no MAC belongs to whoever ARP says holds the address,
    /// unless that box only arrived AFTER the evidence was heard — then it is
    /// stale and dropped.
    fn place(&self, address: &str, evidence_mac: Option<&str>, heard_at: u64, fixed_key: Option<&str>) -> Option<Placement> {
        let address = address.trim();
        if address.is_empty() {
            return None;
        }
        let arp_now = self.arp_macs.get(address).cloned();
        let (mac, address, current, stale) = match evidence_mac.and_then(normalize_mac) {
            Some(m) => {
                let elsewhere = self.address_of_mac(&m).filter(|a| a != address);
                let contradicted = match &arp_now {
                    Some(n) => *n != m,
                    None => elsewhere.is_some(),
                };
                match (contradicted, elsewhere) {
                    (false, _) => (Some(m), address.to_string(), true, false),
                    (true, Some(y)) => (Some(m), y, true, true),
                    (true, None) => (Some(m), address.to_string(), false, true),
                }
            }
            None => {
                let arrived_after = self.arp_history.get(address).is_some_and(|(_, since)| *since > heard_at);
                (arp_now, address.to_string(), true, arrived_after)
            }
        };
        let key = match (fixed_key, &mac) {
            (Some(k), _) => format!("res:{k}"),
            (None, Some(m)) => format!("mac:{m}"),
            (None, None) => format!("addr:{address}"),
        };
        Some(Placement { key, address, mac, current, stale })
    }

    /// ── WHERE A DANTE DEVICE IS NOW, and whether that is verified.
    ///
    /// ⚠️ NOT THE FIRST OF THE CONTROLLER'S `addresses`. That list is memory:
    /// on this bench it still read `[.152, .164]` after DHCP had moved the
    /// Metro16 to .164 and given .152 to a 33210A — and the roster filed the
    /// Dante box, its PTP clocks and its `_netaudio` services under the
    /// function generator. In order of evidence:
    ///   1. the address ARP holds its MAC at now;
    ///   2. the address it is being HEARD on now — the freshest `dante` mDNS
    ///      announcement or PTP packet (its own EUI-64) inside
    ///      VERIFIED_TTL_SECS, from an address ARP does not give to another box;
    ///   3. otherwise the controller's list, minus contradicted addresses, as
    ///      LAST-KNOWN (`false`) — a hint, not a location.
    pub fn dante_current_address(&self, e: &DanteDeviceEntry, now: u64) -> Option<(String, bool)> {
        let mac = normalize_mac(&e.mac);
        if let Some(a) = mac.as_deref().and_then(|m| self.address_of_mac(m)) {
            return Some((a, true));
        }
        let ok = |ip: &str| !self.arp_contradicts(ip, mac.as_deref());
        let mut best: Option<(u64, String)> = None;
        let mut offer = |t: u64, ip: &str| {
            if best.as_ref().map_or(true, |(bt, _)| t > *bt) {
                best = Some((t, ip.to_string()));
            }
        };
        for svc in self.mdns_services.values() {
            if svc.plugin_token == "dante"
                && (svc.device_name == e.name || e.addresses.contains(&svc.source_ip))
                && ok(&svc.source_ip)
            {
                offer(svc.last_seen, &svc.source_ip);
            }
        }
        for clock in self.ptp_clocks.values() {
            if self.ptp_clock_is_dante(clock, e, mac.as_deref()) && ok(&clock.source_ip) {
                offer(clock.last_seen, &clock.source_ip);
            }
        }
        if let Some((t, ip)) = best {
            if now.saturating_sub(t) <= VERIFIED_TTL_SECS && self.trusted(t) {
                return Some((ip, true));
            }
        }
        let remembered: Vec<&String> = e.addresses.iter().filter(|a| ok(a)).collect();
        remembered
            .iter()
            .find(|a| a.parse::<std::net::Ipv4Addr>().is_ok())
            .or_else(|| remembered.first())
            .map(|a| (a.to_string(), false))
    }

    /// A PTP clock speaks for this Dante device when its EUI-64 carries the
    /// device's MAC, or — when either MAC is unknown — when it is heard from
    /// one of the device's addresses.
    fn ptp_clock_is_dante(&self, clock: &PtpClockEntry, e: &DanteDeviceEntry, mac: Option<&str>) -> bool {
        match (eui64_to_mac(&clock.clock_identity), mac) {
            (Some(c), Some(m)) => c == m,
            _ => e.addresses.contains(&clock.source_ip),
        }
    }

    /// ── THE BENCH AS DEVICES, folded from the four observation maps.
    ///
    /// DERIVED, NEVER STORED. The listeners keep writing to `mdns_services`,
    /// `ptp_clocks`, `sap_sessions` and `devices` exactly as before — those are
    /// four honest records of four wires, and each is the right shape for the
    /// thing that writes it. This reads them as what a person actually has in
    /// front of them: boxes, each doing some number of things. Computing it on
    /// demand rather than maintaining a fifth map is the whole safety of it —
    /// a stored roster is a cache of four sources that can disagree with them,
    /// and the disagreement would show up as a device that is gone from every
    /// wire and still on the page.
    ///
    /// ⚠️ KEYED ON THE BOX, NOT THE ADDRESS. Keying on the address merged
    /// whatever had ever used it: after DHCP gave the Metro16's old .152 to a
    /// 33210A, one row at .152 was named "Agilent 33210A" and carried the Dante
    /// box's PTP clocks and `_netaudio` services. Each piece of evidence is now
    /// resolved to the MAC at its address (see `place`) and rows are keyed by
    /// MAC, falling back to the address when ARP has nothing. `address` stays
    /// the address; `address_current` says whether it is verified now.
    ///
    /// `ttl` is the silence past which a passive service stops counting toward
    /// a device being online; pass `presence_ttl_secs`.
    pub fn roster(&self, now: u64, ttl: u64) -> Vec<BenchDevice> {
        let mut rows: BTreeMap<String, BenchDevice> = BTreeMap::new();

        // Put one service on the row its placement names. Stale evidence is
        // shown (flagged) on its OWN box's row, never anyone else's, and never
        // makes that row online.
        let attach = |rows: &mut BTreeMap<String, BenchDevice>, p: &Placement, mut svc: DeviceService, live: bool| -> String {
            let row = rows.entry(p.key.clone()).or_insert_with(|| BenchDevice {
                key: p.key.clone(),
                address: p.address.clone(),
                addresses: Vec::new(),
                vendor: None,
                hostname: None,
                name: p.address.clone(),
                mac: p.mac.clone(),
                address_current: p.current,
                identity: None,
                services: Vec::new(),
                first_seen: u64::MAX,
                last_seen: 0,
                is_online: false,
            });
            if p.current && !row.address_current {
                if row.name == row.address {
                    row.name = p.address.clone();
                }
                row.address = p.address.clone();
                row.address_current = true;
            }
            if row.mac.is_none() {
                row.mac = p.mac.clone();
            }
            svc.stale = p.stale;
            if live && !p.stale {
                row.is_online = true;
            }
            row.first_seen = row.first_seen.min(svc.first_seen);
            if !p.stale {
                row.last_seen = row.last_seen.max(svc.last_seen);
            }
            row.services.push(svc);
            p.key.clone()
        };
        let service = |wire: &str, kind: String, name: String, token: &str, heard: &str, first: u64, last: u64| DeviceService {
            wire: wire.to_string(),
            kind,
            name,
            plugin_token: token.to_string(),
            address: heard.trim().to_string(),
            first_seen: first,
            last_seen: last,
            stale: false,
        };

        // ── The probed instruments. These bring an IDENTITY as well as a
        // service: `*IDN?` is both "something is here" and "here is what it is".
        //
        // ⚠️ BUT A GPIB INSTRUMENT IS NOT A HOST. Everything on the E5810's bus
        //    shares 44.44.44.222, and keying on the address folded a 34401A
        //    and a 54641D into one row named after whichever came last. An
        //    instrument addressed THROUGH a gateway is its own row, keyed on
        //    its resource; the row still shows the gateway's address.
        //    A SERIAL INSTRUMENT IS NOT A HOST EITHER: its address is its port
        //    (`/dev/ttyUSB0`), which ARP has never heard of, and it is keyed on
        //    its resource the same way.
        for dev in self.devices.values().chain(self.serial_instruments.values()) {
            let fixed = (is_gateway_bus_resource(&dev.resource) || dev.resource.starts_with("ASRL"))
                .then_some(dev.resource.as_str());
            let mac = (!dev.mac.is_empty()).then_some(dev.mac.as_str());
            let Some(p) = self.place(&dev.ip, mac, dev.last_seen, fixed) else { continue };
            // An Unknown is named by where it sits on the bus — the one thing
            // known about it — so eight silent slots of a frame are eight rows
            // a reader can tell apart.
            let label = if dev.is_unidentified() {
                format!("Unknown @ {}", crate::scanner::gateway_device_name(&dev.resource).unwrap_or(&dev.resource))
            } else {
                format!("{} {}", dev.make, dev.model).trim().to_string()
            };
            let svc = service("visa", dev.resource.clone(), label.clone(), &dev.protocol, &dev.ip, dev.first_seen, dev.last_seen);
            let key = attach(&mut rows, &p, svc, self.device_trusted(dev, now));
            if !p.stale {
                // The instrument's own name wins over anything a passive wire
                // guessed: `*IDN?` is the device SAYING what it is.
                let row = rows.get_mut(&key).expect("just attached");
                row.name = label;
                row.identity = Some(dev.clone());
            }
        }

        // ── mDNS: the richest passive wire, and the only one that carries a
        // name a human chose ("Living Room", "Brother HL-L2405W").
        // A name heard more recently from ANOTHER address has moved there; the
        // older announcement is history, not a second box.
        for svc in self.mdns_services.values() {
            let named = !svc.device_name.trim().is_empty() && !svc.device_name.contains(&svc.source_ip);
            let moved = named
                && self.mdns_services.values().any(|o| {
                    o.plugin_token == svc.plugin_token
                        && o.device_name == svc.device_name
                        && o.source_ip != svc.source_ip
                        && o.last_seen > svc.last_seen
                });
            if moved {
                continue;
            }
            let Some(p) = self.place(&svc.source_ip, None, svc.last_seen, None) else { continue };
            if p.stale {
                continue;
            }
            let s = service("mdns", svc.service_type.clone(), svc.device_name.clone(), &svc.plugin_token, &svc.source_ip, svc.first_seen, svc.last_seen);
            let key = attach(&mut rows, &p, s, now.saturating_sub(svc.last_seen) <= ttl && self.trusted(svc.last_seen));
            // ONLY IF NOTHING BETTER, and only if the announcement is a name
            // rather than a restatement of the address: half of these arrive as
            // `chromecast:44.44.44.156`, which tells a reader nothing the
            // address column has not already said.
            let row = rows.get_mut(&key).expect("just attached");
            if row.identity.is_none() && row.name == row.address && named {
                row.name = svc.device_name.clone();
            }
        }

        // ── PTP: a clock, named by its identity and its domain. Its EUI-64
        // names the box's MAC, so a clock is never filed under whoever holds
        // the address it USED to send from.
        for clock in self.ptp_clocks.values() {
            let mac = eui64_to_mac(&clock.clock_identity);
            let Some(p) = self.place(&clock.source_ip, mac.as_deref(), clock.last_seen, None) else { continue };
            if p.stale && p.mac.is_none() {
                continue;
            }
            let s = service("ptp", format!("PTP domain {}", clock.domain), clock.clock_identity.clone(), "ptp", &clock.source_ip, clock.first_seen, clock.last_seen);
            attach(&mut rows, &p, s, now.saturating_sub(clock.last_seen) <= ttl && self.trusted(clock.last_seen));
        }

        // ── SAP: an AES67/Ravenna session being offered.
        for session in self.sap_sessions.values() {
            let Some(p) = self.place(&session.source_ip, None, session.last_seen, None) else { continue };
            if p.stale {
                continue;
            }
            let s = service("sap", "SAP session".to_string(), session.session_name.clone(), "sap", &session.source_ip, session.first_seen, session.last_seen);
            attach(&mut rows, &p, s, now.saturating_sub(session.last_seen) <= ttl && self.trusted(session.last_seen));
        }

        // ── PING: "hello, are you there?" answered. The only wire that finds a
        // box which announces nothing, so for many rows it is the only service.
        // Its MAC came from ARP at the moment it answered, so it files under
        // that MAC like any other evidence that names one.
        for seen in self.ping_hosts.values() {
            if now.saturating_sub(seen.last_seen) > PING_TTL_SECS * 4 {
                continue;
            }
            let h = &seen.host;
            let Some(p) = self.place(&h.ip, h.mac.as_deref(), seen.last_seen, None) else { continue };
            if p.stale {
                continue;
            }
            // No round trip means it answered ARP but not the echo.
            let rtt = h.rtt_ms.map(|ms| format!("{ms:.1} ms")).unwrap_or_else(|| "ARP only".to_string());
            let s = service("ping", "ping".to_string(), rtt, "ping", &h.ip, seen.first_seen, seen.last_seen);
            let live = now.saturating_sub(seen.last_seen) <= PING_TTL_SECS && self.trusted(seen.last_seen);
            let key = attach(&mut rows, &p, s, live);
            // Reverse DNS is a name somebody chose; better than a bare address,
            // worse than anything the device says about itself.
            let row = rows.get_mut(&key).expect("just attached");
            if row.vendor.is_none() {
                row.vendor = h.vendor.clone();
            }
            if row.hostname.is_none() {
                row.hostname = h.hostname.clone();
            }
            if let Some(name) = h.hostname.as_ref().filter(|_| row.identity.is_none() && row.name == row.address) {
                row.name = name.clone();
            }
        }

        // ── DANTE: what the controller read off the box itself — name,
        // manufacturer, channel counts. Filed under the address it is HEARD on
        // now (dante_current_address), by its MAC, so the box it announced and
        // the box it is controlling are one row with both services under it.
        let dante_ttl = self.dante_ttl();
        for dev in self.dante_devices.values() {
            let Some((address, verified)) = self.dante_current_address(dev, now) else { continue };
            let mac = (!dev.mac.is_empty()).then_some(dev.mac.as_str());
            let fresh = self.dante_freshness(dev);
            let Some(mut p) = self.place(&address, mac, fresh, None) else { continue };
            p.current &= verified;
            let live = dev.online && now.saturating_sub(fresh) <= dante_ttl && self.trusted(fresh);
            let mut key = p.key.clone();
            for kind in dev.service_kinds() {
                key = attach(&mut rows, &p, service("dante", kind, dev.name.clone(), "dante", &address, dev.first_seen, fresh), live);
            }
            // The Dante device name is what the device itself reports over
            // ARC — better than any mDNS guess, second only to `*IDN?`.
            if let Some(row) = rows.get_mut(&key) {
                if row.identity.is_none() && !dev.name.trim().is_empty() {
                    row.name = dev.name.clone();
                }
                if row.vendor.is_none() && !dev.manufacturer.trim().is_empty() {
                    row.vendor = Some(dev.manufacturer.trim().to_string());
                }
            }
        }

        // An address ARP knows nothing about may hold a row by address AND a
        // row by the MAC some evidence named. When exactly one MAC row claims
        // that address as current, they are the same box; with two, nothing
        // says which, and they stay apart.
        let addr_keys: Vec<String> = rows.keys().filter(|k| k.starts_with("addr:")).cloned().collect();
        for k in addr_keys {
            let address = rows[&k].address.clone();
            let owners: Vec<String> = rows
                .iter()
                .filter(|(key, r)| key.starts_with("mac:") && r.address == address && r.address_current)
                .map(|(key, _)| key.clone())
                .collect();
            if let [owner] = &owners[..] {
                let from = rows.remove(&k).expect("listed");
                let into = rows.get_mut(owner).expect("listed");
                if into.identity.is_none() && into.name == into.address && from.name != from.address {
                    into.name = from.name;
                }
                into.is_online |= from.is_online;
                if into.vendor.is_none() {
                    into.vendor = from.vendor;
                }
                if into.hostname.is_none() {
                    into.hostname = from.hostname;
                }
                into.first_seen = into.first_seen.min(from.first_seen);
                into.last_seen = into.last_seen.max(from.last_seen);
                into.services.extend(from.services);
            }
        }

        let mut roster: Vec<BenchDevice> = rows.into_values().collect();
        for device in &mut roster {
            if device.first_seen == u64::MAX {
                device.first_seen = device.last_seen;
            }
            // Past its TTL a row is history: the address is where it WAS.
            if !device.is_online {
                device.address_current = false;
            }
            // Newest service first, so the reason a device is on the page is
            // the first thing read under it.
            device.services.sort_by(|a, b| b.last_seen.cmp(&a.last_seen));
            if device.vendor.is_none() {
                device.vendor = device.identity.as_ref().map(|i| i.make.trim().to_string()).filter(|m| !m.is_empty());
            }
            let mut addresses = vec![device.address.clone()];
            for svc in &device.services {
                if !svc.address.is_empty() && !addresses.contains(&svc.address) {
                    addresses.push(svc.address.clone());
                }
            }
            device.addresses = addresses;
        }
        // Instruments first (they are what the bench is FOR), then whatever was
        // heard most recently.
        roster.sort_by(|a, b| {
            b.identity
                .is_some()
                .cmp(&a.identity.is_some())
                .then(b.last_seen.cmp(&a.last_seen))
                .then(a.address.cmp(&b.address))
        });
        roster
    }

    pub fn record_device(&mut self, dev: DiscoveredDevice) {
        self.devices.insert(dev.id.clone(), dev);
    }

    /// Ask one graveyard entry, right now, whether it is actually gone.
    ///
    /// THE PROBE IS THE ANSWER, NOT THE BUTTON. Resurrect does not put a row
    /// back because somebody wanted it back — it re-runs the same liveness
    /// probe that condemned it, and the row returns only if the host answers.
    /// A button that restored an entry on a click would be a button that
    /// writes fiction into the live maps, and everything downstream of those
    /// maps (the retained MQTT tree, the plugin supervisor) believes them.
    ///
    /// WHAT "BACK" MEANS DEPENDS ON THE KIND, and the two are not the same act:
    ///   · `device` was found by ACTIVE probing, so a probe that answers is the
    ///     whole of its evidence. It leaves the graveyard and the caller
    ///     triggers a sweep, which repopulates it and republishes its topics
    ///     through the ordinary path rather than a second one written here.
    ///   · `mdns` / `ptp` / `sap` were found by LISTENING. They died of silence
    ///     on the wire, and a TCP port answering is not the announcement coming
    ///     back — so the entry leaves the graveyard and its listener re-adds it
    ///     the moment the device next announces. Saying anything stronger would
    ///     be this engine asserting something the wire did not say.
    /// A row whose probe fails STAYS DEAD and the reason comes back with it.
    /// Every graveyard row that can be probed, as (id, address, protocol).
    ///
    /// ⚠️ THE POINT OF THIS IS THAT PROBING MUST NOT HAPPEN UNDER THE LOCK.
    /// A liveness probe takes seconds — that is its whole nature — and the
    /// state mutex is held by the sweep, the patrol, the reaper and every HTTP
    /// read. Resurrecting ONE row under the lock was already a second of
    /// stalled engine; "resurrect all" would have multiplied that by the size
    /// of the graveyard and frozen everything while it ran.
    /// So the caller takes the targets (instant), probes them outside the lock
    /// and in parallel, and comes back with the answers.
    pub fn graveyard_probe_targets(&self) -> Vec<(String, String, String)> {
        self.deaths
            .iter()
            .filter(|d| !d.ip.trim().is_empty() && d.ip != "—")
            .map(|d| (d.id.clone(), d.ip.clone(), d.protocol.clone()))
            .collect()
    }

    /// Apply a probe's verdict to one graveyard row. Instant: no I/O.
    pub fn resurrect_with(&mut self, id: &str, alive: bool) -> ResurrectOutcome {
        let index = match self.deaths.iter().position(|d| d.id == id) {
            Some(i) => i,
            None => {
                return ResurrectOutcome {
                    resurrected: false,
                    known: false,
                    kind: String::new(),
                    label: String::new(),
                    sweep: false,
                    note: format!("Nothing in the graveyard is called {id}."),
                }
            }
        };

        let (ip, kind, label, protocol) = {
            let d = &self.deaths[index];
            (d.ip.clone(), d.kind.clone(), d.label.clone(), d.protocol.clone())
        };

        if ip.trim().is_empty() || ip == "—" {
            return ResurrectOutcome {
                resurrected: false,
                known: true,
                kind,
                label,
                sweep: false,
                note: "This entry carries no address, so there is nothing to probe."
                    .to_string(),
            };
        }

        let _ = &protocol; // the probe that used `protocol` now happens above us
        if !alive {
            self.add_event(
                "engine",
                &protocol,
                &format!("Resurrect refused: {label} at {ip} still does not answer"),
                serde_json::json!({ "id": id, "ip": ip, "kind": kind }),
            );
            return ResurrectOutcome {
                resurrected: false,
                known: true,
                kind,
                label,
                sweep: false,
                note: format!("{ip} still does not answer. The row stays dead."),
            };
        }

        self.deaths.remove(index);
        let sweep = kind == "device";
        let note = if sweep {
            format!("{ip} answered. Cleared from the graveyard; a sweep is running to put it back on the maps.")
        } else {
            format!(
                "{ip} answered. Cleared from the graveyard — the {kind} listener re-adds it when the device next announces."
            )
        };
        self.add_event(
            "engine",
            &protocol,
            &format!("Resurrected: {label} at {ip} answered a probe"),
            serde_json::json!({ "id": id, "ip": ip, "kind": kind, "sweep": sweep }),
        );
        ResurrectOutcome { resurrected: true, known: true, kind, label, sweep, note }
    }

    /// One row, probed and applied. Kept for callers that have a single id and
    /// no lock to worry about — the HTTP routes use the split form above so the
    /// probe happens with the mutex released.
    pub fn resurrect(&mut self, id: &str) -> ResurrectOutcome {
        let target = self
            .deaths
            .iter()
            .find(|d| d.id == id)
            .map(|d| (d.ip.clone(), d.protocol.clone()));
        let alive = match target {
            Some((ip, protocol)) if !ip.trim().is_empty() && ip != "—" => {
                crate::killer::probe_host_liveness(&ip, None, &protocol)
            }
            _ => false,
        };
        self.resurrect_with(id, alive)
    }

    pub fn add_event(&mut self, category: &str, protocol: &str, summary: &str, details: serde_json::Value) {
        let id = self.next_event_id;
        self.next_event_id += 1;
        let event = DiscoveryEventEntry {
            id,
            timestamp: now_secs(),
            iso_time: iso_now(),
            category: category.to_string(),
            protocol: protocol.to_string(),
            summary: summary.to_string(),
            details,
        };
        self.events.insert(0, event);
        if self.events.len() > 100 {
            self.events.truncate(100);
        }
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

    /// Sweep every live map and execute whatever has stopped answering.
    ///
    /// Returns one [`DeathRecord`] per entry removed. Each carries the retained
    /// topics the caller must erase and, where it was the last of its kind, the
    /// supervised plugin that has just been orphaned.
    pub fn reap_dead(&mut self) -> Vec<DeathRecord> {
        let now = now_secs();
        let ttl = self.presence_ttl();
        let device_ttl = self.device_ttl();
        let mut records: Vec<DeathRecord> = Vec::new();

        // ── mDNS services ───────────────────────────────────────────────────
        let dead_mdns: Vec<String> = self
            .mdns_services
            .iter()
            .filter(|(_, e)| now.saturating_sub(e.last_seen) > ttl)
            .map(|(k, _)| k.clone())
            .collect();
        for key in dead_mdns {
            if let Some(e) = self.mdns_services.remove(&key) {
                let silent = now.saturating_sub(e.last_seen);
                records.push(DeathRecord {
                    id: key,
                    kind: "mdns".to_string(),
                    protocol: e.plugin_token.clone(),
                    label: format!("{} ({})", e.device_name, e.service_type),
                    ip: e.source_ip.clone(),
                    first_seen: e.first_seen,
                    last_seen: e.last_seen,
                    died_at: now,
                    iso_died: iso_now(),
                    silent_secs: silent,
                    reason: format!("no mDNS announcement for {silent}s (TTL {ttl}s)"),
                    topics: vec![format!(
                        "APK.audio/Discovery/{}/{}",
                        e.plugin_token, e.device_name
                    )],
                    orphaned_service: None,
                });
            }
        }

        // ── PTP clocks ──────────────────────────────────────────────────────
        let dead_ptp: Vec<String> = self
            .ptp_clocks
            .iter()
            .filter(|(_, e)| now.saturating_sub(e.last_seen) > ttl)
            .map(|(k, _)| k.clone())
            .collect();
        for key in dead_ptp {
            if let Some(e) = self.ptp_clocks.remove(&key) {
                let silent = now.saturating_sub(e.last_seen);
                records.push(DeathRecord {
                    id: key,
                    kind: "ptp".to_string(),
                    protocol: "ptp".to_string(),
                    label: format!("clock {} (domain {})", e.clock_identity, e.domain),
                    ip: e.source_ip.clone(),
                    first_seen: e.first_seen,
                    last_seen: e.last_seen,
                    died_at: now,
                    iso_died: iso_now(),
                    silent_secs: silent,
                    reason: format!("no PTP packet for {silent}s (TTL {ttl}s)"),
                    topics: vec![format!(
                        "APK.audio/Discovery/ptp/ptp:{}",
                        e.clock_identity
                    )],
                    orphaned_service: None,
                });
            }
        }

        // ── SAP sessions ────────────────────────────────────────────────────
        let dead_sap: Vec<String> = self
            .sap_sessions
            .iter()
            .filter(|(_, e)| now.saturating_sub(e.last_seen) > ttl)
            .map(|(k, _)| k.clone())
            .collect();
        for key in dead_sap {
            if let Some(e) = self.sap_sessions.remove(&key) {
                let silent = now.saturating_sub(e.last_seen);
                records.push(DeathRecord {
                    id: key,
                    kind: "sap".to_string(),
                    protocol: "sap".to_string(),
                    label: format!("session '{}'", e.session_name),
                    ip: e.source_ip.clone(),
                    first_seen: e.first_seen,
                    last_seen: e.last_seen,
                    died_at: now,
                    iso_died: iso_now(),
                    silent_secs: silent,
                    reason: format!("no SAP announcement for {silent}s (TTL {ttl}s)"),
                    topics: vec![format!("APK.audio/Discovery/sap/sap:{}", e.source_ip)],
                    orphaned_service: None,
                });
            }
        }

        // ── Actively probed devices ─────────────────────────────────────────
        let dead_devices: Vec<String> = self
            .devices
            .iter()
            .filter(|(_, d)| now.saturating_sub(d.last_seen) > device_ttl)
            .map(|(k, _)| k.clone())
            .collect();
        for key in dead_devices {
            if let Some(d) = self.devices.remove(&key) {
                let silent = now.saturating_sub(d.last_seen);
                // The one presence topic this device owns, named by the D2
                // contract — the same derivation `report_device` publishes
                // under, so a death erases exactly what a sighting wrote. It
                // used to list two guessed spellings, which is the same bug
                // seen from the other end.
                // Only the presence topic: the VISA device tree is the
                // hunter's, and this engine no longer writes into it.
                let topics = vec![format!(
                    "APK.audio/Discovery/{}/{}",
                    d.protocol,
                    crate::reporter::presence_device_id(&d)
                )];
                records.push(DeathRecord {
                    id: key,
                    kind: "device".to_string(),
                    protocol: d.protocol.clone(),
                    label: format!("{} {}", d.make, d.model).trim().to_string(),
                    ip: d.ip.clone(),
                    first_seen: d.first_seen,
                    last_seen: d.last_seen,
                    died_at: now,
                    iso_died: iso_now(),
                    silent_secs: silent,
                    reason: format!(
                        "unreachable at {}:{} for {silent}s (TTL {device_ttl}s)",
                        d.ip, d.port
                    ),
                    topics,
                    orphaned_service: None,
                });
            }
        }

        // ── Dante devices ───────────────────────────────────────────────────
        // Two ways to die: the controller SAID it left (`online:false`), or
        // nothing — bus, mDNS, PTP — has vouched for it inside `dante_ttl`.
        let dante_ttl = self.dante_ttl();
        let dead_dante: Vec<(String, u64, String)> = self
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
        // Only a departure a RUNNING controller reported may orphan the plugin.
        let mut dante_departures: std::collections::HashSet<String> = std::collections::HashSet::new();
        for (key, fresh, reason) in dead_dante {
            if let Some(e) = self.dante_devices.remove(&key) {
                if e.left_reported_live {
                    dante_departures.insert(key.clone());
                }
                // The death erases its flow topics with the rest; forget them
                // here so the next flow diff does not erase them a second time.
                for t in e.flow_topics() {
                    self.dante_published_flows.remove(&t);
                }
                records.push(DeathRecord {
                    id: key,
                    kind: "dante".to_string(),
                    protocol: "dante".to_string(),
                    label: {
                        let what = format!("{} {}", e.manufacturer, e.model).trim().to_string();
                        if what.is_empty() {
                            format!("Dante device '{}'", e.name)
                        } else {
                            format!("Dante device '{}' ({what})", e.name)
                        }
                    },
                    ip: e.primary_address().unwrap_or("").to_string(),
                    first_seen: e.first_seen,
                    last_seen: fresh,
                    died_at: now,
                    iso_died: iso_now(),
                    silent_secs: now.saturating_sub(fresh),
                    reason,
                    topics: e.owned_topics(),
                    orphaned_service: None,
                });
            }
        }

        // ── Who is now serving nothing? ─────────────────────────────────────
        // A supervised plugin whose last live source just died has no reason to
        // keep running; mark the death that orphaned it so the caller can act.
        //
        // ⚠️ DANTE IS THE ONE PLUGIN WHOSE OWN OUTPUT IS A SOURCE, and that is
        // a loop waiting to happen, so it is cut in two places:
        //   · A Dante device the controller holds online VETOES the orphaning
        //     of Plugin-DANTE when its mDNS sources die (`service_has_live_source`).
        //   · A Dante device's death orphans Plugin-DANTE ONLY when a running
        //     controller reported the departure live. A device that died of
        //     SILENCE never does: silence on the bus is what a dead controller
        //     sounds like, and executing the plugin for its own silence would
        //     bury it again the moment traffic relaunched it — the relaunched
        //     controller has not re-described its devices yet, so their stale
        //     entries would time out and execute it, round and round. A
        //     crashed controller is the watchdog's business; a quiet one is
        //     the idle reaper's.
        for rec in records.iter_mut() {
            let token = rec.protocol.clone();
            let still_live = match rec.kind.as_str() {
                "mdns" => self.service_has_live_source(&token),
                "dante" => !dante_departures.contains(&rec.id) || self.service_has_live_source("dante"),
                "ptp" => !self.ptp_clocks.is_empty(),
                "sap" => !self.sap_sessions.is_empty(),
                _ => true, // devices do not own a plugin container
            };
            if !still_live {
                rec.orphaned_service = Some(token);
            }
        }

        // ── Record them ─────────────────────────────────────────────────────
        for rec in &records {
            self.deaths_total += 1;
            self.add_event(
                "death",
                &rec.protocol,
                &format!("DIED: {} [{}] — {}", rec.label, rec.ip, rec.reason),
                serde_json::json!({
                    "action": "death",
                    "kind": rec.kind,
                    "id": rec.id,
                    "ip": rec.ip,
                    "silent_secs": rec.silent_secs,
                    "topics_erased": rec.topics,
                    "orphaned_service": rec.orphaned_service,
                }),
            );
        }
        for rec in records.iter().cloned() {
            self.deaths.insert(0, rec);
        }
        if self.deaths.len() > 50 {
            self.deaths.truncate(50);
        }

        records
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

    pub fn get_what_looking_for(&self) -> WhatLookingFor {
        let mut subnets = Vec::new();
        for ip_str in &self.host_ips {
            let parts: Vec<&str> = ip_str.split('.').collect();
            if parts.len() == 4 {
                subnets.push(format!("{}.{}.{}.0/24", parts[0], parts[1], parts[2]));
            }
        }
        subnets.sort();
        subnets.dedup();
        if subnets.is_empty() {
            subnets.push("Dynamic local interface subnets (/24)".to_string());
        }

        WhatLookingFor {
            active_circler: ActiveCirclerTarget {
                interval_secs: self.circling_interval_secs,
                monitored_subnets: subnets,
                candidate_sources: vec![
                    "ARP Cache (/proc/net/arp)".to_string(),
                    "Multi-threaded /24 Subnet Sweeper".to_string(),
                    "Known Devices Inventory Cache".to_string(),
                ],
                probed_ports: vec![
                    PortProbeTarget {
                        port: 5025,
                        protocol: "SCPI / Raw Socket".to_string(),
                        probe_method: "*IDN?\\n query".to_string(),
                        description: "Standard SCPI instruments (Scopes, Generators, DMMs, Power Supplies)".to_string(),
                    },
                    PortProbeTarget {
                        port: 111,
                        protocol: "VXI-11 / Sun-RPC".to_string(),
                        probe_method: "TCP Port Mapper connect".to_string(),
                        description: "Network instrument controller / VXI-11 instrument interface".to_string(),
                    },
                    PortProbeTarget {
                        port: 80,
                        protocol: "HTTP / LXI".to_string(),
                        probe_method: "GET / HTTP/1.0 web title scrape".to_string(),
                        description: "LXI web server identification (Agilent/Keysight, Tektronix)".to_string(),
                    },
                ],
                instrument_families: vec![
                    "Oscilloscopes (DSO, MSO, TBS, SDS, TDS)".to_string(),
                    "Function / Arbitrary Waveform Generators (33220A, 33250A, 33500, AFG, DG)".to_string(),
                    "Digital Multimeters (34401A, 34461A, Keithley 2000, DMM)".to_string(),
                    "Bench Power Supplies (E3631A, DP800, SPD, PSU)".to_string(),
                    "LXI / GPIB Gateways (E5810, LAN-GPIB)".to_string(),
                ],
            },
            passive_sniffers: vec![
                PassiveSnifferTarget {
                    protocol: "ptp".to_string(),
                    name: "PTP (IEEE 1588 / AES67 / SMPTE 2059 / Milan)".to_string(),
                    ports: vec![319, 320],
                    multicast_groups: vec![
                        "224.0.1.129 (Primary IEEE 1588 / AES67)".to_string(),
                        "224.0.0.107 (802.1AS / Milan gPTP)".to_string(),
                        "224.0.1.130-132 (PTP v1 Alt Groups)".to_string(),
                    ],
                    description: "Sniffing master clock identities, domain numbers, announce & sync packets".to_string(),
                },
                PassiveSnifferTarget {
                    protocol: "sap".to_string(),
                    name: "SAP (Session Announcement Protocol / AES67 / Ravenna)".to_string(),
                    ports: vec![9875],
                    multicast_groups: vec![
                        "224.2.127.254 (SAP Global Group)".to_string(),
                        "239.255.255.255 (SAP Local / Org Group)".to_string(),
                    ],
                    description: "Parsing SDP session announcements, multicast RTP stream origins".to_string(),
                },
                PassiveSnifferTarget {
                    protocol: "mdns".to_string(),
                    name: "mDNS / DNS-SD (RFC 6762 / 6763 Zero-Configuration)".to_string(),
                    ports: vec![5353],
                    multicast_groups: vec!["224.0.0.251 (mDNS Multicast)".to_string()],
                    description: "Continuous passive listening for audio, media, printer & protocol service announcements".to_string(),
                },
                PassiveSnifferTarget {
                    protocol: serial::SERVICE.to_string(),
                    name: "Serial / USB (this machine's own bus, via sysfs)".to_string(),
                    ports: vec![],
                    multicast_groups: vec![],
                    description: "Every USB device and every real serial port (ttyUSB, ttyACM, onboard UARTs) read from /sys every few seconds — hotplug and unplug, never opening a port".to_string(),
                },
            ],
            mdns_registered_services: vec![
                MdnsTargetService {
                    service_type: "_airplay._tcp".to_string(),
                    plugin_token: "appletv".to_string(),
                    description: "Apple AirPlay Audio/Video receivers".to_string(),
                },
                MdnsTargetService {
                    service_type: "_raop._tcp".to_string(),
                    plugin_token: "appletv".to_string(),
                    description: "Remote Audio Output Protocol (AirPlay Audio)".to_string(),
                },
                MdnsTargetService {
                    service_type: "_googlecast._tcp".to_string(),
                    plugin_token: "chromecast".to_string(),
                    description: "Google Cast receivers & speakers".to_string(),
                },
                MdnsTargetService {
                    service_type: "_netaudio-arc._sub._audinate._udp".to_string(),
                    plugin_token: "dante".to_string(),
                    description: "Audinate Dante NetAudio channels & ARC".to_string(),
                },
                MdnsTargetService {
                    service_type: "_audinate._udp".to_string(),
                    plugin_token: "dante".to_string(),
                    description: "Audinate Dante primary discovery".to_string(),
                },
                MdnsTargetService {
                    service_type: "_ravenna._tcp".to_string(),
                    plugin_token: "ravenna".to_string(),
                    description: "ALC NetworX Ravenna broadcast audio nodes".to_string(),
                },
                MdnsTargetService {
                    service_type: "_nmos-node._tcp".to_string(),
                    plugin_token: "nmos".to_string(),
                    description: "AMWA IS-04 NMOS Network Nodes".to_string(),
                },
                MdnsTargetService {
                    service_type: "_nmos-register._tcp".to_string(),
                    plugin_token: "nmos".to_string(),
                    description: "AMWA IS-04 NMOS Registration Registries".to_string(),
                },
                MdnsTargetService {
                    service_type: "_oca._tcp".to_string(),
                    plugin_token: "aes70".to_string(),
                    description: "AES70 Open Control Architecture devices".to_string(),
                },
                MdnsTargetService {
                    service_type: "_ipp._tcp".to_string(),
                    plugin_token: "printers".to_string(),
                    description: "Internet Printing Protocol (IPP) Network Printers".to_string(),
                },
                MdnsTargetService {
                    service_type: "_printer._tcp".to_string(),
                    plugin_token: "printers".to_string(),
                    description: "Line Printer Remote / Network Printers".to_string(),
                },
                MdnsTargetService {
                    service_type: "_apple-midi._udp".to_string(),
                    plugin_token: "midi".to_string(),
                    description: "Apple RTP-MIDI Network MIDI sessions".to_string(),
                },
                MdnsTargetService {
                    service_type: "_ndi._tcp".to_string(),
                    plugin_token: "ndi".to_string(),
                    description: "NewTek Network Device Interface Video/Audio sources".to_string(),
                },
            ],
            supervised_plugins: vec![
                SupervisedPluginTarget {
                    service_name: "ptp".to_string(),
                    container_name: "Plugin-PTP".to_string(),
                    trigger: "PTP UDP 319/320 clock traffic on LAN".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "sap".to_string(),
                    container_name: "Plugin-SAP".to_string(),
                    trigger: "SAP UDP 9875 session announcement seen".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "dante".to_string(),
                    container_name: "Plugin-DANTE".to_string(),
                    trigger: "mDNS _netaudio-arc / _audinate seen; kept serving while the Dante controller reports live devices on the bus".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "ravenna".to_string(),
                    container_name: "Plugin-RAVENNA".to_string(),
                    trigger: "mDNS _ravenna seen".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "nmos".to_string(),
                    container_name: "Plugin-NMOS".to_string(),
                    trigger: "mDNS _nmos-node / _nmos-register seen".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "aes70".to_string(),
                    container_name: "Plugin-AES70".to_string(),
                    trigger: "mDNS _oca seen".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "appletv".to_string(),
                    container_name: "Plugin-APPLETV".to_string(),
                    trigger: "mDNS _airplay / _raop seen".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "chromecast".to_string(),
                    container_name: "Plugin-CHROMECAST".to_string(),
                    trigger: "mDNS _googlecast seen".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "printers".to_string(),
                    container_name: "Plugin-PRINTERS".to_string(),
                    trigger: "mDNS _ipp / _printer seen".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "midi".to_string(),
                    container_name: "Plugin-MIDI".to_string(),
                    trigger: "mDNS _apple-midi seen".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "osc".to_string(),
                    container_name: "Plugin-OSC".to_string(),
                    trigger: "OSC UDP packets or active configuration".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "playstation".to_string(),
                    container_name: "Plugin-PLAYSTATION".to_string(),
                    trigger: "mDNS / UDP discovery of PlayStation console".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: "milan".to_string(),
                    container_name: "Plugin-MILAN".to_string(),
                    trigger: "IEEE 802.1BA / AVB Milan streams on interface".to_string(),
                },
                SupervisedPluginTarget {
                    service_name: serial::SERVICE.to_string(),
                    container_name: "Plugin-SERIAL_COM".to_string(),
                    trigger: "A real serial port present on this machine (USB adapter, CDC-ACM or onboard UART); executed when the last one is unplugged".to_string(),
                },
            ],
            bus_subscriptions: vec![
                BusSubscriptionTarget {
                    topic: dante::SNAPSHOT_FILTER.to_string(),
                    retained: true,
                    source: "Dante controller (apkaudio-dante, Plugin-DANTE)".to_string(),
                    description: "One JSON Device per Dante device the controller has interrogated: identity, channel counts, sample rate, clock role, subscriptions, flows. Zero-length = retired; online:false = it left. Its flows (reported, plus receive flows inferred from subscriptions) are republished by the engine at APK.audio/Discovery/dante/_flow/{device}/{tx|rx}-{id} and summarised at APK.audio/Discovery/dante/_flows".to_string(),
                },
                BusSubscriptionTarget {
                    topic: dante::ROUTING_TOPIC.to_string(),
                    retained: true,
                    source: "Dante controller (apkaudio-dante, Plugin-DANTE)".to_string(),
                    description: "The whole Dante routing matrix: every rx channel and the tx channel@device it subscribes to, with status".to_string(),
                },
                BusSubscriptionTarget {
                    topic: dante::EVENT_TOPIC.to_string(),
                    retained: false,
                    source: "Dante controller (apkaudio-dante, Plugin-DANTE)".to_string(),
                    description: "One event per controller hook (device appeared/left/renamed, subscription changed, command completed, control error)".to_string(),
                },
                BusSubscriptionTarget {
                    topic: crate::midi_bus::SUBSCRIPTIONS[0].to_string(),
                    retained: true,
                    source: "MIDI bridge (apk-midi, Plugin-MIDI)".to_string(),
                    description: "One retained name/type/presence_topic per ALSA sequencer port the bridge attached, at {Input|Output}/Dev{n}; an empty name retracts the port".to_string(),
                },
                BusSubscriptionTarget {
                    topic: crate::midi_bus::SUBSCRIPTIONS[1].to_string(),
                    retained: true,
                    source: "MIDI bridge (apk-midi, Plugin-MIDI)".to_string(),
                    description: "One presence document per MIDI port name (lastOnline / lastOffline / lastDiscovered); outlives the port, so a departed port is still listed".to_string(),
                },
                BusSubscriptionTarget {
                    topic: crate::ravenna_bus::SUBSCRIPTIONS[0].to_string(),
                    retained: false,
                    source: "RAVENNA browser (apk-ravenna, Plugin-RAVENNA)".to_string(),
                    description: "One field per topic per stream at {host}/{stream}/{key} (format, destination, rtp_port, ptime_ms, clock_domain, refclk, …), from each stream's SDP; unretained and restated every 30s, so a stream unsaid for 90s is gone".to_string(),
                },
                BusSubscriptionTarget {
                    topic: crate::ravenna_bus::SUBSCRIPTIONS[1].to_string(),
                    retained: true,
                    source: "RAVENNA browser (apk-ravenna, Plugin-RAVENNA)".to_string(),
                    description: "One presence document per RAVENNA device (lastOnline / lastOffline / lastDiscovered)".to_string(),
                },
            ],
        }
    }

    pub fn get_counters(&self) -> DiscoveryCounters {
        let now = now_secs();
        let online_devices = self.devices.values().filter(|d| self.device_trusted(d, now)).count();
        let total_devices = self.devices.len();
        let offline_devices = total_devices.saturating_sub(online_devices);
        let visa_instruments = self.devices.values().filter(|d| d.protocol == "visa").count()
            + self.serial_instruments.len();
        let active_plugins = self.plugins.iter().filter(|p| p.is_active).count();

        DiscoveryCounters {
            total_devices,
            online_devices,
            offline_devices,
            mdns_services: self.mdns_services.len(),
            ptp_clocks: self.ptp_clocks.len(),
            sap_sessions: self.sap_sessions.len(),
            visa_instruments,
            active_plugins,
            total_plugins: self.plugins.len(),
            sweep_count: self.sweep_count,
            arp_hosts: self.arp_entries_count,
            events_count: self.events.len(),
            deaths_total: self.deaths_total,
            dying_entries: self.dying_count(),
            dante_devices: self.dante_devices.len(),
            dante_subscriptions: dante::summarise(&self.dante_routing_view()).total,
            dante_flows: self.dante_devices.values().map(|d| d.flows.len()).sum(),
            dante_flow_channels: self
                .dante_devices
                .values()
                .flat_map(|d| d.flows.iter())
                .map(|f| f.channels.len())
                .sum(),
        }
    }

    /// The Serial tab: ports in name order, USB devices bus by bus with the
    /// root hub first — the order the cables are plugged in, not the order seen.
    pub fn serial_json(&self) -> serde_json::Value {
        let mut ports: Vec<&SerialPortEntry> = self.serial_ports.values().collect();
        ports.sort_by_key(|e| serial::natural_key(&e.port.name));
        let mut usb: Vec<&UsbDeviceEntry> = self.usb_devices.values().collect();
        usb.sort_by_key(|e| serial::usb_order(&e.device));
        serde_json::json!({
            "scans": self.serial_scans,
            "last_scan": self.serial_last_scan,
            "ports": ports,
            "usb": usb,
        })
    }

    pub fn status_snapshot_json(&self) -> serde_json::Value {
        let now = now_secs();
        let uptime_secs = now.saturating_sub(self.started_at);
        let ttl = self.presence_ttl();
        let device_ttl = self.device_ttl();

        let mut devices_list: Vec<DiscoveredDevice> = self.devices.values().cloned().collect();
        devices_list.sort_by(|a, b| b.last_seen.cmp(&a.last_seen));
        let devices_json: Vec<serde_json::Value> = devices_list
            .iter()
            .map(|d| {
                let mut v = self.trusted_liveness(d, d.last_seen, device_ttl, now);
                // Past VERIFIED_TTL_SECS it is not online, and its address is
                // where it WAS.
                v["is_online"] = serde_json::json!(self.device_trusted(d, now));
                v["address_current"] = serde_json::json!(self.device_trusted(d, now));
                v["verified_ttl_secs"] = serde_json::json!(VERIFIED_TTL_SECS);
                v
            })
            .collect();

        let mut mdns_list: Vec<MdnsServiceEntry> = self.mdns_services.values().cloned().collect();
        mdns_list.sort_by(|a, b| b.last_seen.cmp(&a.last_seen));
        let mdns_json: Vec<serde_json::Value> = mdns_list
            .iter()
            .map(|e| self.trusted_liveness(e, e.last_seen, ttl, now))
            .collect();

        let mut ptp_list: Vec<PtpClockEntry> = self.ptp_clocks.values().cloned().collect();
        ptp_list.sort_by(|a, b| b.last_seen.cmp(&a.last_seen));
        let mut ptp_json: Vec<serde_json::Value> = ptp_list
            .iter()
            .map(|e| self.trusted_liveness(e, e.last_seen, ttl, now))
            .collect();
        // What Plugin-PTP heard on Layer 2, which the UDP sniffer cannot.
        ptp_json.extend(self.ptp_plugin_rows());

        let mut sap_list: Vec<SapSessionEntry> = self.sap_sessions.values().cloned().collect();
        sap_list.sort_by(|a, b| b.last_seen.cmp(&a.last_seen));
        let sap_json: Vec<serde_json::Value> = sap_list
            .iter()
            .map(|e| self.trusted_liveness(e, e.last_seen, ttl, now))
            .collect();

        // Hosts that answered Plugin-PING, by address. One that has been silent
        // four TTLs is history, not a row.
        let mut ping_list: Vec<&PingHostEntry> = self
            .ping_hosts
            .values()
            .filter(|e| now.saturating_sub(e.last_seen) <= PING_TTL_SECS * 4)
            .collect();
        ping_list.sort_by_key(|e| e.host.ip.parse::<std::net::Ipv4Addr>().map(u32::from).unwrap_or(u32::MAX));
        let ping_json: Vec<serde_json::Value> = ping_list
            .iter()
            .map(|e| self.trusted_liveness(e, e.last_seen, PING_TTL_SECS, now))
            .collect();
        let ping_live = ping_list.iter().filter(|e| now.saturating_sub(e.last_seen) <= PING_TTL_SECS).count();

        let serial_json = self.serial_json();

        let online_devices_count = self.devices.values().filter(|d| self.device_trusted(d, now)).count();
        let active_plugins_count = self.plugins.iter().filter(|p| p.is_active).count();

        serde_json::json!({
            "engine": {
                "name": "apk-discovery-engine",
                "status": "online",
                "uptime_secs": uptime_secs,
                "started_at": self.started_at,
                "http_port": self.http_port,
                "broker_host": self.broker_host,
                "broker_port": self.broker_port,
                "circling_interval_secs": self.circling_interval_secs,
                "inactivity_timeout_secs": self.inactivity_timeout_secs,
                "presence_ttl_secs": ttl,
                "device_ttl_secs": device_ttl,
                "compose_file": self.compose_file,
                "sweep_in_progress": self.sweep_in_progress,
                "last_sweep_at": self.last_sweep_at,
                "sweep_count": self.sweep_count,
                "host_ips": self.host_ips,
                "arp_entries_count": self.arp_entries_count,
                "stats": {
                    "total_devices": self.devices.len(),
                    "online_devices": online_devices_count,
                    "mdns_services": self.mdns_services.len(),
                    "ptp_clocks": self.ptp_clocks.len() + self.ptp_plugin_rows().len(),
                    "sap_sessions": self.sap_sessions.len(),
                    "ping_hosts": ping_live,
                    "serial_ports": self.serial_ports.len(),
                    "usb_devices": self.usb_devices.values().filter(|e| !e.device.is_root_hub).count(),
                    "total_plugins": self.plugins.len(),
                    "active_plugins": active_plugins_count,
                    "deaths_total": self.deaths_total,
                    "dying_entries": self.dying_count(),
                    "dante_devices": self.dante_devices.len(),
                    "dante_subscriptions": dante::summarise(&self.dante_routing_view()).total,
                    "dante_flows": self.dante_devices.values().map(|d| d.flows.len()).sum::<usize>(),
                    // Hardware only: Midi Through is the kernel's loopback, always there.
                    "ravenna_streams": self.ravenna_live_streams(now),
                    "ptp_known": self.sdp_clocks_json(now).len(),
                    "sap_known": self.ravenna_live_streams(now),
                    "midi_ports": self.midi_ports.values().filter(|p| !p.name.is_empty() && !crate::midi_bus::is_through(&p.name)).count(),
                }
            },
            "what_looking_for": self.get_what_looking_for(),
            "devices": devices_json,
            // THE SAME FACTS, READ AS BOXES. `devices` above is the probed
            // instruments and the three maps below are the passive wires; this
            // is all four folded onto the address they share, so one device
            // that announces two services is one row with two children instead
            // of two rows that do not know about each other. Derived on every
            // snapshot, so it cannot drift from the maps it is built from.
            "roster": self.roster(now, ttl),
            "mdns_services": mdns_json,
            "ptp_clocks": ptp_json,
            "sap_sessions": sap_json,
            "ping_hosts": ping_json,
            // This machine's own serial ports and USB bus — see `serial.rs`.
            "serial": serial_json,
            // What the Dante controller has told the bus — see `dante_json`.
            "dante": self.dante_json(now),
            // What Plugin-MIDI has told the bus — see `midi_json`.
            "midi": self.midi_json(),
            // What Plugin-RAVENNA has told the bus — see `ravenna_json`.
            "ravenna": self.ravenna_json(now),
            // Clocks and sessions known from stream SDPs, not heard — see
            // `sdp_clocks_json` / `sdp_sessions_json`.
            "ptp_referenced": self.sdp_clocks_json(now),
            "sdp_sessions": self.sdp_sessions_json(now),
            "plugins": self.plugins,
            "events": self.events,
            "deaths": self.deaths,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::test_support::*;

    #[test]
    fn test_discovery_counters() {
        let mut state = DiscoveryState::new(
            8120,
            "127.0.0.1".to_string(),
            1883,
            30,
            300,
            120,
            "docker-compose.yml".to_string(),
        );

        state.record_device(DiscoveredDevice {
            id: "dev-1".to_string(),
            ip: "192.168.1.50".to_string(),
            port: 5025,
            protocol: "visa".to_string(),
            family: "Scope".to_string(),
            make: "Keysight".to_string(),
            model: "DSO".to_string(),
            serial: "123".to_string(),
            firmware: "1.0".to_string(),
            raw_idn: "IDN".to_string(),
            resource: "RES".to_string(),
            status: "identified".to_string(),
            is_online: true,
            first_seen: 100,
            // Verified just now: online is "answered as itself inside
            // VERIFIED_TTL_SECS", so an ancient stamp would not count.
            last_seen: now_secs(),
            ..Default::default()
        });

        let counters = state.get_counters();
        assert_eq!(counters.total_devices, 1);
        assert_eq!(counters.online_devices, 1);
        assert_eq!(counters.offline_devices, 0);
        assert_eq!(counters.visa_instruments, 1);
    }

    #[test]
    fn test_fresh_entries_survive_the_reaper() {
        let mut state = test_state(120);
        state.record_mdns(&MdnsDiscovered {
            service_type: "_audinate._udp".to_string(),
            plugin_token: "dante".to_string(),
            device_name: "Mixer-01".to_string(),
            source_ip: "192.168.1.21".to_string(),
        });
        assert!(state.reap_dead().is_empty(), "just-seen entries are not dead");
        assert_eq!(state.mdns_services.len(), 1);
        assert_eq!(state.deaths_total, 0);
    }

    #[test]
    fn test_silent_mdns_service_dies_and_orphans_its_plugin() {
        let mut state = test_state(60);
        state.record_mdns(&MdnsDiscovered {
            service_type: "_audinate._udp".to_string(),
            plugin_token: "dante".to_string(),
            device_name: "Mixer-01".to_string(),
            source_ip: "192.168.1.21".to_string(),
        });
        // Drag its last sighting back past the TTL: the box was switched off.
        for e in state.mdns_services.values_mut() {
            e.last_seen = now_secs() - 300;
        }

        let deaths = state.reap_dead();
        assert_eq!(deaths.len(), 1);
        let d = &deaths[0];
        assert_eq!(d.kind, "mdns");
        assert_eq!(d.protocol, "dante");
        assert!(d.silent_secs >= 300);
        assert_eq!(
            d.topics,
            vec!["APK.audio/Discovery/dante/Mixer-01".to_string()],
            "the retained presence topic is named for erasure"
        );
        assert_eq!(
            d.orphaned_service.as_deref(),
            Some("dante"),
            "it was the last dante source, so Plugin-DANTE is serving nothing"
        );

        assert!(state.mdns_services.is_empty(), "no ghosts left in the map");
        assert_eq!(state.deaths_total, 1);
        assert_eq!(state.deaths.len(), 1);
        assert!(state.events.iter().any(|e| e.category == "death"));
    }

    #[test]
    fn test_plugin_is_only_orphaned_when_its_last_source_goes() {
        let mut state = test_state(60);
        for name in ["Mixer-01", "Mixer-02"] {
            state.record_mdns(&MdnsDiscovered {
                service_type: "_audinate._udp".to_string(),
                plugin_token: "dante".to_string(),
                device_name: name.to_string(),
                source_ip: "192.168.1.21".to_string(),
            });
        }
        // Only the first one goes quiet.
        for (k, e) in state.mdns_services.iter_mut() {
            if k.contains("Mixer-01") {
                e.last_seen = now_secs() - 300;
            }
        }

        let deaths = state.reap_dead();
        assert_eq!(deaths.len(), 1);
        assert!(
            deaths[0].orphaned_service.is_none(),
            "Mixer-02 is still announcing, so Plugin-DANTE stays up"
        );
        assert_eq!(state.mdns_services.len(), 1);
    }

    #[test]
    fn test_device_gets_a_longer_rope_than_a_passive_announcement() {
        // TTL 60s, circler every 30s — a probed device is given 4 sweeps (120s).
        let mut state = test_state(60);
        assert_eq!(state.presence_ttl(), 60);
        assert_eq!(state.device_ttl(), 120);

        let mut dev = DiscoveredDevice {
            id: "scope-1".to_string(),
            ip: "192.168.1.50".to_string(),
            port: 5025,
            protocol: "visa".to_string(),
            family: "Scope".to_string(),
            make: "Keysight".to_string(),
            model: "DSO-X".to_string(),
            serial: "MY123".to_string(),
            firmware: "1.0".to_string(),
            raw_idn: "IDN".to_string(),
            resource: "TCPIP0::192.168.1.50::5025::SOCKET".to_string(),
            status: "identified".to_string(),
            is_online: false,
            first_seen: 0,
            last_seen: now_secs() - 90,
            ..Default::default()
        };
        state.record_device(dev.clone());
        assert!(
            state.reap_dead().is_empty(),
            "90s of silence is past the passive TTL but inside the device TTL"
        );

        dev.last_seen = now_secs() - 200;
        state.record_device(dev);
        let deaths = state.reap_dead();
        assert_eq!(deaths.len(), 1);
        let d = &deaths[0];
        assert_eq!(d.kind, "device");
        assert!(d.orphaned_service.is_none(), "devices own no plugin container");
        // ONE presence topic, named by the D2 contract — serial wins, so the
        // id is the serial and not this engine's `{model}-{serial}` spelling.
        // Two spellings here is the duplicate-34401A bug seen from the erase
        // side: it would leave the real row behind while clearing invented ones.
        assert_eq!(
            d.topics.iter().filter(|t| t.starts_with("APK.audio/Discovery/")).count(),
            1,
            "a device owns exactly one presence topic: {:?}",
            d.topics
        );
        assert!(
            d.topics.contains(&"APK.audio/Discovery/visa/visa:MY123".to_string()),
            "erases the D2 topic the sighting wrote: {:?}",
            d.topics
        );
        assert!(
            !d.topics.iter().any(|t| t.starts_with("APK.audio/System/Protocols/visa/Device/")),
            "the VISA device tree is the hunter's to wipe, not this engine's: {:?}",
            d.topics
        );
        assert!(state.devices.is_empty());
    }

    #[test]
    fn test_snapshot_marks_what_is_alive_dying_and_counts_the_dead() {
        let mut state = test_state(60);
        state.record_sap(&SapDiscovered {
            session_name: "Studio A".to_string(),
            source_ip: "192.168.1.30".to_string(),
            payload: "v=0".to_string(),
        });
        state.record_ptp(&PtpDiscovered {
            clock_identity: "00-11-22-FF-FE-33-44-55".to_string(),
            domain: 0,
            message_type: "Announce".to_string(),
            version: 2,
            source_ip: "192.168.1.31".to_string(),
            port: 320,
            sequence_id: 7,
            raw: Vec::new(),
        });
        // Push the PTP clock past half its TTL but not past the TTL itself.
        for e in state.ptp_clocks.values_mut() {
            e.last_seen = now_secs() - 40;
        }

        let snap = state.status_snapshot_json();
        assert_eq!(snap["engine"]["presence_ttl_secs"], 60);
        assert_eq!(snap["sap_sessions"][0]["alive"], true);
        assert_eq!(snap["sap_sessions"][0]["dying"], false);
        assert_eq!(snap["ptp_clocks"][0]["alive"], true);
        assert_eq!(snap["ptp_clocks"][0]["dying"], true);
        assert_eq!(snap["ptp_clocks"][0]["expires_in_secs"], 20);
        assert_eq!(state.get_counters().dying_entries, 1);
    }

    /// The roles, against the four clocks actually on this bench (screenshot
    /// 2026-09-24): two Sync-ing clocks on domain 95, a Follow_Up and a
    /// Delay_Req on domain 44. The Delay_Req one was being drawn in a list
    /// headed "PTP Clocks Detected" beside the others, which reads as four
    /// peers when it is two leaders and two other things entirely.
    #[test]
    fn test_ptp_role_is_read_from_every_message_not_the_last_one() {
        let tally = |pairs: &[(&str, u64)]| -> BTreeMap<String, u64> {
            pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
        };

        // Syncing: holding office on this domain.
        assert_eq!(ptp_role(&tally(&[("Sync", 40)])), "leader");
        // Two-step: Sync plus the Follow_Up that carries the timestamp.
        assert_eq!(ptp_role(&tally(&[("Sync", 40), ("Follow_Up", 40)])), "leader");
        // Announcing only: standing for election, not distributing time.
        assert_eq!(ptp_role(&tally(&[("Announce", 8)])), "announcer");
        // ⚠️ THE ONE THAT WAS WRONG. Delay_Req is what a SLAVE sends.
        assert_eq!(ptp_role(&tally(&[("Delay_Req", 12)])), "follower");
        assert_eq!(ptp_role(&tally(&[("Pdelay_Req", 3)])), "follower");
        // Answering delay measurement is master-side, but weaker evidence than
        // a Sync — it must not be promoted to leader.
        assert_eq!(ptp_role(&tally(&[("Delay_Resp", 12)])), "responder");
        // Strongest evidence wins: a clock that does both is the leader.
        assert_eq!(
            ptp_role(&tally(&[("Delay_Resp", 12), ("Announce", 4), ("Sync", 40)])),
            "leader"
        );
        assert_eq!(ptp_role(&tally(&[])), "unknown");
    }

    /// A follower that later starts syncing is promoted on the packet that
    /// proves it — the tally is the record, the role is read back off it.
    #[test]
    fn test_ptp_clock_is_promoted_when_it_starts_syncing() {
        let mut st = DiscoveryState::new(
            8120,
            "127.0.0.1".to_string(),
            1883,
            30,
            300,
            120,
            String::new(),
        );
        let packet = |kind: &str| crate::ptp::PtpDiscovered {
            clock_identity: "00:07:f5:ff:fe:42:06:a2".to_string(),
            domain: 44,
            message_type: kind.to_string(),
            version: 2,
            source_ip: "44.44.44.168".to_string(),
            port: 319,
            sequence_id: 1,
            raw: Vec::new(),
        };

        st.record_ptp(&packet("Delay_Req"));
        let key = "00:07:f5:ff:fe:42:06:a2:44";
        assert_eq!(st.ptp_clocks[key].role, "follower");
        assert!(!st.ptp_clocks[key].two_step);

        st.record_ptp(&packet("Sync"));
        assert_eq!(st.ptp_clocks[key].role, "leader", "a Sync makes it the leader");

        st.record_ptp(&packet("Follow_Up"));
        assert!(st.ptp_clocks[key].two_step, "Follow_Up means two-step");
        assert_eq!(st.ptp_clocks[key].role, "leader");
        // And the whole history is kept, not just the newest packet.
        assert_eq!(st.ptp_clocks[key].messages["Delay_Req"], 1);
        assert_eq!(st.ptp_clocks[key].messages["Sync"], 1);
    }

    // ── DANTE, READ BACK OFF THE BUS ────────────────────────────────────────

    /// A GPIB INSTRUMENT IS NOT A HOST. Two instruments on the E5810's bus
    /// share its address and must still be two rows, each showing it.
    #[test]
    fn test_instruments_behind_one_gateway_are_separate_rows() {
        let mut st = test_state(120);
        st.record_device(gpib_instrument("a", "34401A", "TCPIP0::44.44.44.222::gpib7,4::INSTR"));
        st.record_device(gpib_instrument("b", "54641D", "TCPIP0::44.44.44.222::gpib7,16::INSTR"));
        let roster = st.roster(now_secs(), st.presence_ttl());
        assert_eq!(roster.len(), 2, "one row per instrument on the bus: {roster:?}");
        assert!(roster.iter().all(|r| r.address == "44.44.44.222"));
        let mut names: Vec<_> = roster.iter().map(|r| r.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["HEWLETT-PACKARD 34401A", "HEWLETT-PACKARD 54641D"]);
    }

    #[test]
    fn test_gateway_bus_resource() {
        assert!(is_gateway_bus_resource("TCPIP0::44.44.44.222::gpib7,4::INSTR"));
        assert!(is_gateway_bus_resource("TCPIP::44.44.44.222::gpib0,22::INSTR"));
        assert!(!is_gateway_bus_resource("TCPIP0::44.44.44.33::5025::SOCKET"));
        assert!(!is_gateway_bus_resource("TCPIP0::44.44.44.66::inst0::INSTR"));
        assert!(!is_gateway_bus_resource("TCPIP0::44.44.44.66::INSTR"));
    }

    /// ONE BOX, ONE ROW. Heard on mDNS and described by the controller, at the
    /// same address: the roster must fold them, and the controller's name wins.
    #[test]
    fn test_dante_device_folds_into_the_roster_row_mdns_already_made() {
        let mut st = test_state(120);
        st.record_mdns(&MdnsDiscovered {
            service_type: "_netaudio-arc._sub._audinate._udp".to_string(),
            plugin_token: "dante".to_string(),
            device_name: "dante:192.168.1.40".to_string(),
            source_ip: "192.168.1.40".to_string(),
        });
        let out = st.record_dante(snapshot(true, false));
        assert!(out.evidence, "a live forward about an online device is evidence");
        assert_eq!(out.announce.as_ref().unwrap()["action"], "dante_device_found");

        let roster = st.roster(now_secs(), st.presence_ttl());
        assert_eq!(roster.len(), 1, "one address, one row: {roster:?}");
        let row = &roster[0];
        assert_eq!(row.address, "192.168.1.40");
        assert_eq!(row.name, "Stagebox");
        assert!(row.is_online);
        assert!(row.services.iter().any(|s| s.wire == "mdns"));
        let dante: Vec<_> = row.services.iter().filter(|s| s.wire == "dante").collect();
        assert_eq!(dante.len(), 3, "arc, cmc, chan");
        assert!(dante.iter().all(|s| s.plugin_token == "dante"));
        assert!(dante.iter().any(|s| s.kind == "_netaudio-arc._udp"));

        let c = st.get_counters();
        assert_eq!(c.dante_devices, 1);
        assert_eq!(c.dante_subscriptions, 2, "read off the snapshot until Routing is heard");
        assert!(st.events.iter().any(|e| e.category == "dante" && e.summary.contains("Stagebox")));
    }

    /// A departure a RUNNING controller reported is a death that erases the
    /// device's tree and — being the last dante source — orphans the plugin.
    #[test]
    fn test_dante_departure_reported_live_dies_and_orphans_the_plugin() {
        let mut st = test_state(120);
        st.record_dante(snapshot(true, false));
        let out = st.record_dante(snapshot(false, false));
        assert!(!out.evidence);
        assert_eq!(out.announce.as_ref().unwrap()["action"], "dante_device_left");
        assert!(!st.service_has_live_source("dante"));

        let deaths = st.reap_dead();
        assert_eq!(deaths.len(), 1);
        let d = &deaths[0];
        assert_eq!(d.kind, "dante");
        assert_eq!(d.protocol, "dante");
        assert_eq!(d.ip, "192.168.1.40");
        assert!(d.reason.contains("reported it left"), "{}", d.reason);
        assert!(d.topics.contains(&"APK.audio/System/Protocols/dante/Device/Stagebox/snapshot".to_string()));
        assert!(d.topics.iter().any(|t| t.ends_with("/Device/Stagebox/Channel/Mic_1/last_online")));
        assert_eq!(d.orphaned_service.as_deref(), Some("dante"));
        assert!(st.dante_devices.is_empty());

        // Our own erasure echoes back as a zero-length snapshot: not a second death.
        let echo = st.record_dante(DanteMsg::Snapshot {
            segment: "Stagebox".to_string(), payload: None, retained: false,
        });
        assert!(echo.announce.is_none());
        assert!(st.reap_dead().is_empty());
    }

    /// A REPLAYED `online:false` is a ghost to clean up, not a controller
    /// speaking — it dies and is erased, and orphans nothing.
    #[test]
    fn test_replayed_departure_is_erased_without_orphaning() {
        let mut st = test_state(120);
        st.record_dante(snapshot(false, true));
        let deaths = st.reap_dead();
        assert_eq!(deaths.len(), 1);
        assert!(deaths[0].reason.contains("no running controller"));
        assert!(deaths[0].orphaned_service.is_none());
    }

    /// Silence kills on the Dante TTL — but never orphans the plugin, which is
    /// the cut that stops "relaunch → stale entries time out → execute →
    /// relaunch" from going round.
    #[test]
    fn test_silent_dante_device_dies_on_its_ttl_and_orphans_nothing() {
        let mut st = test_state(60);
        assert_eq!(st.dante_ttl(), 180);
        st.record_dante(snapshot(true, false));
        age_dante(&mut st, 120);
        assert!(st.reap_dead().is_empty(), "past the presence TTL, inside the Dante TTL");
        assert_eq!(st.get_counters().dying_entries, 1, "but past half of it");

        age_dante(&mut st, 400);
        let deaths = st.reap_dead();
        assert_eq!(deaths.len(), 1);
        assert!(deaths[0].reason.contains("no Dante evidence"));
        assert!(deaths[0].orphaned_service.is_none(), "silence never executes the controller");
    }

    /// The box talks PTP whether or not the controller does: a PTP packet from
    /// its address is evidence independent of the plugin, and keeps it alive.
    #[test]
    fn test_ptp_from_the_device_keeps_a_quiet_dante_device_alive() {
        let mut st = test_state(60);
        st.record_dante(snapshot(true, false));
        age_dante(&mut st, 400);
        st.record_ptp(&PtpDiscovered {
            clock_identity: "00-1d-c1-ff-fe-12-34-56".to_string(),
            domain: 0,
            message_type: "Sync".to_string(),
            version: 2,
            source_ip: "192.168.1.40".to_string(),
            port: 319,
            sequence_id: 1,
            raw: Vec::new(),
        });
        assert!(st.reap_dead().is_empty());
        assert_eq!(st.dante_devices.len(), 1);
        let v = st.dante_json(now_secs());
        assert_eq!(v["devices"][0]["alive"], true);
    }

    /// A running controller with devices under control keeps Plugin-DANTE
    /// from being executed when the engine's own mDNS sniffer loses the box.
    #[test]
    fn test_live_dante_device_vetoes_orphaning_by_mdns_death() {
        let mut st = test_state(60);
        st.record_mdns(&MdnsDiscovered {
            service_type: "_audinate._udp".to_string(),
            plugin_token: "dante".to_string(),
            device_name: "Other-Box".to_string(),
            source_ip: "192.168.1.99".to_string(),
        });
        for e in st.mdns_services.values_mut() {
            e.last_seen = now_secs() - 300;
        }
        st.record_dante(snapshot(true, false));
        let deaths = st.reap_dead();
        assert_eq!(deaths.len(), 1);
        assert_eq!(deaths[0].kind, "mdns");
        assert!(deaths[0].orphaned_service.is_none(), "the controller still has a live device");
    }

    /// A broker replay may create an entry but never refreshes one.
    #[test]
    fn test_a_replay_is_not_evidence() {
        let mut st = test_state(120);
        let first = st.record_dante(snapshot(true, true));
        assert!(!first.evidence, "a replay proves nothing about now");
        assert_eq!(st.dante_devices.len(), 1, "but it does put the device on the page");
        age_dante(&mut st, 100);
        let before = st.dante_devices["Stagebox"].last_seen;
        st.record_dante(snapshot(true, true));
        assert_eq!(st.dante_devices["Stagebox"].last_seen, before, "replay did not refresh");
        st.record_dante(snapshot(true, false));
        assert!(st.dante_devices["Stagebox"].last_seen > before, "a live forward did");
        // Retained events are stale leftovers and are ignored entirely.
        let ev = serde_json::json!({"kind": "device_updated", "device": "Stagebox", "ts": 1});
        assert!(!st.record_dante(DanteMsg::Event { event: ev, retained: true }).evidence);
        assert!(st.dante_events.is_empty());
    }

    /// THE FLOW TREE: published on change only, erased when a flow goes, and
    /// a death erases a device's flows with the rest of its topics — once.
    #[test]
    fn test_dante_flow_topics_diff_and_erase() {
        let mut st = test_state(120);
        st.record_dante(DanteMsg::Snapshot {
            segment: "Desk".to_string(),
            payload: Some(crate::dante::tests::desk_json()),
            retained: false,
        });
        let first = st.dante_flow_publications();
        let topics: Vec<&str> = first.iter().map(|(t, _)| t.as_str()).collect();
        assert!(topics.contains(&"APK.audio/Discovery/dante/_flow/Desk/tx-3"));
        assert!(topics.contains(&"APK.audio/Discovery/dante/_flow/Desk/rx-from-Laptop"));
        assert!(topics.contains(&crate::dante::FLOWS_SUMMARY_TOPIC));
        assert_eq!(first.len(), 4 + 1, "four flows and the summary");
        let tx: serde_json::Value = serde_json::from_slice(
            &first.iter().find(|(t, _)| t.ends_with("/Desk/tx-3")).unwrap().1,
        )
        .unwrap();
        assert_eq!(tx["channels"][0]["name"], "Main R");
        assert_eq!(tx["origin"], "reported");
        let summary: serde_json::Value = serde_json::from_slice(&first.last().unwrap().1).unwrap();
        assert_eq!(summary.as_array().unwrap().len(), 4);
        assert!(summary[0].get("channels").is_none(), "the summary counts channels, it does not nest them");

        // Nothing changed: nothing to publish.
        st.record_dante(DanteMsg::Snapshot {
            segment: "Desk".to_string(),
            payload: Some(crate::dante::tests::desk_json()),
            retained: false,
        });
        assert!(st.dante_flow_publications().is_empty(), "only on change");

        // A matrix naming a receiver of Desk's tx changes exactly the tx flow.
        let routes = crate::dante::parse_routes(&serde_json::json!([
            {"rx_device": "Amp", "rx_channel": 1, "rx_channel_name": "In",
             "tx_device": "Desk", "tx_channel_name": "Main L", "status": "connected_multicast"}
        ]))
        .unwrap();
        st.record_dante(DanteMsg::Routing { routes: Some(routes), retained: false });
        let changed = st.dante_flow_publications();
        assert!(changed.iter().any(|(t, p)| t.ends_with("/Desk/tx-3")
            && String::from_utf8_lossy(p).contains("In@Amp")));
        assert!(!changed.iter().any(|(t, _)| t.ends_with("/Desk/rx-1")), "untouched flows stay quiet");

        // A flow disappears from the snapshot: erased (zero-length), once.
        let mut v = crate::dante::tests::desk_json();
        v["flows"].as_array_mut().unwrap().remove(0);
        st.record_dante(DanteMsg::Snapshot { segment: "Desk".to_string(), payload: Some(v), retained: false });
        let gone = st.dante_flow_publications();
        assert!(gone.iter().any(|(t, p)| t.ends_with("/Desk/tx-3") && p.is_empty()));
        assert!(!st.dante_flow_publications().iter().any(|(t, _)| t.ends_with("/Desk/tx-3")));

        let c = st.get_counters();
        assert_eq!(c.dante_flows, 3);
        assert_eq!(c.dante_flow_channels, 2, "rx-1's one channel and the inferred Laptop one");
        let api = st.dante_json(now_secs());
        assert_eq!(api["flows"].as_array().unwrap().len(), 3);
        assert_eq!(api["devices"][0]["flow_count"], 3);
        assert_eq!(api["devices"][0]["inferred_flow_count"], 1);
    }

    #[test]
    fn test_dante_death_erases_flow_topics() {
        let mut st = test_state(120);
        st.record_dante(snapshot(true, false));
        let pubs = st.dante_flow_publications();
        assert!(pubs.iter().any(|(t, _)| t == "APK.audio/Discovery/dante/_flow/Stagebox/rx-from-Desk"));

        st.record_dante(snapshot(false, false));
        st.dante_flow_publications();
        let deaths = st.reap_dead();
        assert_eq!(deaths.len(), 1);
        assert!(
            deaths[0].topics.contains(&"APK.audio/Discovery/dante/_flow/Stagebox/rx-from-Desk".to_string()),
            "the death erases the flow exactly like the device's other topics"
        );
        // Already erased by the death: the diff only has the summary left to say.
        let after = st.dante_flow_publications();
        assert_eq!(after.len(), 1, "{after:?}");
        assert_eq!(after[0].0, crate::dante::FLOWS_SUMMARY_TOPIC);
        assert_eq!(after[0].1, b"[]".to_vec());
        assert_eq!(st.get_counters().dante_flows, 0);
    }

    /// Routing prefers the controller's whole matrix once it has been heard;
    /// events refresh the device they name and log what is news.
    #[test]
    fn test_dante_routing_and_events() {
        let mut st = test_state(120);
        st.record_dante(snapshot(true, false));
        assert_eq!(st.dante_json(now_secs())["routing_source"], "device_snapshots");

        let routes = crate::dante::parse_routes(&serde_json::json!([
            {"rx_device": "Stagebox", "rx_channel": 1, "rx_channel_name": "Out L",
             "tx_device": "Desk", "tx_channel_name": "Main L", "status": "connected_multicast"},
            {"rx_device": "Stagebox", "rx_channel": 2, "rx_channel_name": "Out R",
             "tx_device": "", "tx_channel_name": "", "status": "none"},
        ]))
        .unwrap();
        age_dante(&mut st, 100);
        let out = st.record_dante(DanteMsg::Routing { routes: Some(routes), retained: false });
        assert!(out.evidence);
        assert!(now_secs() - st.dante_devices["Stagebox"].last_seen < 5, "a named receiver was refreshed");
        let v = st.dante_json(now_secs());
        assert_eq!(v["routing_source"], "routing_topic");
        assert_eq!(v["summary"]["total"], 1, "an empty rx channel is not a subscription");
        assert_eq!(st.get_counters().dante_subscriptions, 1);
        assert!(st.events.iter().any(|e| e.summary.starts_with("Dante routing: 1 subscription")));

        let ev = serde_json::json!({"kind": "subscription_changed", "device": "Stagebox", "ts": 1});
        assert!(st.record_dante(DanteMsg::Event { event: ev, retained: false }).evidence);
        assert_eq!(st.dante_events.len(), 1);
        assert!(st.events.iter().any(|e| e.summary == "Dante subscription_changed on 'Stagebox'"));
        let meter = serde_json::json!({"kind": "metering", "device": "Stagebox"});
        let logged = st.events.len();
        st.record_dante(DanteMsg::Event { event: meter, retained: false });
        assert_eq!(st.events.len(), logged, "metering is evidence, not news");

        // Status carries it all.
        let snap = st.status_snapshot_json();
        assert_eq!(snap["engine"]["stats"]["dante_devices"], 1);
        assert_eq!(snap["dante"]["devices"][0]["name"], "Stagebox");
    }

    /// THE BENCH AFTER DHCP: the 33210A holds .152, the Metro16 moved to .164
    /// but the controller still lists .152 first and its clock was heard from
    /// .152. Two boxes, two rows — the generator's row carries nothing Dante.
    #[test]
    fn test_a_shared_ip_does_not_merge_two_boxes() {
        let mut st = state_with_arp(&[("44.44.44.152", AGILENT_MAC), ("44.44.44.164", DANTE_MAC)]);
        st.record_device(agilent_at("44.44.44.152"));
        st.record_dante(metro16_snapshot(&["44.44.44.152", "44.44.44.164"]));
        dante_mdns(&mut st, "44.44.44.152", 100);
        dante_mdns(&mut st, "44.44.44.164", 1);
        dante_clock(&mut st, "44.44.44.152");

        let roster = st.roster(now_secs(), st.presence_ttl());
        assert_eq!(roster.len(), 2, "{roster:#?}");
        let generator = roster.iter().find(|r| r.mac.as_deref() == Some(AGILENT_MAC)).unwrap();
        assert_eq!(generator.address, "44.44.44.152");
        assert_eq!(generator.name, "Agilent Technologies 33210A");
        assert!(generator.address_current && generator.is_online);
        assert!(generator.services.iter().all(|s| s.wire == "visa"), "no Dante evidence on the generator: {:?}", generator.services);

        let metro = roster.iter().find(|r| r.mac.as_deref() == Some(DANTE_MAC)).unwrap();
        assert_eq!(metro.address, "44.44.44.164");
        assert_eq!(metro.name, "Metro16-DANTE2AVB");
        assert!(metro.address_current && metro.is_online);
        assert!(metro.services.iter().any(|s| s.wire == "dante"));
        let ptp = metro.services.iter().find(|s| s.wire == "ptp").expect("its own clock, on its own row");
        assert!(ptp.stale, "heard from .152, which is not its address any more");
    }

    /// TWO MACS AT ONE IP OVER TIME ARE TWO ROWS. A clock whose EUI-64 names
    /// box X was heard at .152; ARP now puts box Y there. And an mDNS
    /// announcement heard at .152 before Y arrived is X's, so Y does not get it.
    #[test]
    fn test_two_macs_at_one_ip_over_time_are_two_rows() {
        let mut st = state_with_arp(&[("44.44.44.152", DANTE_MAC)]);
        dante_clock(&mut st, "44.44.44.152");
        st.record_mdns(&MdnsDiscovered {
            service_type: "_airplay._tcp".to_string(),
            plugin_token: "appletv".to_string(),
            device_name: "Old Box".to_string(),
            source_ip: "44.44.44.152".to_string(),
        });
        for e in st.mdns_services.values_mut() {
            e.last_seen = now_secs() - 20;
        }
        // DHCP hands .152 to the generator.
        st.observe_arp([("44.44.44.152".to_string(), AGILENT_MAC.to_string())].into(), now_secs() - 10);
        st.record_device(agilent_at("44.44.44.152"));

        let roster = st.roster(now_secs(), st.presence_ttl());
        assert_eq!(roster.len(), 2, "{roster:#?}");
        let generator = roster.iter().find(|r| r.mac.as_deref() == Some(AGILENT_MAC)).unwrap();
        assert!(generator.services.iter().all(|s| s.wire == "visa"), "{:?}", generator.services);
        assert_eq!(generator.name, "Agilent Technologies 33210A");
        let old = roster.iter().find(|r| r.mac.as_deref() == Some(DANTE_MAC)).unwrap();
        assert_eq!(old.address, "44.44.44.152");
        assert!(!old.is_online && !old.address_current, "last-known, not current");
    }

    /// DANTE ADDRESS FOLLOWS THE LIVE SOURCE, not the head of the list.
    #[test]
    fn test_dante_address_follows_the_live_source() {
        let mut st = state_with_arp(&[]);
        st.record_dante(metro16_snapshot(&["44.44.44.152", "44.44.44.164"]));
        let e = st.dante_devices.values().next().unwrap().clone();
        assert_eq!(
            st.dante_current_address(&e, now_secs()),
            Some(("44.44.44.152".to_string(), false)),
            "with nothing heard, the list is only a last-known hint"
        );
        dante_mdns(&mut st, "44.44.44.164", 1);
        assert_eq!(st.dante_current_address(&e, now_secs()), Some(("44.44.44.164".to_string(), true)));
        let json = st.dante_json(now_secs());
        assert_eq!(json["devices"][0]["address"], "44.44.44.164");
        assert_eq!(json["devices"][0]["address_current"], true);
        // ARP naming the MAC settles it outright.
        st.observe_arp([("44.44.44.170".to_string(), DANTE_MAC.to_string())].into(), now_secs());
        assert_eq!(st.dante_current_address(&e, now_secs()), Some(("44.44.44.170".to_string(), true)));
    }

    /// Past VERIFIED_TTL_SECS an instrument is not online and its address is
    /// last-known — in the roster and in the counters.
    #[test]
    fn test_an_instrument_past_the_verified_ttl_is_history() {
        let mut st = state_with_arp(&[]);
        let mut dev = agilent_at("44.44.44.152");
        dev.last_seen = now_secs() - VERIFIED_TTL_SECS - 1;
        st.record_device(dev);
        let roster = st.roster(now_secs(), st.presence_ttl());
        assert_eq!(roster.len(), 1);
        assert!(!roster[0].is_online && !roster[0].address_current);
        assert_eq!(st.get_counters().online_devices, 0);
        assert_eq!(st.status_snapshot_json()["devices"][0]["is_online"], false);
    }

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

    fn usb_port(name: &str, serial: &str) -> SerialPort {
        SerialPort {
            name: name.to_string(),
            dev_path: format!("/dev/{name}"),
            kind: "usb-serial".to_string(),
            usb_key: Some(format!("0403:6001:{serial}")),
            usb_sysfs_id: Some("1-2".to_string()),
            manufacturer: Some("FTDI".to_string()),
            product: Some("FT232R USB UART".to_string()),
            serial: Some(serial.to_string()),
            ..Default::default()
        }
    }

    #[test]
    fn test_serial_plug_and_unplug() {
        let mut st = DiscoveryState::new(8120, "127.0.0.1".into(), 1883, 30, 300, 120, "x".into());
        let dev = UsbDevice { key: "0403:6001:A1".into(), sysfs_id: "1-2".into(), vendor_id: "0403".into(), product_id: "6001".into(), ..Default::default() };

        // First scan: an inventory, not a plug event per port.
        let c = st.record_serial_at(SerialScan { ports: vec![usb_port("ttyUSB0", "A1")], usb: vec![dev.clone()] }, 100);
        assert_eq!(c.plugged_ports.len(), 1);
        assert!(st.events[0].summary.starts_with("Serial inventory: 1 port(s) [ttyUSB0]"));

        // The same reading again changes nothing.
        let c = st.record_serial_at(SerialScan { ports: vec![usb_port("ttyUSB0", "A1")], usb: vec![dev.clone()] }, 102);
        assert!(c.is_empty());
        assert_eq!(st.serial_ports.values().next().unwrap().first_seen, 100);

        // A DIFFERENT adapter on ttyUSB0 is a different port: one death, one plug.
        let c = st.record_serial_at(SerialScan { ports: vec![usb_port("ttyUSB0", "B2")], usb: vec![dev.clone()] }, 104);
        assert_eq!(c.plugged_ports.len(), 1);
        assert_eq!(c.deaths.len(), 1);
        assert_eq!(c.deaths[0].orphaned_service, None, "a port is still there");

        // Everything unplugged: the last port orphans the plugin.
        let c = st.record_serial_at(SerialScan::default(), 106);
        assert_eq!(c.deaths.len(), 2);
        let port_death = c.deaths.iter().find(|d| d.kind == "serial").unwrap();
        assert_eq!(port_death.orphaned_service.as_deref(), Some("serial_com"));
        assert_eq!(port_death.topics, vec!["APK.audio/Discovery/serial_com/ttyUSB0|0403:6001:B2"]);
        assert!(st.serial_ports.is_empty() && st.usb_devices.is_empty());
        assert_eq!(st.deaths.len(), 3);
    }
}
