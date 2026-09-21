// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Shared state store and data models for APK Discovery Engine.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::launcher::PluginStatusSnapshot;
use crate::mdns::MdnsDiscovered;
use crate::net_utils::list_host_ips;
use crate::ptp::PtpDiscovered;
use crate::sap::SapDiscovered;
use crate::scanner::{parse_arp_table, DiscoveredDevice};

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn iso_now() -> String {
    let now = now_secs();
    let secs_per_day = 86400;
    let days = now / secs_per_day;
    let rem_secs = now % secs_per_day;
    let hours = rem_secs / 3600;
    let minutes = (rem_secs % 3600) / 60;
    let seconds = rem_secs % 60;

    let mut year = 1970;
    let mut d = days;
    loop {
        let leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
        let days_in_year = if leap { 366 } else { 365 };
        if d < days_in_year {
            break;
        }
        d -= days_in_year;
        year += 1;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
    let days_in_month = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut month = 1;
    for &dim in &days_in_month {
        if d < dim {
            break;
        }
        d -= dim;
        month += 1;
    }
    let day = d + 1;

    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.000Z",
        year, month, day, hours, minutes, seconds
    )
}


/// Serialize an entry and stamp it with how close it is to being declared dead.
/// `alive` is what the dashboard colours on; `expires_in_secs` is the countdown.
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
    pub message_type: String,
    pub version: u8,
    pub source_ip: String,
    pub port: u16,
    pub sequence_id: u16,
    pub first_seen: u64,
    pub last_seen: u64,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhatLookingFor {
    pub active_circler: ActiveCirclerTarget,
    pub passive_sniffers: Vec<PassiveSnifferTarget>,
    pub mdns_registered_services: Vec<MdnsTargetService>,
    pub supervised_plugins: Vec<SupervisedPluginTarget>,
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
    pub plugins: Vec<PluginStatusSnapshot>,

    pub events: Vec<DiscoveryEventEntry>,
    pub next_event_id: u64,

    /// Rolling list of the most recent deaths, newest first.
    pub deaths: Vec<DeathRecord>,
    pub deaths_total: u64,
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
            plugins: Vec::new(),
            events: Vec::new(),
            next_event_id: 1,
            deaths: Vec::new(),
            deaths_total: 0,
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
    }

    pub fn record_ptp(&mut self, ptp: &PtpDiscovered) {
        let now = now_secs();
        let key = format!("{}:{}", ptp.clock_identity, ptp.domain);
        let entry = self.ptp_clocks.entry(key).or_insert_with(|| PtpClockEntry {
            clock_identity: ptp.clock_identity.clone(),
            domain: ptp.domain,
            message_type: ptp.message_type.clone(),
            version: ptp.version,
            source_ip: ptp.source_ip.clone(),
            port: ptp.port,
            sequence_id: ptp.sequence_id,
            first_seen: now,
            last_seen: now,
        });
        entry.last_seen = now;
        entry.message_type = ptp.message_type.clone();
        entry.sequence_id = ptp.sequence_id;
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

    pub fn record_device(&mut self, dev: DiscoveredDevice) {
        self.devices.insert(dev.id.clone(), dev);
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
                let mut topics = vec![format!(
                    "APK.audio/Discovery/{}/{}",
                    d.protocol,
                    crate::reporter::presence_device_id(&d)
                )];
                // The VISA tree the reporter mirrors into goes with it.
                if d.protocol == "visa" && !d.model.is_empty() && !d.serial.is_empty() {
                    let base = format!(
                        "APK.audio/System/Protocols/visa/Device/{}/{}/{}",
                        d.family, d.model, d.serial
                    );
                    for leaf in ["resource", "raw_idn", "connected", "status"] {
                        topics.push(format!("{base}/{leaf}"));
                    }
                }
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

        // ── Who is now serving nothing? ─────────────────────────────────────
        // A supervised plugin whose last live source just died has no reason to
        // keep running; mark the death that orphaned it so the caller can act.
        for rec in records.iter_mut() {
            let token = rec.protocol.clone();
            let still_live = match rec.kind.as_str() {
                "mdns" => self
                    .mdns_services
                    .values()
                    .any(|e| e.plugin_token == token),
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
                    trigger: "mDNS _netaudio-arc / _audinate seen".to_string(),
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
            ],
        }
    }

    pub fn get_counters(&self) -> DiscoveryCounters {
        let online_devices = self.devices.values().filter(|d| d.is_online).count();
        let total_devices = self.devices.len();
        let offline_devices = total_devices.saturating_sub(online_devices);
        let visa_instruments = self.devices.values().filter(|d| d.protocol == "visa").count();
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
        }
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
            .map(|d| with_liveness(d, d.last_seen, device_ttl, now))
            .collect();

        let mut mdns_list: Vec<MdnsServiceEntry> = self.mdns_services.values().cloned().collect();
        mdns_list.sort_by(|a, b| b.last_seen.cmp(&a.last_seen));
        let mdns_json: Vec<serde_json::Value> = mdns_list
            .iter()
            .map(|e| with_liveness(e, e.last_seen, ttl, now))
            .collect();

        let mut ptp_list: Vec<PtpClockEntry> = self.ptp_clocks.values().cloned().collect();
        ptp_list.sort_by(|a, b| b.last_seen.cmp(&a.last_seen));
        let ptp_json: Vec<serde_json::Value> = ptp_list
            .iter()
            .map(|e| with_liveness(e, e.last_seen, ttl, now))
            .collect();

        let mut sap_list: Vec<SapSessionEntry> = self.sap_sessions.values().cloned().collect();
        sap_list.sort_by(|a, b| b.last_seen.cmp(&a.last_seen));
        let sap_json: Vec<serde_json::Value> = sap_list
            .iter()
            .map(|e| with_liveness(e, e.last_seen, ttl, now))
            .collect();

        let online_devices_count = self.devices.values().filter(|d| d.is_online).count();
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
                    "ptp_clocks": self.ptp_clocks.len(),
                    "sap_sessions": self.sap_sessions.len(),
                    "total_plugins": self.plugins.len(),
                    "active_plugins": active_plugins_count,
                    "deaths_total": self.deaths_total,
                    "dying_entries": self.dying_count(),
                }
            },
            "what_looking_for": self.get_what_looking_for(),
            "devices": devices_json,
            "mdns_services": mdns_json,
            "ptp_clocks": ptp_json,
            "sap_sessions": sap_json,
            "plugins": self.plugins,
            "events": self.events,
            "deaths": self.deaths,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            last_seen: 200,
        });

        let counters = state.get_counters();
        assert_eq!(counters.total_devices, 1);
        assert_eq!(counters.online_devices, 1);
        assert_eq!(counters.offline_devices, 0);
        assert_eq!(counters.visa_instruments, 1);
    }

    fn test_state(ttl: u64) -> DiscoveryState {
        DiscoveryState::new(
            8120,
            "127.0.0.1".to_string(),
            1883,
            30,
            300,
            ttl,
            "docker-compose.yml".to_string(),
        )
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
        assert!(d
            .topics
            .iter()
            .any(|t| t == "APK.audio/System/Protocols/visa/Device/Scope/DSO-X/MY123/connected"));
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
}
