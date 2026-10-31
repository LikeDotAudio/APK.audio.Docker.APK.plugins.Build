// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The `/api/status` snapshot.

use crate::dante;
use crate::ping::PING_TTL_SECS;
use crate::scanner::{DiscoveredDevice, VERIFIED_TTL_SECS};
use crate::state::{now_secs, DiscoveryState, MdnsServiceEntry, PingHostEntry, PtpClockEntry, SapSessionEntry};

impl DiscoveryState {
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

        // Counted outside the json! below, which is at serde_json's recursion limit.
        let hardware_counts: serde_json::Map<String, serde_json::Value> = crate::state::wires::hardware::FAMILIES
            .iter()
            .map(|(proto, family)| (format!("{proto}_{family}"), self.hardware_count(proto, family).into()))
            .collect();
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
                    "hardware": hardware_counts,
                    "midi_ports": self.midi_ports.values().filter(|p| !p.name.is_empty() && !crate::state::wires::midi::is_through(&p.name)).count(),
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
            // What Plugin-NIC, Plugin-WIFI and Plugin-BLUETOOTH have told the
            // bus, still restated within the TTL — see `hardware_json`.
            "hardware": self.hardware_json(now),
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
    use crate::ptp::PtpDiscovered;
    use crate::sap::SapDiscovered;
    use crate::state::now_secs;
    use crate::state::test_support::*;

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
}
