// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Every kind the engine discovers, as a `Discovered`: one block each, in the
//! order of the rule book's list. The words here are the words the graveyard
//! shows.

use std::collections::BTreeMap;
use std::ops::{Deref, DerefMut};

use serde::{Deserialize, Serialize};

use super::model::{Discovered, KnownBy};
use crate::bus_topics::presence_topic;
use crate::dante::DanteDeviceEntry;
use crate::scanner::DiscoveredDevice;
use crate::state::{
    serial_label, usb_label, HardwareEntry, MdnsServiceEntry, MidiPortEntry, PingHostEntry, PtpClockEntry,
    RavennaStreamEntry, SapSessionEntry, SerialPortEntry, UsbDeviceEntry,
};

/// Plugin-PTP restates every clock each `heartbeat_s` (30 s, its config.ini);
/// three missed restatements is gone.
pub const PTP_PLUGIN_TTL_SECS: u64 = 90;

/// Plugin-NIC restates every 10 s, Plugin-BLUETOOTH every 5 s, Plugin-WIFI
/// every 30 s (each one's config.ini): three of the slowest.
pub const HARDWARE_TTL_SECS: u64 = 90;

// ── LAN instruments: the scanner probes them ─────────────────────────────────
impl Discovered for DiscoveredDevice {
    fn kind(&self) -> String {
        "device".into()
    }
    fn protocol(&self) -> String {
        self.protocol.clone()
    }
    fn label(&self) -> String {
        format!("{} {}", self.make, self.model).trim().to_string()
    }
    fn address(&self) -> String {
        self.ip.clone()
    }
    fn known_by(&self) -> KnownBy {
        KnownBy::Probed
    }
    fn first_seen(&self) -> u64 {
        self.first_seen
    }
    fn verified_at(&self) -> u64 {
        self.last_seen
    }
    fn stamp(&mut self, now: u64) {
        self.last_seen = now;
    }
    /// The one presence topic this device owns, named by the D2 contract — the
    /// derivation `report_device` publishes under. The VISA device tree is the
    /// hunter's, and this engine does not write into it.
    fn owned_topics(&self) -> Vec<String> {
        vec![presence_topic(&self.protocol, &crate::reporter::presence_device_id(self))]
    }
    fn silence(&self, silent: u64, ttl: u64) -> String {
        format!("unreachable at {}:{} for {silent}s (TTL {ttl}s)", self.ip, self.port)
    }
}

// ── Serial / USB instruments: the VISA agent reports them ───────────────────
/// A serial or USB VISA instrument: the same record as a LAN one, a different
/// kind of thing — the engine may not open its port, so only the agent vouches.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SerialInstrument(pub DiscoveredDevice);

impl Deref for SerialInstrument {
    type Target = DiscoveredDevice;
    fn deref(&self) -> &DiscoveredDevice {
        &self.0
    }
}

impl DerefMut for SerialInstrument {
    fn deref_mut(&mut self) -> &mut DiscoveredDevice {
        &mut self.0
    }
}

impl Discovered for SerialInstrument {
    fn kind(&self) -> String {
        crate::state::wires::visa_serial::SERIAL_KIND.into()
    }
    fn protocol(&self) -> String {
        "visa".into()
    }
    fn label(&self) -> String {
        self.0.label()
    }
    fn address(&self) -> String {
        self.ip.clone()
    }
    fn known_by(&self) -> KnownBy {
        KnownBy::Reported { agent: "visa".into() }
    }
    fn first_seen(&self) -> u64 {
        self.first_seen
    }
    fn verified_at(&self) -> u64 {
        self.last_seen
    }
    fn stamp(&mut self, now: u64) {
        self.last_seen = now;
    }
    /// None: the document is the VISA agent's tree.
    fn owned_topics(&self) -> Vec<String> {
        Vec::new()
    }
    fn silence(&self, silent: u64, ttl: u64) -> String {
        format!("the VISA agent has not re-verified it for {silent}s (TTL {ttl}s)")
    }
    /// Keyed by topic on the table, buried by its identity.
    fn grave_id(&self, _key: &str) -> String {
        self.id.clone()
    }
    fn can_probe(&self) -> bool {
        false
    }
}

