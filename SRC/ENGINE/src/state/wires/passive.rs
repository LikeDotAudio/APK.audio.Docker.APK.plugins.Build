// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The passive listeners' records: mDNS, SAP, Plugin-PING and the VISA bus.

use serde::{Deserialize, Serialize};

use crate::mdns::MdnsDiscovered;
use crate::ping::PingSeen;
use crate::sap::SapDiscovered;
use crate::scanner::DiscoveredDevice;
use crate::state::{now_secs, DiscoveryState};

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
pub struct PingHostEntry {
    pub host: PingSeen,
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

impl DiscoveryState {
    pub fn record_sap(&mut self, sap: &SapDiscovered) {
        let now = now_secs();
        let key = format!("{}:{}", sap.source_ip, sap.session_name);
        let preview = sap.payload.lines().take(5).collect::<Vec<&str>>().join("\n");
        let (entry, seen) = self.sap_sessions.see_with(key, || SapSessionEntry {
            session_name: sap.session_name.clone(),
            source_ip: sap.source_ip.clone(),
            payload_preview: preview,
            first_seen: now,
            last_seen: now,
        });
        entry.last_seen = now;
        self.note_seen(&seen, "announced again on SAP");
    }

    /// One host Plugin-PING says answered its echo. A REPORTED thing: it dies
    /// with Plugin-PING or after PING_TTL_SECS unsaid (`reap_reported`).
    pub fn record_ping(&mut self, host: PingSeen) {
        let now = now_secs();
        let (entry, seen) = self.ping_hosts.see_with(host.ip.clone(), || PingHostEntry {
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
        self.note_seen(&seen, "Plugin-PING says it answers its echo again");
    }

    /// Record one mDNS sighting; true when it is NEWS — a service, name or
    /// source this engine was not already holding (first sighting, or back
    /// after it died).
    pub fn record_mdns(&mut self, mdns: &MdnsDiscovered) -> bool {
        let now = now_secs();
        let key = format!("{}:{}:{}", mdns.plugin_token, mdns.device_name, mdns.source_ip);
        let (entry, seen) = self.mdns_services.see_with(key, || MdnsServiceEntry {
            service_type: mdns.service_type.clone(),
            plugin_token: mdns.plugin_token.clone(),
            device_name: mdns.device_name.clone(),
            source_ip: mdns.source_ip.clone(),
            first_seen: now,
            last_seen: now,
        });
        entry.last_seen = now;
        self.note_seen(&seen, "announced again on mDNS");
        seen.news
    }

    pub fn record_device(&mut self, dev: DiscoveredDevice) {
        let seen = self.devices.see(dev.id.clone(), dev);
        self.note_seen(&seen, "answered the scanner as itself");
    }

    /// ── THE SCANNER'S PASS, folded in. Every device it verifies is seen.
    /// One it no longer verifies is NOT dropped (that was a death with no
    /// grave): it is shown offline and dies by `device_ttl` unless it answers
    /// as itself again — the same rule as an agent's `stale` before a rescan.
    pub fn sync_devices(&mut self, verified: std::collections::HashMap<String, DiscoveredDevice>) {
        for (key, row) in self.devices.iter_mut() {
            if !verified.contains_key(key) {
                row.is_online = false;
            }
        }
        for (key, dev) in verified {
            let seen = self.devices.see(key, dev);
            self.note_seen(&seen, "answered the scanner as itself");
        }
    }
}
