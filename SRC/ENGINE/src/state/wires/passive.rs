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

    /// Record one mDNS sighting; true when it is NEWS — a service, name or
    /// source this engine was not already holding (first sighting, or back
    /// after the patrol reaped it).
    pub fn record_mdns(&mut self, mdns: &MdnsDiscovered) -> bool {
        let now = now_secs();
        let key = format!("{}:{}:{}", mdns.plugin_token, mdns.device_name, mdns.source_ip);
        let news = !self.mdns_services.contains_key(&key);
        let entry = self.mdns_services.entry(key).or_insert_with(|| MdnsServiceEntry {
            service_type: mdns.service_type.clone(),
            plugin_token: mdns.plugin_token.clone(),
            device_name: mdns.device_name.clone(),
            source_ip: mdns.source_ip.clone(),
            first_seen: now,
            last_seen: now,
        });
        entry.last_seen = now;
        news
    }

    pub fn record_device(&mut self, dev: DiscoveredDevice) {
        self.devices.insert(dev.id.clone(), dev);
    }
}
