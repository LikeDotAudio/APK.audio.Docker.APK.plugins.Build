// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! When the broker connection last came up, and whether it has been up long
//! enough for quiet to mean idle.

use std::sync::atomic::{AtomicU64, Ordering};

/// Epoch seconds the broker connection last came up; 0 while it is down.
/// The idle reaper reads it: a plugin proves it is serving by what it says on
/// the bus, so with no bus every plugin looks idle — and on 2026-09-26 an
/// outage stopped RAVENNA and MIDI while both were serving.
static BUS_UP_SINCE: AtomicU64 = AtomicU64::new(0);
/// How long the bus must be back before quiet counts as idle again: time for
/// every plugin to reconnect and restate (RAVENNA's cycle is 30 s).
const BUS_GRACE_SECS: u64 = 120;

/// The connection came up (a ConnAck) at `now`.
pub(crate) fn mark_up(now: u64) {
    BUS_UP_SINCE.store(now, Ordering::Relaxed);
}

/// The connection is down.
pub(crate) fn mark_down() {
    BUS_UP_SINCE.store(0, Ordering::Relaxed);
}

/// Up, and up for at least the grace period at `now`.
pub(crate) fn is_steady(now: u64) -> bool {
    let bus_since = BUS_UP_SINCE.load(Ordering::Relaxed);
    bus_since != 0 && now.saturating_sub(bus_since) >= BUS_GRACE_SECS
}
