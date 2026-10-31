// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Which supervised plugin still has something to serve.
//!
//! The rule itself is `serving` and `bury` (`state/lifecycle/bury.rs`): a
//! plugin is orphaned when a death that may orphan it leaves no live thing it
//! serves. What is left here is the name the patrol and the tests use, and
//! the Dante subtlety, kept in words.

use crate::state::{now_secs, DiscoveryState};

impl DiscoveryState {
    /// Does supervised plugin `token` still have something live to serve?
    /// Any live thing whose kind is served by it (`serving`): an mDNS service
    /// with its token, a Dante box the controller holds online, a RAVENNA
    /// stream restated inside its TTL, a MIDI port that is not Midi Through,
    /// a serial port… — a CRASHED plugin stops restating, so its things die
    /// and the veto lapses with them: this cannot keep a dead plugin alive,
    /// only a serving one.
    ///
    /// ⚠️ DANTE IS THE ONE PLUGIN WHOSE OWN OUTPUT IS A SOURCE, and that is
    /// a loop waiting to happen, so it is cut in two places:
    ///   · A Dante device the controller holds online VETOES the orphaning
    ///     of Plugin-DANTE when its mDNS sources die (it `serves`).
    ///   · A Dante device's death orphans Plugin-DANTE ONLY when a running
    ///     controller reported the departure live (`reap_dante` sets
    ///     `may_orphan` from it). A device that died of SILENCE never does:
    ///     silence on the bus is what a dead controller sounds like, and
    ///     executing the plugin for its own silence would bury it again the
    ///     moment traffic relaunched it — the relaunched controller has not
    ///     re-described its devices yet, so their stale entries would time
    ///     out and execute it, round and round. A crashed controller is the
    ///     watchdog's business; a quiet one is the idle reaper's.
    pub fn service_has_live_source(&self, token: &str) -> bool {
        self.serving(token, now_secs())
    }
}
