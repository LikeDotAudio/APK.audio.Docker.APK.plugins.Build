// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Is a plugin agent alive? Read FROM THE BUS, the way NODE.BareMetal reads it
//! (`agent_supervision.py`): every runner publishes `incoming/telemetry`
//! UN-retained every `liveness.tick_s`, so a delivery is proof of life at that
//! moment and nothing on the broker can replay it after a death. The tick is
//! read off the plugin's retained `incoming/api`, and so is how the plugin is
//! raised and what it serves (`declares_of`; launcher/declared.rs).
//!
//! Owns: the telemetry subscription and the parse of both. Must not: judge —
//! `state/lifecycle/agents.rs` does, and a REPORTED thing dies with its agent.

/// `APK.audio/System/Protocols/+/incoming/telemetry`.
pub static TELEMETRY: std::sync::LazyLock<&'static str> =
    std::sync::LazyLock::new(|| crate::bus_topics::leak(format!("{}+/incoming/telemetry", crate::bus_topics::PROTOCOLS.as_str())));

#[derive(Debug, Clone, PartialEq)]
pub enum AgentWord {
    /// One telemetry pulse from this token.
    Pulse(String),
    /// Its api document's `liveness.tick_s` (`None`: it declares none).
    Tick(String, Option<u64>),
    /// Its api document's `presence_inactive_after_s` (`None`: it declares
    /// none) — how often it proves a live thing (`state/lifecycle/agents.rs`).
    VerifyPeriod(String, Option<u64>),
    /// Its api document's top-level `raise` (as written; the launcher judges
    /// it) and `serves` (contracts/DISCOVERY-LIFECYCLE.md, stage 2).
    Declares { token: String, raise: Option<String>, serves: Vec<String> },
}

/// A telemetry pulse, or nothing.
pub fn classify(topic: &str) -> Option<AgentWord> {
    let token = topic.strip_prefix(crate::bus_topics::PROTOCOLS.as_str())?.strip_suffix("/incoming/telemetry")?;
    (!token.is_empty() && !token.contains('/')).then(|| AgentWord::Pulse(token.to_string()))
}

/// The tick an api document declares. An empty payload (the document erased)
/// declares nothing, and the default stands.
pub fn tick_of(token: &str, payload: &[u8]) -> AgentWord {
    let tick = serde_json::from_slice::<serde_json::Value>(payload)
        .ok()
        .and_then(|d| d.get("liveness")?.get("tick_s")?.as_u64());
    AgentWord::Tick(token.to_string(), tick)
}

/// The `presence_inactive_after_s` an api document's config declares, in
/// whichever section: `{"config": {"value": {"<section>": {"presence_inactive_after_s": "90"}}}}`.
/// The runner restates a live thing's `…/verified` proof every third of it.
pub fn verify_period_of(token: &str, payload: &[u8]) -> AgentWord {
    let secs = serde_json::from_slice::<serde_json::Value>(payload).ok().and_then(|d| {
        let sections = d.get("config")?.get("value")?.as_object()?.clone();
        sections.values().find_map(|s| {
            let v = s.get("presence_inactive_after_s")?;
            v.as_u64().or_else(|| v.as_str().and_then(|t| t.trim().parse().ok()))
        })
    });
    AgentWord::VerifyPeriod(token.to_string(), secs)
}

/// How an api document says its plugin is raised and what it serves, or
/// nothing when it says neither (an erased document, or one from before
/// DISCOVERY.Engine e81d946): the label stands then.
pub fn declares_of(token: &str, payload: &[u8]) -> Option<AgentWord> {
    let doc = serde_json::from_slice::<serde_json::Value>(payload).ok()?;
    let raise = doc.get("raise").and_then(|v| v.as_str()).map(String::from);
    let serves: Vec<String> = doc
        .get("serves")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|t| t.as_str()).map(String::from).collect())
        .unwrap_or_default();
    (raise.is_some() || !serves.is_empty()).then(|| AgentWord::Declares { token: token.to_string(), raise, serves })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pulse_and_a_tick_are_read() {
        assert_eq!(classify("APK.audio/System/Protocols/ping/incoming/telemetry"), Some(AgentWord::Pulse("ping".into())));
        assert_eq!(classify("APK.audio/System/Protocols/ping/incoming/state"), None);
        assert_eq!(classify("APK.audio/System/Protocols/a/b/incoming/telemetry"), None);
        assert_eq!(*TELEMETRY, "APK.audio/System/Protocols/+/incoming/telemetry");
        assert_eq!(tick_of("ping", br#"{"liveness":{"tick_s":15}}"#), AgentWord::Tick("ping".into(), Some(15)));
        assert_eq!(tick_of("ping", b""), AgentWord::Tick("ping".into(), None));
        assert_eq!(
            verify_period_of("ptp", br#"{"config":{"value":{"ptp":{"presence_inactive_after_s":"90"}}}}"#),
            AgentWord::VerifyPeriod("ptp".into(), Some(90))
        );
        assert_eq!(verify_period_of("midi", b"{}"), AgentWord::VerifyPeriod("midi".into(), None));
    }

    #[test]
    fn raise_and_serves_are_read_off_the_api_document() {
        assert_eq!(
            declares_of("avb", br#"{"raise":"always-on","serves":["avb"],"liveness":{"tick_s":15}}"#),
            Some(AgentWord::Declares { token: "avb".into(), raise: Some("always-on".into()), serves: vec!["avb".into()] })
        );
        assert_eq!(
            declares_of("x", br#"{"raise":null,"serves":["x"]}"#),
            Some(AgentWord::Declares { token: "x".into(), raise: None, serves: vec!["x".into()] })
        );
        assert_eq!(declares_of("x", br#"{"liveness":{"tick_s":15}}"#), None, "says neither");
        assert_eq!(declares_of("x", b""), None, "erased");
    }
}
