// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Is a plugin agent alive? Read FROM THE BUS, the way NODE.BareMetal reads it
//! (`agent_supervision.py`): every runner publishes `incoming/telemetry`
//! UN-retained every `liveness.tick_s`, so a delivery is proof of life at that
//! moment and nothing on the broker can replay it after a death. The tick is
//! read off the plugin's retained `incoming/api`.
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
    }
}