// ── mDNS services: the sniffer hears them ────────────────────────────────────
impl Discovered for MdnsServiceEntry {
    fn kind(&self) -> String {
        "mdns".into()
    }
    fn protocol(&self) -> String {
        self.plugin_token.clone()
    }
    fn label(&self) -> String {
        format!("{} ({})", self.device_name, self.service_type)
    }
    fn address(&self) -> String {
        self.source_ip.clone()
    }
    fn known_by(&self) -> KnownBy {
        KnownBy::Heard
    }
    fn first_seen(&self) -> u64 {
        self.first_seen
    }
    fn verified_at(&self) -> u64 {
        self.last_seen
    }
    fn stamp(&mut self, now: u64) {
        self.last_seen = now;
    }
    fn owned_topics(&self) -> Vec<String> {
        vec![presence_topic(&self.plugin_token, &self.device_name)]
    }
    fn silence(&self, silent: u64, ttl: u64) -> String {
        format!("no mDNS announcement for {silent}s (TTL {ttl}s)")
    }
    fn plugin(&self) -> Option<String> {
        Some(self.plugin_token.clone())
    }
}

// ── PTP clocks: the sniffer hears them ──────────────────────────────────────
impl Discovered for PtpClockEntry {
    fn kind(&self) -> String {
        "ptp".into()
    }
    fn protocol(&self) -> String {
        "ptp".into()
    }
    fn label(&self) -> String {
        format!("clock {} (domain {})", self.clock_identity, self.domain)
    }
    fn address(&self) -> String {
        self.source_ip.clone()
    }
    fn known_by(&self) -> KnownBy {
        KnownBy::Heard
    }
    fn first_seen(&self) -> u64 {
        self.first_seen
    }
    fn verified_at(&self) -> u64 {
        self.last_seen
    }
    fn stamp(&mut self, now: u64) {
        self.last_seen = now;
    }
    fn owned_topics(&self) -> Vec<String> {
        vec![presence_topic("ptp", &format!("ptp:{}", self.clock_identity))]
    }
    fn silence(&self, silent: u64, ttl: u64) -> String {
        format!("no PTP packet for {silent}s (TTL {ttl}s)")
    }
    fn plugin(&self) -> Option<String> {
        Some("ptp".into())
    }
}

// ── SAP sessions: the sniffer hears them ────────────────────────────────────
impl Discovered for SapSessionEntry {
    fn kind(&self) -> String {
        "sap".into()
    }
    fn protocol(&self) -> String {
        "sap".into()
    }
    fn label(&self) -> String {
        format!("session '{}'", self.session_name)
    }
    fn address(&self) -> String {
        self.source_ip.clone()
    }
    fn known_by(&self) -> KnownBy {
        KnownBy::Heard
    }
    fn first_seen(&self) -> u64 {
        self.first_seen
    }
    fn verified_at(&self) -> u64 {
        self.last_seen
    }
    fn stamp(&mut self, now: u64) {
        self.last_seen = now;
    }
    fn owned_topics(&self) -> Vec<String> {
        vec![presence_topic("sap", &format!("sap:{}", self.source_ip))]
    }
    fn silence(&self, silent: u64, ttl: u64) -> String {
        format!("no SAP announcement for {silent}s (TTL {ttl}s)")
    }
    fn plugin(&self) -> Option<String> {
        Some("sap".into())
    }
}

// ── Dante devices: the controller reports them ──────────────────────────────
// Their death is judged by `reap_dead` (online flag, and evidence from three
// wires — `dante_freshness`), not by a plain TTL; this block says what they
// are and what they leave behind.
impl Discovered for DanteDeviceEntry {
    fn kind(&self) -> String {
        "dante".into()
    }
    fn protocol(&self) -> String {
        "dante".into()
    }
    fn label(&self) -> String {
        let what = format!("{} {}", self.manufacturer, self.model).trim().to_string();
        if what.is_empty() {
            format!("Dante device '{}'", self.name)
        } else {
            format!("Dante device '{}' ({what})", self.name)
        }
    }
    fn address(&self) -> String {
        self.primary_address().unwrap_or("").to_string()
    }
    fn known_by(&self) -> KnownBy {
        KnownBy::Reported { agent: "dante".into() }
    }
    fn first_seen(&self) -> u64 {
        self.first_seen
    }
    fn verified_at(&self) -> u64 {
        self.last_seen
    }
    fn stamp(&mut self, now: u64) {
        self.last_seen = now;
    }
    fn owned_topics(&self) -> Vec<String> {
        DanteDeviceEntry::owned_topics(self)
    }
    fn plugin(&self) -> Option<String> {
        Some("dante".into())
    }
    /// A box the controller holds online; one it says left is not a reason.
    fn serves(&self, _now: u64) -> bool {
        self.online
    }
}

