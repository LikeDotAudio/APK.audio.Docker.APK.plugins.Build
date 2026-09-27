// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The MQTT counters.

use serde::{Deserialize, Serialize};

use crate::dante;
use crate::state::{now_secs, DiscoveryState};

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

impl DiscoveryState {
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
}

#[cfg(test)]
mod tests {
    use crate::scanner::DiscoveredDevice;
    use crate::state::{now_secs, DiscoveryState};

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
}
