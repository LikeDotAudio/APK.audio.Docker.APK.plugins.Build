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
mod trust;
mod events;
mod arp;
mod capture_points;
mod wires;
mod roster;
mod graveyard;
mod looking_for;
mod report;
#[cfg(test)]
mod test_support;

pub use clock::{now_secs, iso_now};
pub use graveyard::model::{DeathRecord, ResurrectOutcome};
pub use roster::model::{DeviceService, BenchDevice};
pub use looking_for::model::{PortProbeTarget, ActiveCirclerTarget, PassiveSnifferTarget, MdnsTargetService, SupervisedPluginTarget, BusSubscriptionTarget, WhatLookingFor};
pub use wires::ptp::model::{PtpClockEntry, PtpClockDetail, PtpTime, ptp_profile, PtpUpdate, PTP_PRESENCE_REFRESH_SECS, ptp_role};
pub use events::DiscoveryEventEntry;
pub use wires::passive::{MdnsServiceEntry, PingHostEntry, SapSessionEntry};
pub use wires::serial::{SerialPortEntry, UsbDeviceEntry, SerialChanges, serial_label, usb_label, topic_segment, serial_port_key};
pub use wires::midi::MidiPortEntry;
pub use wires::ravenna::RavennaStreamEntry;
pub use wires::dante::record::DanteOutcome;
pub use roster::place::is_gateway_bus_resource;
pub use report::counters::DiscoveryCounters;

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

}