// ── Serial ports and USB devices: the kernel's sysfs ─────────────────────────
impl Discovered for SerialPortEntry {
    fn kind(&self) -> String {
        "serial".into()
    }
    fn protocol(&self) -> String {
        crate::serial::SERVICE.into()
    }
    fn label(&self) -> String {
        serial_label(&self.port)
    }
    fn address(&self) -> String {
        "—".into()
    }
    fn known_by(&self) -> KnownBy {
        KnownBy::Probed
    }
    fn first_seen(&self) -> u64 {
        self.first_seen
    }
    fn verified_at(&self) -> u64 {
        self.last_seen
    }
    fn stamp(&mut self, now: u64) {
        self.last_seen = now;
    }
    /// Nothing retained: the engine says no presence for ports (coordinator/serial.rs).
    fn owned_topics(&self) -> Vec<String> {
        Vec::new()
    }
    fn plugin(&self) -> Option<String> {
        Some(crate::serial::SERVICE.into())
    }
    fn can_probe(&self) -> bool {
        false
    }
}

impl Discovered for UsbDeviceEntry {
    fn kind(&self) -> String {
        "usb".into()
    }
    fn protocol(&self) -> String {
        "usb".into()
    }
    fn label(&self) -> String {
        let d = &self.device;
        format!("{} (USB {}:{} at {})", usb_label(d), d.vendor_id, d.product_id, d.sysfs_id)
    }
    fn address(&self) -> String {
        "—".into()
    }
    fn known_by(&self) -> KnownBy {
        KnownBy::Probed
    }
    fn first_seen(&self) -> u64 {
        self.first_seen
    }
    fn verified_at(&self) -> u64 {
        self.last_seen
    }
    fn stamp(&mut self, now: u64) {
        self.last_seen = now;
    }
    fn owned_topics(&self) -> Vec<String> {
        Vec::new()
    }
    fn can_probe(&self) -> bool {
        false
    }
}

// ── MIDI ports: Plugin-MIDI reports them ─────────────────────────────────────
impl Discovered for MidiPortEntry {
    fn kind(&self) -> String {
        "midi".into()
    }
    fn protocol(&self) -> String {
        "midi".into()
    }
    fn label(&self) -> String {
        let name = if self.name.is_empty() { self.key.as_str() } else { self.name.as_str() };
        format!("MIDI {} port '{name}'", self.direction)
    }
    fn address(&self) -> String {
        self.key.clone()
    }
    fn known_by(&self) -> KnownBy {
        KnownBy::Reported { agent: "midi".into() }
    }
    fn first_seen(&self) -> u64 {
        self.first_seen
    }
    fn verified_at(&self) -> u64 {
        self.last_seen
    }
    fn stamp(&mut self, now: u64) {
        self.last_seen = now;
    }
    /// None: the port's leaves and presence document are Plugin-MIDI's.
    fn owned_topics(&self) -> Vec<String> {
        Vec::new()
    }
    fn plugin(&self) -> Option<String> {
        Some("midi".into())
    }
    /// Midi Through is the kernel's loopback, always there: never a reason.
    fn serves(&self, _now: u64) -> bool {
        !self.name.is_empty() && !crate::midi_bus::is_through(&self.name)
    }
    fn can_probe(&self) -> bool {
        false
    }
}

// ── RAVENNA streams: Plugin-RAVENNA reports them ─────────────────────────────
impl Discovered for RavennaStreamEntry {
    fn kind(&self) -> String {
        "ravenna".into()
    }
    fn protocol(&self) -> String {
        "ravenna".into()
    }
    fn label(&self) -> String {
        format!("RAVENNA stream '{}' on {}", self.stream, self.host)
    }
    fn address(&self) -> String {
        self.fields.get("destination").cloned().unwrap_or_else(|| self.host.replace("_local", ".local"))
    }
    fn known_by(&self) -> KnownBy {
        KnownBy::Reported { agent: "ravenna".into() }
    }
    fn first_seen(&self) -> u64 {
        self.first_seen
    }
    fn verified_at(&self) -> u64 {
        self.last_seen
    }
    fn stamp(&mut self, now: u64) {
        self.last_seen = now;
    }
    fn owned_topics(&self) -> Vec<String> {
        Vec::new()
    }
    fn silence(&self, silent: u64, ttl: u64) -> String {
        format!("Plugin-RAVENNA stopped restating it: not said for {silent}s (TTL {ttl}s)")
    }
    fn plugin(&self) -> Option<String> {
        Some("ravenna".into())
    }
    /// Restated inside the TTL — what the tab calls live.
    fn serves(&self, now: u64) -> bool {
        now.saturating_sub(self.last_seen) <= crate::ravenna_bus::STREAM_TTL_SECS
    }
    fn can_probe(&self) -> bool {
        false
    }
}

// ── Plugin-PTP's clocks (Layer 2 / gPTP): Plugin-PTP reports them ───────────
/// One clock Plugin-PTP heard: its leaves as last said.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PluginPtpClock {
    /// The topic segment it is filed under.
    pub seg: String,
    pub leaves: BTreeMap<String, String>,
    pub first_seen: u64,
    pub last_seen: u64,
}

