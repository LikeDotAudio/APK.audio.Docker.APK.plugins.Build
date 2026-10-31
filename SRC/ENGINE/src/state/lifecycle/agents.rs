// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Is a reporting agent alive? The same judgement NODE.BareMetal makes
//! (`agent_supervision.py`, `plugin_documents_from`): the pulse is the
//! plugin's UN-retained `incoming/telemetry`, published every `liveness.tick_s`
//! of its `incoming/api` (15 s when the document says none). Three missed
//! ticks is dead — unreachable is dead — and an agent never heard ticking
//! since the engine began watching is not live either, once it has had three
//! ticks to be heard: nothing unverified is trusted.

use std::collections::BTreeMap;

/// Both runners' tick, when an api document declares none.
pub const AGENT_TICK_DEFAULT_SECS: u64 = 15;
/// Ticks a live agent may miss before it reads dead.
pub const AGENT_TICKS_MISSED: u64 = 3;

#[derive(Debug, Clone, Default)]
pub struct AgentPulses {
    /// When the engine began watching: before three ticks of that, an agent
    /// not yet heard is not yet judged.
    pub watching_since: u64,
    /// token → when its telemetry last arrived.
    pub pulses: BTreeMap<String, u64>,
    /// token → its declared `liveness.tick_s`.
    pub ticks: BTreeMap<String, u64>,
    /// token → how often it restates a live thing's `…/verified` proof, in
    /// seconds — the runner's rule (`RUNNER/src/presence` `verify_every_ms`)
    /// applied to the `presence_inactive_after_s` its api document declares.
    pub verify_periods: BTreeMap<String, u64>,
}

/// The proof period of an agent that declares none, or declares `0`
/// (departures only): the runner's default.
pub const VERIFY_PERIOD_DEFAULT_SECS: u64 = 60;
/// A reported thing's window is its agent's proof period ×3 (stage 4).
pub const VERIFY_PERIODS_MISSED: u64 = 3;

impl AgentPulses {
    pub fn new(watching_since: u64) -> Self {
        Self { watching_since, ..Self::default() }
    }

    /// One `incoming/telemetry` arrived from `token`.
    pub fn pulse(&mut self, token: &str, now: u64) {
        self.pulses.insert(token.to_string(), now);
    }

    /// `token`'s api document said its tick (`None`: it declares none).
    pub fn declare_tick(&mut self, token: &str, tick_s: Option<u64>) {
        match tick_s.filter(|t| *t > 0) {
            Some(t) => self.ticks.insert(token.to_string(), t),
            None => self.ticks.insert(token.to_string(), AGENT_TICK_DEFAULT_SECS),
        };
    }

    /// `token`'s api document said its `presence_inactive_after_s` (`None`:
    /// it declares none). The proof period is a third of it, held to
    /// 5..100 s; nothing (or 0) is the default — the runner's own rule.
    pub fn declare_verify_period(&mut self, token: &str, inactive_after_s: Option<u64>) {
        let period = inactive_after_s.filter(|s| *s > 0).map(|s| (s / 3).clamp(5, 100)).unwrap_or(VERIFY_PERIOD_DEFAULT_SECS);
        self.verify_periods.insert(token.to_string(), period);
    }

    /// How old `token`'s proof of a thing may be before the thing is dead:
    /// its period ×3, never above `VERIFIED_TTL_SECS` (300 s).
    pub fn reported_ttl(&self, token: &str) -> u64 {
        let period = self.verify_periods.get(token).copied().unwrap_or(VERIFY_PERIOD_DEFAULT_SECS);
        (period * VERIFY_PERIODS_MISSED).min(crate::scanner::VERIFIED_TTL_SECS)
    }

    /// The window past which `token`'s silence is death.
    pub fn window(&self, token: &str) -> u64 {
        self.ticks.get(token).copied().unwrap_or(AGENT_TICK_DEFAULT_SECS) * AGENT_TICKS_MISSED
    }

    /// `None` while `token` is live (or not yet judged); otherwise why it is
    /// dead, in words that name it.
    pub fn dead(&self, token: &str, now: u64) -> Option<String> {
        let window = self.window(token);
        let who = format!("its agent Plugin-{} is not live", token.to_ascii_uppercase());
        match self.pulses.get(token) {
            Some(at) => {
                let age = now.saturating_sub(*at);
                (age > window).then(|| {
                    format!("{who}: last incoming/telemetry {age}s ago, past {AGENT_TICKS_MISSED} missed ticks ({window}s)")
                })
            }
            None => {
                let watched = now.saturating_sub(self.watching_since);
                (watched > window).then(|| format!("{who}: no incoming/telemetry in the {watched}s the engine has been watching"))
            }
        }
    }
}
