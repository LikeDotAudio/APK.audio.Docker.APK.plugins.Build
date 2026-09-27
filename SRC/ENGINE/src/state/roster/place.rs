// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Filing one piece of evidence under the box that holds its address now.

use crate::net_utils::normalize_mac;
use crate::state::roster::model::Placement;
use crate::state::DiscoveryState;

/// A VISA resource that names an instrument BEHIND a LAN gateway rather than
/// the host itself: `TCPIP0::44.44.44.222::gpib7,4::INSTR`. The VXI-11 device
/// name carries the bus address; `inst0` and `SOCKET` resources are the host.
pub fn is_gateway_bus_resource(resource: &str) -> bool {
    resource
        .split("::")
        .any(|part| part.contains(',') && part.chars().next().map_or(false, |c| c.is_ascii_alphabetic()))
}

impl DiscoveryState {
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
    pub(in crate::state) fn place(&self, address: &str, evidence_mac: Option<&str>, heard_at: u64, fixed_key: Option<&str>) -> Option<Placement> {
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
}
