// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The DiscoveryState struct, its constructor, and the host's network reading.

use std::collections::{BTreeMap, HashMap};

use crate::dante::{DanteDeviceEntry, DanteRoute};
use crate::launcher::PluginStatusSnapshot;
use crate::net_utils::{list_host_ips, read_arp_macs};
use crate::scanner::{parse_arp_table, DiscoveredDevice};
use crate::state::lifecycle::{AgentPulses, LiveTable, PluginPtpClock, ReportedDocs, RetainedMirror, SerialInstrument};
use crate::state::{
    now_secs, DeathRecord, DiscoveryEventEntry, HardwareEntry, MdnsServiceEntry, MidiPortEntry, PingHostEntry, PtpClockEntry,
    RavennaStreamEntry, SapSessionEntry, SerialPortEntry, UsbDeviceEntry,
};

/// A live table keyed by text (`state/lifecycle/`).
pub type Live<T> = LiveTable<String, T>;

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
    /// The supervised plugins raised as `always-on` (never orphaned by a death).
    /// The launcher's to decide: the coordinator copies `Launcher::always_on`
    /// here at boot and whenever an incoming/api changes a declaration.
    pub always_on: std::collections::BTreeSet<String>,

    pub sweep_in_progress: bool,
    pub last_sweep_at: Option<u64>,
    pub sweep_count: u64,

    pub host_ips: Vec<String>,
    pub arp_entries_count: usize,

    // ── THE LIVE TABLES. Every one is a `LiveTable` (`state/lifecycle/`): a
    // thing leaves one only by dying, through `bury`, into the graveyard.
    pub devices: Live<DiscoveredDevice>,
    pub mdns_services: Live<MdnsServiceEntry>,
    pub ptp_clocks: Live<PtpClockEntry>,
    pub sap_sessions: Live<SapSessionEntry>,
    /// Hosts that answered Plugin-PING's echo, keyed by address.
    pub ping_hosts: Live<PingHostEntry>,
    /// ── SERIAL INSTRUMENTS, BUILT FROM THE VISA AGENT'S `Discovery/visa/+/record`
    /// (`state/wires/reported.rs`), keyed by the thing's status topic.
    /// Their own map because `devices` is the sweep's, overwritten whole at
    /// the end of every pass — a row put there would last one pass.
    pub serial_instruments: Live<SerialInstrument>,
    /// ── THE SERIAL WIRE: this machine's own ports and USB bus, read out of
    /// sysfs by `serial.rs`. Keyed by `serial_port_key` / `UsbDevice::key`.
    pub serial_ports: Live<SerialPortEntry>,
    pub usb_devices: Live<UsbDeviceEntry>,
    pub serial_scans: u64,
    pub serial_last_scan: Option<u64>,
    /// ── MIDI PORTS, BUILT FROM `Discovery/midi/+/record`, keyed `{Input|Output}/Dev{n}`
    /// (`extra.midi.ports`).
    pub midi_ports: Live<MidiPortEntry>,
    /// Plugin-MIDI's presence documents, keyed by topic. They outlive the port.
    pub midi_presence: RetainedMirror<String, serde_json::Value>,
    /// ── NETWORK CARDS, WI-FI AND BLUETOOTH, BUILT FROM `Discovery/{nic,lldp,wifi,bluetooth}/+/record`
    /// (`extra.nicInterface` … `extra.bluetoothPeer`), keyed (proto, family, key).
    /// `last_seen` is the agent's last proof.
    pub hardware: LiveTable<(String, String, String), HardwareEntry>,
    /// ── RAVENNA STREAMS, BUILT FROM `Discovery/ravenna/+/record` (`extra.ravenna.streams`),
    /// keyed `{host}/{stream}`. `last_seen` is the agent's last proof.
    pub ravenna_streams: Live<RavennaStreamEntry>,
    /// Host segment → its presence topic.
    pub ravenna_host_presence: RetainedMirror<String, String>,
    /// Plugin-RAVENNA's presence documents, keyed by topic.
    pub ravenna_presence: RetainedMirror<String, serde_json::Value>,
    /// ── CLOCKS PLUGIN-PTP HEARD, BUILT FROM `Discovery/ptp/+/record` (`extra.ptp`),
    /// keyed by the clock's segment, in the leaf names `ptp/view.rs` draws.
    pub ptp_plugin_clocks: Live<PluginPtpClock>,
    /// ── WHAT THE AGENTS SAID ABOUT EVERY REPORTED THING: its status, record
    /// and proof (`discovery_bus.rs`), and which rows above it is. Not a live
    /// table — a mirror of the bus (`state/lifecycle/reported.rs`).
    pub reported: ReportedDocs,
    /// ── WHICH REPORTING AGENTS ARE ALIVE: each plugin's `incoming/telemetry`
    /// pulse (`agent_bus.rs`). A reported thing dies with its agent.
    pub agents: AgentPulses,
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
    pub dante_devices: Live<DanteDeviceEntry>,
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
    /// What the engine last published under `Discovery/_engine/setup/`, topic →
    /// payload, so a setup goes out only when it changed and one whose device
    /// died is erased exactly once. See `setup_publications`.
    pub setup_published: BTreeMap<String, String>,
    /// When every live setup was last re-sent whole — see `setup_resend_due`.
    pub setup_resent_at: u64,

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
            always_on: std::collections::BTreeSet::new(),
            sweep_in_progress: false,
            last_sweep_at: None,
            sweep_count: 0,
            host_ips: Vec::new(),
            arp_entries_count: 0,
            devices: LiveTable::new(),
            mdns_services: LiveTable::new(),
            ptp_clocks: LiveTable::new(),
            sap_sessions: LiveTable::new(),
            ping_hosts: LiveTable::new(),
            serial_instruments: LiveTable::new(),
            serial_ports: LiveTable::new(),
            usb_devices: LiveTable::new(),
            serial_scans: 0,
            serial_last_scan: None,
            midi_ports: LiveTable::new(),
            midi_presence: RetainedMirror::new(),
            hardware: LiveTable::new(),
            ravenna_streams: LiveTable::new(),
            ravenna_host_presence: RetainedMirror::new(),
            ravenna_presence: RetainedMirror::new(),
            ptp_plugin_clocks: LiveTable::new(),
            reported: ReportedDocs::new(),
            agents: AgentPulses::new(now_secs()),
            capture_tree: BTreeMap::new(),
            capture_checks: HashMap::new(),
            plugins: Vec::new(),
            events: Vec::new(),
            next_event_id: 1,
            deaths: Vec::new(),
            deaths_total: 0,
            dante_devices: LiveTable::new(),
            dante_routing: Vec::new(),
            dante_routing_at: None,
            dante_events: Vec::new(),
            dante_published_flows: BTreeMap::new(),
            dante_published_flow_summary: None,
            setup_published: BTreeMap::new(),
            setup_resent_at: 0,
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
