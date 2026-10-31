// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The arms that only fold a bus reading into state (and the trust revoke,
//! which only asks the VISA hunter to follow).

use super::context::Ctx;
use crate::{agent_bus, capture, hardware_bus, midi_bus, ping, ptp_bus, ravenna_bus, state, visa_bus};

pub(crate) fn on_ping(ctx: &Ctx, host: ping::PingSeen) {
    ctx.state.lock().unwrap().record_ping(host);
}

/// A death a bus reading caused, already in the graveyard: said like every
/// other (death telemetry, counters, topics erased).
fn report(ctx: &Ctx, tag: &str, death: Option<state::DeathRecord>) {
    if let Some(rec) = death {
        println!("💀 [{tag}] {} [{}] — {}", rec.label, rec.ip, rec.reason);
        ctx.reporter.report_death(&rec);
        ctx.publish_counters();
    }
}

/// One plugin's pulse or self-description: who is alive to vouch for what
/// it reported (`state/lifecycle/agents.rs`).
pub(crate) fn on_agent(ctx: &Ctx, word: agent_bus::AgentWord) {
    // How it is raised is the launcher's, not the state's (launcher/declared.rs).
    if let agent_bus::AgentWord::Declares { token, raise, serves } = word {
        let mut launcher = ctx.launcher.lock().unwrap();
        if launcher.declare_from_api(&token, raise.as_deref(), &serves) {
            let plugins = launcher.status_snapshot();
            drop(launcher);
            ctx.state.lock().unwrap().plugins = plugins;
        }
        return;
    }
    let mut st = ctx.state.lock().unwrap();
    let now = state::now_secs();
    match word {
        agent_bus::AgentWord::Pulse(token) => st.agents.pulse(&token, now),
        agent_bus::AgentWord::Tick(token, tick_s) => st.agents.declare_tick(&token, tick_s),
        agent_bus::AgentWord::Declares { .. } => {}
    }
}

pub(crate) fn on_visa_bus(ctx: &Ctx, msg: visa_bus::VisaBusMsg) {
    // An instrument the VISA agent reports gone is buried in state; its death
    // goes out like every other (graveyard counters, death telemetry).
    let death = ctx.state.lock().unwrap().record_visa_bus(msg);
    report(ctx, "VISA", death);
}

pub(crate) fn on_midi_bus(ctx: &Ctx, msg: midi_bus::MidiBusMsg) {
    // A port Plugin-MIDI retracted is buried in state; its death goes out here.
    let death = ctx.state.lock().unwrap().record_midi_bus(msg);
    report(ctx, "MIDI", death);
}

pub(crate) fn on_hardware_bus(ctx: &Ctx, leaf: hardware_bus::HardwareLeaf) {
    ctx.state.lock().unwrap().record_hardware_bus(leaf);
}

pub(crate) fn on_ravenna_bus(ctx: &Ctx, msg: ravenna_bus::RavennaBusMsg) {
    ctx.state.lock().unwrap().record_ravenna_bus(msg);
}

pub(crate) fn on_ptp_bus(ctx: &Ctx, leaf: ptp_bus::PtpLeaf) {
    let death = ctx.state.lock().unwrap().record_ptp_bus(leaf);
    report(ctx, "PTP", death);
}

pub(crate) fn on_capture(ctx: &Ctx, topic: String, payload: Vec<u8>, retained: bool) {
    let mut st = ctx.state.lock().unwrap();
    capture::record(&mut st.capture_tree, &topic, &payload, retained, state::now_secs());
}

pub(crate) fn on_trust_revoked(ctx: &Ctx) {
    // The whole bench re-verifies: the hunter revokes on its side.
    ctx.reporter.publish_visa_rescan();
}
