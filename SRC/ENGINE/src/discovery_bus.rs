// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Every `reported` thing, as the engine hears it FROM THE BUS — one reader of
//! the one contract document, for every plugin that reports through the
//! runner's presence. ROAD-3437 step 3.
//!
//! Owns: the three subscriptions and the parse of what arrives on them.
//! Must not: judge. Whether a thing is alive, and which table row it becomes,
//! is `state/wires/reported.rs`'s business (DISCOVERY-LIFECYCLE stage 4).
//!
//! THE TOPICS (contracts `discovery`, `discoveryRecord`, `discoveryVerified`):
//!   · `APK.audio/Discovery/{protocol}/{deviceId}` — `DiscoveryPresence`, the
//!     transition-only status (PLAN-3318). Mirrored for the MIDI and RAVENNA
//!     tabs' presence columns, and read as "the agent says it is offline".
//!   · `…/{deviceId}/record` — the `DeviceRecord`: identity and the typed
//!     `extra` each table is built from. Cleared when the thing goes.
//!   · `…/{deviceId}/verified` — `DiscoveryVerified {verifiedAt, by}`: the
//!     agent's proof, and `by` names the agent the thing dies with.
//!
//! WHAT THIS REPLACES. Five readers of five plugin-private trees, each with
//! its own word for "alive" — `visa_bus.rs` (`connected` / `verified_at`),
//! `midi_bus.rs` (an empty `name`), `ravenna_bus.rs` and `ptp_bus.rs`
//! (unretained restatements), `hardware_bus.rs` (one unretained field per
//! topic). The private trees stay for the plugins' own panels; the engine no
//! longer reads them.

use apkaudio_contracts::device_record::{parse_record, DeviceRecord};
use apkaudio_contracts::discovery_verified;
use apkaudio_contracts::topics::{self, ParsedTopic};

/// `Discovery/+/+`, `Discovery/+/+/record`, `Discovery/+/+/verified`.
pub static SUBSCRIPTIONS: std::sync::LazyLock<[&'static str; 3]> = std::sync::LazyLock::new(|| {
    let root = crate::bus_topics::DISCOVERY.as_str();
    [
        crate::bus_topics::leak(format!("{root}+/+")),
        crate::bus_topics::leak(format!("{root}+/+/record")),
        crate::bus_topics::leak(format!("{root}+/+/verified")),
    ]
});

/// One retained document of one reported thing. `None` is its erasure (an
/// empty retained payload) or a body that is not the contract's.
#[derive(Debug, Clone, PartialEq)]
pub enum DiscoveryWord {
    /// The status document, as the bus said it (kept verbatim for the tabs).
    Status { protocol: String, device_id: String, doc: Option<serde_json::Value> },
    /// The identity record.
    Record { protocol: String, device_id: String, record: Option<Box<DeviceRecord>> },
    /// The proof: (when it was last re-verified, unix seconds; by which agent).
    Verified { protocol: String, device_id: String, proof: Option<(u64, String)> },
}

impl DiscoveryWord {
    pub fn protocol(&self) -> &str {
        match self {
            Self::Status { protocol, .. } | Self::Record { protocol, .. } | Self::Verified { protocol, .. } => protocol,
        }
    }

    pub fn device_id(&self) -> &str {
        match self {
            Self::Status { device_id, .. } | Self::Record { device_id, .. } | Self::Verified { device_id, .. } => device_id,
        }
    }

    /// The status topic the thing is filed under — the one key for all three.
    pub fn thing_topic(&self) -> String {
        crate::bus_topics::presence_topic(self.protocol(), self.device_id())
    }
}

/// `Some` for one of the three documents of a thing, `None` for everything
/// else under `Discovery/` (the engine's own `_engine`, `_death`, …).
pub fn classify(topic: &str, payload: &[u8]) -> Option<DiscoveryWord> {
    match topics::parse(topic) {
        ParsedTopic::Discovery { protocol, device_id } => {
            let doc = (!payload.is_empty())
                .then(|| serde_json::from_slice::<serde_json::Value>(payload).ok())
                .flatten()
                .filter(|d| d.is_object());
            Some(DiscoveryWord::Status { protocol, device_id, doc })
        }
        ParsedTopic::DiscoveryRecord { protocol, device_id } => {
            Some(DiscoveryWord::Record { protocol, device_id, record: parse_record(payload).map(Box::new) })
        }
        ParsedTopic::DiscoveryVerified { protocol, device_id } => {
            let proof = discovery_verified::parse(payload).and_then(|doc| {
                let ms = discovery_verified::verified_ms(&doc)?;
                Some(((ms.max(0) / 1000) as u64, doc.by.to_string()))
            });
            Some(DiscoveryWord::Verified { protocol, device_id, proof })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECORD: &[u8] = br#"{"schemaVersion":1,"protocol":"midi","deviceId":"midi:Keystation","deviceClass":"MIDI Source",
        "make":"-","model":"Keystation","address":"Keystation","status":"discovered",
        "firstSeen":"2026-10-31T10:00:00.000Z","lastSeen":"2026-10-31T10:00:00.000Z",
        "extra":{"midi":{"direction":"input","portIndex":1}}}"#;

    #[test]
    fn the_three_documents_of_a_thing_are_read() {
        let t = "APK.audio/Discovery/midi/midi:Keystation";
        let doc = br#"{"lastDiscovered":"2026-09-26T04:22:31.214Z","lastOffline":null,"lastOnline":"2026-09-26T04:22:31.214Z"}"#;
        assert!(matches!(classify(t, doc), Some(DiscoveryWord::Status { doc: Some(_), .. })));
        assert!(matches!(classify(t, b""), Some(DiscoveryWord::Status { doc: None, .. })));
        let Some(DiscoveryWord::Record { record: Some(r), .. }) = classify(&format!("{t}/record"), RECORD) else { panic!() };
        assert_eq!(r.model, "Keystation");
        assert!(matches!(classify(&format!("{t}/record"), b""), Some(DiscoveryWord::Record { record: None, .. })));
        let v = classify(&format!("{t}/verified"), br#"{"verifiedAt":"2026-10-31T10:12:00.000Z","by":"midi"}"#);
        assert_eq!(
            v,
            Some(DiscoveryWord::Verified { protocol: "midi".into(), device_id: "midi:Keystation".into(), proof: Some((1_793_441_520, "midi".into())) })
        );
        assert_eq!(v.unwrap().thing_topic(), t);
    }

    #[test]
    fn the_rest_of_the_discovery_tree_is_not_a_thing() {
        assert!(classify("APK.audio/Discovery/_engine/status", b"{}").is_none());
        assert!(classify("APK.audio/Discovery/_death", b"{}").is_none());
        assert!(classify("APK.audio/Discovery/midi/midi:x/lastSeen", b"1").is_none());
        assert!(classify("APK.audio/System/Protocols/midi/Device/Input/Dev0/name", b"x").is_none());
        assert_eq!(SUBSCRIPTIONS[1], "APK.audio/Discovery/+/+/record");
    }

    #[test]
    fn a_device_id_with_an_underscore_protocol_is_read() {
        assert!(classify("APK.audio/Discovery/trunk_sim/trunk_sim:caster_01", b"").is_some());
    }
}
