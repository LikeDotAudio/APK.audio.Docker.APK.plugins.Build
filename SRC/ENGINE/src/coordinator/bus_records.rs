// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The arms that only fold a bus reading into state (and the trust revoke,
//! which only asks the VISA hunter to follow).

use super::context::Ctx;
use crate::{agent_bus, capture, discovery_bus, ping, state};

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
            let always_on = launcher.always_on().into_iter().collect();
            drop(launcher);
            let mut st = ctx.state.lock().unwrap();
            st.plugins = plugins;
            st.always_on = always_on;
        }
        return;
    }
    let mut st = ctx.state.lock().unwrap();
    let now = state::now_secs();
    match word {
        agent_bus::AgentWord::Pulse(token) => st.agents.pulse(&token, now),
        agent_bus::AgentWord::Tick(token, tick_s) => st.agents.declare_tick(&token, tick_s),
        agent_bus::AgentWord::VerifyPeriod(token, inactive_after_s) => st.agents.declare_verify_period(&token, inactive_after_s),
        agent_bus::AgentWord::Declares { .. } => {}
    }
}

/// One document of a reported thing: the tables it is on are made to say
/// what it is now, and every death that caused goes out like every other
/// (`state/wires/reported.rs`).
pub(crate) fn on_discovery(ctx: &Ctx, word: discovery_bus::DiscoveryWord) {
    let protocol = word.protocol().to_ascii_uppercase();
    let deaths = ctx.state.lock().unwrap().record_discovery(word);
    for rec in deaths {
        report(ctx, &protocol, Some(rec));
    }
}

pub(crate) fn on_capture(ctx: &Ctx, topic: String, payload: Vec<u8>, retained: bool) {
    let mut st = ctx.state.lock().unwrap();
    capture::record(&mut st.capture_tree, &topic, &payload, retained, state::now_secs());
}

pub(crate) fn on_trust_revoked(ctx: &Ctx) {
    // The whole bench re-verifies: the hunter revokes on its side.
    ctx.reporter.publish_visa_rescan();
}
