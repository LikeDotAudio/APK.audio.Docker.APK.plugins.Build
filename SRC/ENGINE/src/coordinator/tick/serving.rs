// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Plugins proven to be serving by what state holds: a TOUCH, never a launch.

use super::super::context::Ctx;
use crate::state;

pub(super) fn touch_serving_plugins(ctx: &Ctx) {
    let (state, launcher) = (&ctx.state, &ctx.launcher);
    // Plugin-MIDI describing real hardware is serving: a TOUCH,
    // never a launch (see the Dante arm). Midi Through alone is
    // the kernel's loopback, always there, and is not a reason.
    if state.lock().unwrap().midi_hardware_present() {
        launcher.lock().unwrap().touch("midi");
    }
    // Streams restated inside their TTL: Plugin-RAVENNA is serving.
    // mDNS says a steady device once, so the wire alone would let
    // the reaper stop it while the streams are still up.
    if state.lock().unwrap().ravenna_live_streams(state::now_secs()) > 0 {
        launcher.lock().unwrap().touch("ravenna");
    }
}