impl Discovered for PluginPtpClock {
    fn kind(&self) -> String {
        "ptp-plugin".into()
    }
    fn protocol(&self) -> String {
        "ptp".into()
    }
    fn label(&self) -> String {
        let id = self.leaves.get("clock_id").map(String::as_str).unwrap_or(self.seg.as_str());
        let domain = self.leaves.get("domain").map(String::as_str).unwrap_or("?");
        format!("clock {id} (domain {domain}, heard by Plugin-PTP)")
    }
    fn address(&self) -> String {
        "L2 · Plugin-PTP".into()
    }
    fn known_by(&self) -> KnownBy {
        KnownBy::Reported { agent: "ptp".into() }
    }
    fn first_seen(&self) -> u64 {
        self.first_seen
    }
    fn verified_at(&self) -> u64 {
        self.last_seen
    }
    fn stamp(&mut self, now: u64) {
        self.last_seen = now;
    }
    fn owned_topics(&self) -> Vec<String> {
        Vec::new()
    }
    fn silence(&self, silent: u64, ttl: u64) -> String {
        format!("Plugin-PTP stopped restating it: not said for {silent}s (TTL {ttl}s)")
    }
    fn plugin(&self) -> Option<String> {
        Some("ptp".into())
    }
    fn can_probe(&self) -> bool {
        false
    }
}

// ── NICs, Wi-Fi and Bluetooth: Plugin-NIC / -WIFI / -BLUETOOTH report them ───
impl Discovered for HardwareEntry {
    fn kind(&self) -> String {
        self.proto.clone()
    }
    fn protocol(&self) -> String {
        self.proto.clone()
    }
    fn label(&self) -> String {
        let name = self.fields.get("name").or_else(|| self.fields.get("ssid")).map(String::as_str).unwrap_or(self.key.as_str());
        format!("{} {} '{name}'", self.proto, self.family.trim_end_matches('s'))
    }
    fn address(&self) -> String {
        self.key.clone()
    }
    fn known_by(&self) -> KnownBy {
        KnownBy::Reported { agent: self.proto.clone() }
    }
    fn first_seen(&self) -> u64 {
        self.first_seen
    }
    fn verified_at(&self) -> u64 {
        self.last_seen
    }
    fn stamp(&mut self, now: u64) {
        self.last_seen = now;
    }
    fn owned_topics(&self) -> Vec<String> {
        Vec::new()
    }
    /// A Bluetooth peer going quiet LEFT — its plugin stops restating a peer
    /// it has not heard within `peer_expire_s`. Not a failure, and not worded
    /// as one; the same for a Wi-Fi network out of range.
    fn silence(&self, silent: u64, ttl: u64) -> String {
        match (self.proto.as_str(), self.family.as_str()) {
            ("bluetooth", "peers") => format!("left: Plugin-BLUETOOTH no longer hears it nearby (not said for {silent}s, TTL {ttl}s)"),
            ("wifi", "networks") => format!("left: Plugin-WIFI no longer hears this network (not said for {silent}s, TTL {ttl}s)"),
            ("nic", "neighbors") | ("nic", "partners") => format!("left: Plugin-NIC no longer sees it on the link (not said for {silent}s, TTL {ttl}s)"),
            (p, _) => format!("Plugin-{} stopped restating it: not said for {silent}s (TTL {ttl}s)", p.to_ascii_uppercase()),
        }
    }
    fn can_probe(&self) -> bool {
        false
    }
}

// ── Hosts that answer ping: Plugin-PING reports them ────────────────────────
impl Discovered for PingHostEntry {
    fn kind(&self) -> String {
        "ping".into()
    }
    fn protocol(&self) -> String {
        "ping".into()
    }
    fn label(&self) -> String {
        match &self.host.hostname {
            Some(h) => format!("host {} ({h})", self.host.ip),
            None => format!("host {}", self.host.ip),
        }
    }
    fn address(&self) -> String {
        self.host.ip.clone()
    }
    fn known_by(&self) -> KnownBy {
        KnownBy::Reported { agent: "ping".into() }
    }
    fn first_seen(&self) -> u64 {
        self.first_seen
    }
    fn verified_at(&self) -> u64 {
        self.last_seen
    }
    fn stamp(&mut self, now: u64) {
        self.last_seen = now;
    }
    fn owned_topics(&self) -> Vec<String> {
        Vec::new()
    }
    fn silence(&self, silent: u64, ttl: u64) -> String {
        format!("no longer answers Plugin-PING's echo: not said for {silent}s (TTL {ttl}s)")
    }
    /// Never probed by the Resurrect button: Plugin-PING is the one that pings.
    fn can_probe(&self) -> bool {
        false
    }
}
