// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `Killer::patrol` — one pass of the sentinel. Four reapers run in a fixed
//! order (devices, mDNS, PTP, SAP), each in its own file; then the counters
//! go out if anything was buried, and the health stamp is touched.

mod counters;
mod devices;
mod grave;
mod mdns;
mod ptp;
mod sap;
#[cfg(test)]
mod tests;

use super::sentinel::Killer;
use crate::state::{now_secs, DeathRecord};

impl Killer {
    /// Single patrol pass: actively monitors all known devices, mDNS services,
    /// PTP clocks, and SAP streams for failure or death.
    ///
    /// When anything dies:
    /// - Declares death immediately.
    /// - Erases MQTT presence topics.
    /// - Unspins and blows up its Docker container (SIGKILL + force-remove).
    /// - Shuts off the host process.
    /// - Publishes death and lifecycle telemetry.
    pub fn patrol(&self) -> Vec<DeathRecord> {
        let now = now_secs();
        let mut confirmed_deaths: Vec<DeathRecord> = Vec::new();

        // ── 1. Check actively probed devices (VISA, SCPI, LXI) ──────────────
        self.patrol_devices(now, &mut confirmed_deaths);
        // ── 2. Check mDNS services ──────────────────────────────────────────
        self.patrol_mdns(now, &mut confirmed_deaths);
        // ── 3. Check PTP Clocks ─────────────────────────────────────────────
        self.patrol_ptp(now, &mut confirmed_deaths);
        // ── 4. Check SAP Sessions ───────────────────────────────────────────
        self.patrol_sap(now, &mut confirmed_deaths);

        // If any deaths occurred, immediately update telemetry & MQTT counters
        self.publish_counters_after_deaths(&confirmed_deaths);

        crate::update_health_stamp();
        confirmed_deaths
    }
}
