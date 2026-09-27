// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Is a Dante box really here, and at which address.

use crate::dante::DanteDeviceEntry;
use crate::net_utils::{eui64_to_mac, normalize_mac};
use crate::scanner::VERIFIED_TTL_SECS;
use crate::state::{DiscoveryState, PtpClockEntry};

impl DiscoveryState {
    /// Silence past this and a Dante device is dead: three presence TTLs.
    ///
    /// LONGER THAN THE OTHER WIRES ON PURPOSE. The controller publishes a
    /// snapshot when something CHANGES, not on a clock, so a quiet, healthy
    /// device can go minutes without a word on the bus. Its freshness is not
    /// only the bus, though — see `dante_freshness` — and a Dante box is never
    /// quiet on PTP.
    pub fn dante_ttl(&self) -> u64 {
        self.presence_ttl().saturating_mul(3)
    }

    /// The last moment ANYTHING vouched for this Dante device: a live bus
    /// message about it, a `dante` mDNS announcement from its address or name,
    /// or a PTP packet from its address (every Dante device is a PTP clock,
    /// leader or follower, and talks on 319/320 constantly).
    ///
    /// THIS IS WHAT KEEPS THE LIVENESS LOOP HONEST. If the only evidence were
    /// the plugin's own snapshots, the plugin's liveness and its devices'
    /// liveness would be the same fact seen twice. The wires the engine hears
    /// itself are independent of the plugin, so a box that is really there
    /// stays alive whether or not the controller is up to say so.
    ///
    /// ⚠️ ONLY FROM ADDRESSES THAT ARE STILL ITS OWN. The controller's address
    /// list outlives a DHCP move; wire evidence from an address ARP now gives
    /// to another box is that box's, and a clock whose EUI-64 names another
    /// MAC is another clock.
    pub fn dante_freshness(&self, e: &DanteDeviceEntry) -> u64 {
        let mac = normalize_mac(&e.mac);
        let own = |ip: &str| e.addresses.iter().any(|a| a == ip) && !self.arp_contradicts(ip, mac.as_deref());
        let mut t = e.last_seen;
        for svc in self.mdns_services.values() {
            if svc.plugin_token == "dante" && (own(&svc.source_ip) || svc.device_name == e.name) {
                t = t.max(svc.last_seen);
            }
        }
        for clock in self.ptp_clocks.values() {
            if self.ptp_clock_is_dante(clock, e, mac.as_deref()) && !self.arp_contradicts(&clock.source_ip, mac.as_deref()) {
                t = t.max(clock.last_seen);
            }
        }
        t
    }

    /// ── WHERE A DANTE DEVICE IS NOW, and whether that is verified.
    ///
    /// ⚠️ NOT THE FIRST OF THE CONTROLLER'S `addresses`. That list is memory:
    /// on this bench it still read `[.152, .164]` after DHCP had moved the
    /// Metro16 to .164 and given .152 to a 33210A — and the roster filed the
    /// Dante box, its PTP clocks and its `_netaudio` services under the
    /// function generator. In order of evidence:
    ///   1. the address ARP holds its MAC at now;
    ///   2. the address it is being HEARD on now — the freshest `dante` mDNS
    ///      announcement or PTP packet (its own EUI-64) inside
    ///      VERIFIED_TTL_SECS, from an address ARP does not give to another box;
    ///   3. otherwise the controller's list, minus contradicted addresses, as
    ///      LAST-KNOWN (`false`) — a hint, not a location.
    pub fn dante_current_address(&self, e: &DanteDeviceEntry, now: u64) -> Option<(String, bool)> {
        let mac = normalize_mac(&e.mac);
        if let Some(a) = mac.as_deref().and_then(|m| self.address_of_mac(m)) {
            return Some((a, true));
        }
        let ok = |ip: &str| !self.arp_contradicts(ip, mac.as_deref());
        let mut best: Option<(u64, String)> = None;
        let mut offer = |t: u64, ip: &str| {
            if best.as_ref().map_or(true, |(bt, _)| t > *bt) {
                best = Some((t, ip.to_string()));
            }
        };
        for svc in self.mdns_services.values() {
            if svc.plugin_token == "dante"
                && (svc.device_name == e.name || e.addresses.contains(&svc.source_ip))
                && ok(&svc.source_ip)
            {
                offer(svc.last_seen, &svc.source_ip);
            }
        }
        for clock in self.ptp_clocks.values() {
            if self.ptp_clock_is_dante(clock, e, mac.as_deref()) && ok(&clock.source_ip) {
                offer(clock.last_seen, &clock.source_ip);
            }
        }
        if let Some((t, ip)) = best {
            if now.saturating_sub(t) <= VERIFIED_TTL_SECS && self.trusted(t) {
                return Some((ip, true));
            }
        }
        let remembered: Vec<&String> = e.addresses.iter().filter(|a| ok(a)).collect();
        remembered
            .iter()
            .find(|a| a.parse::<std::net::Ipv4Addr>().is_ok())
            .or_else(|| remembered.first())
            .map(|a| (a.to_string(), false))
    }

    /// A PTP clock speaks for this Dante device when its EUI-64 carries the
    /// device's MAC, or — when either MAC is unknown — when it is heard from
    /// one of the device's addresses.
    fn ptp_clock_is_dante(&self, clock: &PtpClockEntry, e: &DanteDeviceEntry, mac: Option<&str>) -> bool {
        match (eui64_to_mac(&clock.clock_identity), mac) {
            (Some(c), Some(m)) => c == m,
            _ => e.addresses.contains(&clock.source_ip),
        }
    }
}
