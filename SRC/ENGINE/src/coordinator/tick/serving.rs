// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! ── USAGE (rule book, stage 3): every plugin some live thing is served by
//! is touched, so the idle reaper leaves it alone. A TOUCH, never a launch —
//! a plugin's own reports must not start their author (see the Dante arm).
//!
//! One question, `serving` (`state/lifecycle/bury.rs`), not a case per
//! protocol: Plugin-MIDI describing real hardware (Midi Through is the
//! kernel's loopback and never a reason), Plugin-RAVENNA restating streams
//! inside their TTL (mDNS says a steady device once, so the wire alone would
//! let the reaper stop it while the streams are up), and every other kind
//! the same way.

use super::super::context::Ctx;
use crate::state;

pub(super) fn touch_serving_plugins(ctx: &Ctx) {
    let serving = ctx.state.lock().unwrap().serving_plugins(state::now_secs());
    let mut launcher = ctx.launcher.lock().unwrap();
    for plugin in serving {
        launcher.touch(&plugin);
    }
}
