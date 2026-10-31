// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! 3a. ALWAYS-ON LISTENERS. On an AES67 bench PTP and SAP are
//!     the two things worth hearing the instant they arrive, and
//!     a listener idled out cannot hear the packet that would
//!     have raised it. Refreshed every tick like traffic, so the
//!     reaper never takes them and a death still gets its grave.
//!     OSC is the third for the same reason: apk-osc is a UDP
//!     receiver and nothing on the wire touches "osc", so the
//!     reaper stopped it 300s after every start and nothing ever
//!     raised it again (Plugin-OSC Exited 137, 2026-10-27).
//!     MILAN is the fourth: AVDECC is Layer 2, the engine has no
//!     socket that hears it, so only apk-milan can — and the
//!     reaper took it 300s after every start while a Milan entity
//!     sat on enp5s0f0 (Plugin-MILAN Exited 137, 2026-10-27).
//!     The set is DECLARED, not listed: every plugin stack whose
//!     compose service says `audio.apk.raise: always-on` (or whose
//!     incoming/api says so once it has run) — launcher/declared.rs.

use super::super::context::Ctx;

pub(super) fn keep_raised(ctx: &Ctx) {
    let services = ctx.launcher.lock().unwrap().always_on();
    for service in services {
        ctx.excite(service.as_str(), "always on (declared raise = always-on)");
    }
}
