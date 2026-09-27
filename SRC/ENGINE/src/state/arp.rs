// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Address → MAC, as ARP says now, and when an address changed hands.

use std::collections::HashMap;

use crate::state::DiscoveryState;

impl DiscoveryState {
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

    /// The address a MAC holds in the ARP table now. Lowest first, so a box
    /// with two addresses on one NIC is filed the same way every time.
    pub fn address_of_mac(&self, mac: &str) -> Option<String> {
        self.arp_macs.iter().filter(|(_, m)| m.as_str() == mac).map(|(ip, _)| ip.clone()).min()
    }

    /// Does ARP give this address to a box OTHER than `mac` right now?
    pub(in crate::state) fn arp_contradicts(&self, address: &str, mac: Option<&str>) -> bool {
        matches!((mac, self.arp_macs.get(address)), (Some(m), Some(n)) if m != n)
    }
}
