// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! MIDI ports, as the engine hears them FROM THE BUS — Plugin-MIDI owns the
//! ALSA sequencer (`/dev/snd/seq`), so the engine reads what it said.
//!
//! Owns: the two branches the engine reads for the MIDI tab and their parse.
//! Must not: open a MIDI port. The sequencer is the plugin's; a second client
//! here would be a second subscriber on every port it connects.
//!
//! THE TOPICS (PLUGIN.MIDI `mqtt_publish.rs`):
//!   · `APK.audio/System/Protocols/midi/Device/{Input|Output}/Dev{n}/{leaf}` —
//!     retained attributes, one per leaf: `name`, `type`, `presence_topic`,
//!     and the `Read` / `Write` command pair. An empty retained `name` is the
//!     retraction of the port at that index.
//!   · `APK.audio/Discovery/midi/{id}` — retained presence JSON per port NAME
//!     (`lastOnline` / `lastOffline` / `lastDiscovered`). It outlives the port:
//!     a departed port is still here, stamped offline.

pub static SUBSCRIPTIONS: std::sync::LazyLock<[&'static str; 2]> = std::sync::LazyLock::new(|| {
    [
        crate::bus_topics::leak(format!("{}#", *DEVICE_PREFIX)),
        crate::bus_topics::leak(crate::bus_topics::presence_wildcard("midi")),
    ]
});
static DEVICE_PREFIX: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| crate::bus_topics::device_prefix("midi"));
static PRESENCE_PREFIX: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| crate::bus_topics::presence_prefix("midi"));

/// The kernel's loopback. Always there, so it is a port but never evidence
/// that anything is plugged in.
pub fn is_through(name: &str) -> bool {
    name.starts_with("Midi Through")
}

#[derive(Debug, Clone, PartialEq)]
pub enum MidiBusMsg {
    /// One attribute of the port at `{Input|Output}/Dev{n}` (`key`).
    Leaf { key: String, leaf: String, value: String },
    /// A presence document; `None` is its retraction.
    Presence { topic: String, doc: Option<serde_json::Value> },
}

/// `Some` for a port attribute or presence document, `None` for the command
/// pair and everything else.
pub fn classify(topic: &str, payload: &[u8]) -> Option<MidiBusMsg> {
    if let Some(rest) = topic.strip_prefix(DEVICE_PREFIX.as_str()) {
        let parts: Vec<&str> = rest.split('/').collect();
        let [dir, dev, leaf] = parts.as_slice() else { return None };
        if !matches!(*dir, "Input" | "Output") || !dev.starts_with("Dev") {
            return None;
        }
        if !matches!(*leaf, "name" | "type" | "presence_topic") {
            return None;
        }
        return Some(MidiBusMsg::Leaf {
            key: format!("{dir}/{dev}"),
            leaf: leaf.to_string(),
            value: String::from_utf8_lossy(payload).trim().to_string(),
        });
    }
    let id = topic.strip_prefix(PRESENCE_PREFIX.as_str())?;
    if id.is_empty() || id.contains('/') || id.starts_with('_') {
        return None;
    }
    if payload.is_empty() {
        return Some(MidiBusMsg::Presence { topic: topic.to_string(), doc: None });
    }
    let doc: serde_json::Value = serde_json::from_slice(payload).ok()?;
    doc.is_object().then(|| MidiBusMsg::Presence { topic: topic.to_string(), doc: Some(doc) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_leaves_are_read_and_the_command_pair_is_not() {
        let t = "APK.audio/System/Protocols/midi/Device/Input/Dev0/name";
        assert_eq!(
            classify(t, b"Midi Through:Midi Through Port-0 14:0"),
            Some(MidiBusMsg::Leaf {
                key: "Input/Dev0".into(),
                leaf: "name".into(),
                value: "Midi Through:Midi Through Port-0 14:0".into()
            })
        );
        assert!(classify("APK.audio/System/Protocols/midi/Device/Input/Dev0/Read", b"").is_none());
        assert!(classify("APK.audio/System/Protocols/midi/Device/Sideways/Dev0/name", b"x").is_none());
        assert!(classify("APK.audio/System/Protocols/midi/config", b"{}").is_none());
    }

    #[test]
    fn presence_documents_and_their_retraction() {
        let t = "APK.audio/Discovery/midi/midi:Keystation-88";
        let doc = br#"{"lastDiscovered":"2026-09-26T04:22:31.214Z","lastOffline":null,"lastOnline":"2026-09-26T04:22:31.214Z"}"#;
        assert!(matches!(classify(t, doc), Some(MidiBusMsg::Presence { doc: Some(_), .. })));
        assert!(matches!(classify(t, b""), Some(MidiBusMsg::Presence { doc: None, .. })));
        assert!(classify("APK.audio/Discovery/midi/_flows", doc).is_none());
        assert!(classify("APK.audio/Discovery/dante/x", doc).is_none());
    }

    #[test]
    fn through_is_not_hardware() {
        assert!(is_through("Midi Through:Midi Through Port-0 14:0"));
        assert!(!is_through("Keystation 88 MK3:Keystation 88 MK3 MIDI 1 20:0"));
    }
}
