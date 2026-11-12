// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The device record, the five-minute rule and the identity rule.

use serde::{Deserialize, Serialize};

use crate::net_utils::normalize_mac;

use super::idn::{ScpiInfo, UNIDENTIFIED};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiscoveredDevice {
    pub id: String,
    pub ip: String,
    pub port: u16,
    pub protocol: String,
    pub family: String,
    pub make: String,
    pub model: String,
    pub serial: String,
    pub firmware: String,
    pub raw_idn: String,
    pub resource: String,
    pub status: String,
    pub is_online: bool,
    pub first_seen: u64,
    /// The last moment it was VERIFIED AS ITSELF at `ip` — see VERIFIED_TTL_SECS.
    pub last_seen: u64,
    /// The MAC the ARP table held for `ip` when it was last verified there.
    /// For an instrument behind a gateway this is the gateway's.
    #[serde(default)]
    pub mac: String,
    /// When `*IDN?` last confirmed who it is. A gateway's listener list says
    /// SOMETHING answers at that bus address, not what — see REIDENTIFY_SECS.
    #[serde(default)]
    pub identified_at: u64,
    /// Its `*LRN?` answer: every setting it holds, as the headers that set it
    /// — the instrument's own self-description (see scanner/learn.rs).
    #[serde(default)]
    pub learn: String,
    /// `learned`, `refused` (never asked again), or empty (not asked yet).
    #[serde(default)]
    pub learn_status: String,
    /// When `*LRN?` was last asked (learned or refused).
    #[serde(default)]
    pub learn_at: u64,
    /// The answer was longer than `[learn] max_bytes` and was cut there.
    #[serde(default)]
    pub learn_truncated: bool,
    /// What a refusal said (`-113,"Undefined header" | …`, or `no answer`).
    #[serde(default)]
    pub learn_refused_because: String,
}

/// ── A FINDING IS BELIEVED FOR FIVE MINUTES, THEN IT IS HISTORY.
///
/// DHCP reshuffled this bench under a running engine: the 33210A moved .155 →
/// .152 and a Google Cast group took .155. Anything remembered — the cache on
/// disk, a record from the last sweep — is a HINT of where to look, never a
/// statement that the device is there. Past this many seconds since it last
/// answered AS ITSELF at that address, a record is not online and its address
/// is last-known, not current. The cache loaded at boot starts already past it.
pub const VERIFIED_TTL_SECS: u64 = 300;

/// How often a GPIB instrument behind a gateway is asked `*IDN?` again. The
/// listener list is cheap and asked every pass, but it only says the address
/// is occupied; the name has to be asked inside VERIFIED_TTL_SECS or a healthy
/// instrument would decay. Half the TTL keeps one missed answer survivable
/// while costing the bus one exchange per instrument every couple of minutes.
pub const REIDENTIFY_SECS: u64 = VERIFIED_TTL_SECS / 2;

/// The status of a device its gateway lists that has not answered `*IDN?`.
pub const LISTED: &str = "listed";

impl DiscoveredDevice {
    /// Listed on its gateway's bus but has never answered `*IDN?`.
    pub fn is_unidentified(&self) -> bool {
        self.raw_idn.trim().is_empty() && self.make == UNIDENTIFIED
    }

    /// LISTED, NOT ANSWERING — KINDA, never online: its gateway's bus find
    /// lists the address inside VERIFIED_TTL_SECS and it has never said who it
    /// is. Owner, 2026-11-05: a pulled 66000A module read Online on the
    /// gateway's word alone. Being listed says SOMETHING holds the address,
    /// so it is shown (status `listed`), and it goes when the listing goes.
    pub fn listed_now(&self, now: u64) -> bool {
        !self.is_online && self.status == LISTED && now.saturating_sub(self.last_seen) <= VERIFIED_TTL_SECS
    }

    /// Online AND verified as itself inside VERIFIED_TTL_SECS.
    pub fn verified_now(&self, now: u64) -> bool {
        self.is_online && now.saturating_sub(self.last_seen) <= VERIFIED_TTL_SECS
    }
}

/// ── IS THE THING THAT ANSWERED THE INSTRUMENT WE REMEMBER?
///
/// A usable serial decides alone. Without one (every 34401A says `0`), it is
/// the same make and model AND — when both are known — the same MAC at that
/// address. "Something answered `*IDN?` there" is not an identity: that is
/// how a Dante box inherited a function generator's name.
pub fn identity_matches(dev: &DiscoveredDevice, idn: &ScpiInfo, mac_now: Option<&str>) -> bool {
    let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
    if serial_is_usable(&dev.serial) {
        return serial_is_usable(&idn.serial) && same(&dev.serial, &idn.serial);
    }
    if serial_is_usable(&idn.serial) {
        return false;
    }
    let mac_ok = match (normalize_mac(&dev.mac), mac_now.and_then(normalize_mac)) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    };
    mac_ok && same(&dev.make, &idn.make) && same(&dev.model, &idn.model)
}

#[derive(Debug, Clone)]
pub enum ScannerEvent {
    DeviceDiscovered(DiscoveredDevice),
    DeviceVerified(DiscoveredDevice),
    DeviceOffline(DiscoveredDevice),
    /// Its `*LRN?` was asked: `learn` (or the refusal) is on the record now.
    DeviceLearned(DiscoveredDevice),
}

/// Is this `*IDN?` serial field one instrument's own? `0`, `none` and `n/a`
/// are what a model with no serial number says — every unit alike.
pub fn serial_is_usable(serial: &str) -> bool {
    let s = serial.trim();
    !s.is_empty() && s != "0" && !s.eq_ignore_ascii_case("none") && !s.eq_ignore_ascii_case("n/a")
}

/// A VISA resource as an id segment: `TCPIP0::44.44.44.222::gpib7,4::INSTR`
/// → `tcpip0-44-44-44-222-gpib7-4-instr`.
pub(in crate::scanner) fn resource_slug(resource: &str) -> String {
    let mut out = String::new();
    for c in resource.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scanner::test_support::{agilent_33210a, idn_of};

    #[test]
    fn test_identity_matches() {
        let mut dev = DiscoveredDevice { make: "HEWLETT-PACKARD".into(), model: "34401A".into(), serial: "0".into(), mac: "00:30:d3:00:00:01".into(), ..Default::default() };
        let hp = idn_of("HEWLETT-PACKARD", "34401A", "0");
        assert!(identity_matches(&dev, &hp, Some("00:30:d3:00:00:01")));
        assert!(identity_matches(&dev, &hp, None), "no ARP entry is no contradiction");
        assert!(!identity_matches(&dev, &hp, Some("00:30:d3:00:00:02")), "same model, another box");
        dev.serial = "MY48000299".into();
        assert!(!identity_matches(&dev, &hp, None));
        assert!(identity_matches(&dev, &agilent_33210a(), Some("aa:bb:cc:dd:ee:ff")), "a usable serial decides alone");
    }
}
