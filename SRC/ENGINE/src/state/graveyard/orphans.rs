// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Which supervised plugin a death has left with nothing to serve.

use std::collections::HashSet;

use crate::state::{now_secs, DeathRecord, DiscoveryState};

impl DiscoveryState {
    /// Does supervised plugin `token` still have something live to serve?
    ///
    /// For every plugin that is "some mDNS service with its token". For
    /// `dante` it is also "a Dante device the controller says is online" — a
    /// running controller with devices under control is not orphaned because
    /// the engine's own mDNS sniffer missed an announcement.
    pub fn service_has_live_source(&self, token: &str) -> bool {
        self.mdns_services.values().any(|e| e.plugin_token == token)
            || (token == "dante" && self.dante_devices.values().any(|d| d.online))
            // The same veto for the plugins whose own output proves the source
            // is still there. mDNS says a steady RAVENNA node once; its record
            // lapsing executed Plugin-RAVENNA while both streams were live. A
            // CRASHED plugin stops restating, so the veto lapses with it — this
            // cannot keep a dead plugin alive, only a serving one.
            || (token == "ravenna" && self.ravenna_live_streams(now_secs()) > 0)
            // A USB keyboard is not on mDNS; an `_apple-midi` session ending
            // must not take the bridge serving it down.
            || (token == "midi" && self.midi_hardware_present())
    }

    /// ── Who is now serving nothing?
    ///
    /// A supervised plugin whose last live source just died has no reason to
    /// keep running; mark the death that orphaned it so the caller can act.
    ///
    /// ⚠️ DANTE IS THE ONE PLUGIN WHOSE OWN OUTPUT IS A SOURCE, and that is
    /// a loop waiting to happen, so it is cut in two places:
    ///   · A Dante device the controller holds online VETOES the orphaning
    ///     of Plugin-DANTE when its mDNS sources die (`service_has_live_source`).
    ///   · A Dante device's death orphans Plugin-DANTE ONLY when a running
    ///     controller reported the departure live. A device that died of
    ///     SILENCE never does: silence on the bus is what a dead controller
    ///     sounds like, and executing the plugin for its own silence would
    ///     bury it again the moment traffic relaunched it — the relaunched
    ///     controller has not re-described its devices yet, so their stale
    ///     entries would time out and execute it, round and round. A
    ///     crashed controller is the watchdog's business; a quiet one is
    ///     the idle reaper's.
    pub(in crate::state) fn mark_orphans(&self, records: &mut [DeathRecord], dante_departures: &HashSet<String>) {
        for rec in records.iter_mut() {
            let token = rec.protocol.clone();
            let still_live = match rec.kind.as_str() {
                "mdns" => self.service_has_live_source(&token),
                "dante" => !dante_departures.contains(&rec.id) || self.service_has_live_source("dante"),
                "ptp" => !self.ptp_clocks.is_empty(),
                "sap" => !self.sap_sessions.is_empty(),
                _ => true, // devices do not own a plugin container
            };
            if !still_live {
                rec.orphaned_service = Some(token);
            }
        }
    }
}
