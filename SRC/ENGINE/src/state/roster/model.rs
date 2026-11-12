// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The roster's types: a device, a service it offers, where evidence is filed.

use serde::{Deserialize, Serialize};

use crate::scanner::DiscoveredDevice;

/// ── ONE SERVICE A DEVICE IS OFFERING, whatever wire it was heard on.
///
/// A service is a SUBSET OF A DEVICE and this type is that sentence made
/// structural. The engine listens on four wires and used to keep four flat
/// sibling maps — `devices`, `mdns_services`, `ptp_clocks`, `sap_sessions` —
/// with nothing relating them, so one box announcing two things was two rows
/// that did not know about each other. Measured on this bench: 44.44.44.168
/// announces `_nmos-node._tcp` AND `_ravenna._tcp`, 44.44.44.150 answers
/// `_airplay._tcp` under two names, and 44.44.44.33 is a 33220A that answers
/// `*IDN?` and could never have carried a service at all.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceService {
    /// Which listener heard it: `mdns` | `ptp` | `sap` | `visa` | `dante`
    /// (the Dante controller's snapshot, read back off the bus).
    pub wire: String,
    /// What the service IS, in that wire's own vocabulary — an mDNS service
    /// type, a PTP domain, an SAP session name, a VISA resource string.
    pub kind: String,
    /// What it called itself, when it said.
    pub name: String,
    /// The plugin this service launches, or empty. Carried on the SERVICE and
    /// not on the device, because it is the service type that maps to a plugin
    /// — one box can be the reason two different plugins are running.
    pub plugin_token: String,
    /// The address this piece of evidence was heard from — not necessarily
    /// the row's `address`: a box that moved keeps the service it announced
    /// from where it was, and the page links each to the IP it names.
    #[serde(default)]
    pub address: String,
    pub first_seen: u64,
    pub last_seen: u64,
    /// Heard from an address ARP now gives to a different box (or from before
    /// that box arrived). Shown on its own box's row for the record; it makes
    /// nothing online. See `DiscoveryState::place`.
    #[serde(default)]
    pub stale: bool,
}

/// Where one piece of evidence is filed in the roster — see `place`.
#[derive(Debug, Clone)]
pub(in crate::state) struct Placement {
    pub(in crate::state) key: String,
    pub(in crate::state) address: String,
    pub(in crate::state) mac: Option<String>,
    pub(in crate::state) current: bool,
    pub(in crate::state) stale: bool,
}

/// ── A DEVICE: ONE ADDRESS, AND EVERYTHING HEARD FROM IT.
///
/// Keyed on the address because that is the only identity all four wires share
/// — an mDNS announcement, a PTP Sync and an `*IDN?` reply agree on nothing
/// else. NOT a replacement for the four maps: those are the OBSERVATIONS, one
/// per wire, and each listener keeps writing to its own. This is the reading of
/// them, folded, and it is derived on demand so it can never drift from them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchDevice {
    /// The row's own key — `mac:…`, `res:…` (an instrument behind a gateway)
    /// or `addr:…` — stable across polls, so the page can link to the device
    /// itself rather than to whichever address it holds this minute.
    #[serde(default)]
    pub key: String,
    pub address: String,
    /// Every address any evidence on this row was heard from, current first.
    #[serde(default)]
    pub addresses: Vec<String>,
    /// Who made the box: the MAC's OUI (Plugin-PING's lookup), else what the
    /// Dante controller or `*IDN?` says the manufacturer is.
    #[serde(default)]
    pub vendor: Option<String>,
    /// Reverse DNS, when Plugin-PING resolved one.
    #[serde(default)]
    pub hostname: Option<String>,
    /// The box's MAC when anything established it — the row's real key.
    #[serde(default)]
    pub mac: Option<String>,
    /// `address` is where it is NOW (verified inside its TTL) rather than
    /// where it was last seen. A row that is not online never has this.
    #[serde(default)]
    pub address_current: bool,
    /// The best name anything has given it, or the address when nothing has.
    pub name: String,
    /// The SCPI/VISA identity, when this device has ever answered `*IDN?`.
    /// `None` is the ordinary case: most things on a bench are not instruments.
    pub identity: Option<DiscoveredDevice>,
    /// ── WHAT THE BOX SAYS IT IS, in each plugin's words (ROAD-3680): the
    /// `model` of every `Discovery/+/+/record` that names this box (by its
    /// MAC, or by the mDNS host its own announcement named), and what a
    /// LAN/GPIB gateway's own page says. "AppleTV5,3", "PlayStation 5",
    /// "Agilent E5810". Identified records first. Empty for an instrument
    /// (its `identity` says it) and for a box nothing has described.
    #[serde(default)]
    pub models: Vec<String>,
    pub services: Vec<DeviceService>,
    pub first_seen: u64,
    /// The most recent moment ANY of its services or its identity was seen.
    pub last_seen: u64,
    /// True when the probed identity is answering, or any service is inside its
    /// TTL. A device is as alive as the liveliest thing it is doing.
    pub is_online: bool,
}
