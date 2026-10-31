// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! What a death and a resurrect press leave behind.

use serde::{Deserialize, Serialize};

/// A thing that was discovered and has now stopped answering.
///
/// Discovery keeps no ghosts: once an entry dies (`state/lifecycle/`) it is off
/// its live table, every retained topic this engine wrote for it is erased
/// from the broker, and what is left is this record — a receipt, held in a short rolling list so the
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
    /// Can the Resurrect button probe it? False for a thing only its agent
    /// can reach (a tty, a USB key, a MIDI port, a host Plugin-PING pings):
    /// that agent brings it back, by seeing it again.
    #[serde(default = "probe_by_default")]
    pub can_probe: bool,
}

fn probe_by_default() -> bool {
    true
}

/// What a Resurrect press did. `resurrected` is the probe's answer, never the
/// caller's wish; `sweep` tells the HTTP layer whether to kick one off.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResurrectOutcome {
    pub resurrected: bool,
    /// False when the id is not in the graveyard at all — a stale page, or a
    /// row that another tab already resurrected.
    pub known: bool,
    pub kind: String,
    pub label: String,
    pub sweep: bool,
    pub note: String,
}
