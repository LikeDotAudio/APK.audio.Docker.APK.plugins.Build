// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The arms that only fold a bus reading into state (and the trust revoke,
//! which only asks the VISA hunter to follow).

use super::context::Ctx;
use crate::{capture, hardware_bus, midi_bus, ping, ptp_bus, ravenna_bus, state, visa_bus};

pub(crate) fn on_ping(ctx: &Ctx, host: ping::PingSeen) {
    ctx.state.lock().unwrap().record_ping(host);
}

pub(crate) fn on_visa_bus(ctx: &Ctx, msg: visa_bus::VisaBusMsg) {
    // An instrument the VISA agent reports gone is buried in state; its death
    // goes out like every other (graveyard counters, death telemetry).
    let death = ctx.state.lock().unwrap().record_visa_bus(msg);
    if let Some(rec) = death {
        println!("💀 [VISA] {} [{}] — {}", rec.label, rec.ip, rec.reason);
        ctx.reporter.report_death(&rec);
    }
}

pub(crate) fn on_midi_bus(ctx: &Ctx, msg: midi_bus::MidiBusMsg) {
    ctx.state.lock().unwrap().record_midi_bus(msg);
}

pub(crate) fn on_hardware_bus(ctx: &Ctx, leaf: hardware_bus::HardwareLeaf) {
    ctx.state.lock().unwrap().record_hardware_bus(leaf);
}

pub(crate) fn on_ravenna_bus(ctx: &Ctx, msg: ravenna_bus::RavennaBusMsg) {
    ctx.state.lock().unwrap().record_ravenna_bus(msg);
}

pub(crate) fn on_ptp_bus(ctx: &Ctx, leaf: ptp_bus::PtpLeaf) {
    ctx.state.lock().unwrap().record_ptp_bus(leaf);
}

pub(crate) fn on_capture(ctx: &Ctx, topic: String, payload: Vec<u8>, retained: bool) {
    let mut st = ctx.state.lock().unwrap();
    capture::record(&mut st.capture_tree, &topic, &payload, retained, state::now_secs());
}

pub(crate) fn on_trust_revoked(ctx: &Ctx) {
    // The whole bench re-verifies: the hunter revokes on its side.
    ctx.reporter.publish_visa_rescan();
}
