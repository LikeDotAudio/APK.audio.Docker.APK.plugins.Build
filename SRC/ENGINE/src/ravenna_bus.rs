// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! RAVENNA / AES67 streams, as the engine hears them FROM THE BUS — Plugin-RAVENNA
//! browses mDNS and fetches each stream's SDP over RTSP; the engine reads what
//! it said.
//!
//! Owns: the two branches the engine reads for the RAVENNA tab and their parse.
//! Must not: send an RTSP DESCRIBE. One agent asking each node is enough.
//!
//! THE TOPICS (PLUGIN.RAVENNA `lib.rs`):
//!   · `APK.audio/System/Protocols/ravenna/Device/{host}/{stream}/{key}` — one
//!     field per topic (`format`, `destination`, `refclk`, …), QoS 0 and NOT
//!     retained, restated every 30 s. A stream leaves by no longer being said:
//!     there is no retraction, so liveness is how recently it was restated.
//!   · `APK.audio/System/Protocols/ravenna/Device/{host}/presence_topic` — the
//!     host's presence link.
//!   · `APK.audio/Discovery/ravenna/{id}` — retained presence JSON per device.

pub static SUBSCRIPTIONS: std::sync::LazyLock<[&'static str; 2]> = std::sync::LazyLock::new(|| {
    [
        crate::bus_topics::leak(format!("{}#", *DEVICE_PREFIX)),
        crate::bus_topics::leak(crate::bus_topics::presence_wildcard("ravenna")),
    ]
});
static DEVICE_PREFIX: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| crate::bus_topics::device_prefix("ravenna"));
static PRESENCE_PREFIX: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| crate::bus_topics::presence_prefix("ravenna"));

/// The plugin restates every 30 s; three missed restates is gone.
pub const STREAM_TTL_SECS: u64 = 90;

#[derive(Debug, Clone, PartialEq)]
pub enum RavennaBusMsg {
    /// One field of stream `{host}/{stream}`.
    Field { host: String, stream: String, key: String, value: String },
    /// A host's presence link.
    HostPresence { host: String, topic: String },
    /// A presence document; `None` is its retraction.
    Presence { topic: String, doc: Option<serde_json::Value> },
}

pub fn classify(topic: &str, payload: &[u8]) -> Option<RavennaBusMsg> {
    if let Some(rest) = topic.strip_prefix(DEVICE_PREFIX.as_str()) {
        let value = String::from_utf8_lossy(payload).trim().to_string();
        return match rest.split('/').collect::<Vec<_>>().as_slice() {
            [host, "presence_topic"] => Some(RavennaBusMsg::HostPresence { host: host.to_string(), topic: value }),
            [host, stream, key] if !value.is_empty() => Some(RavennaBusMsg::Field {
                host: host.to_string(),
                stream: stream.to_string(),
                key: key.to_string(),
                value,
            }),
            _ => None,
        };
    }
    let id = topic.strip_prefix(PRESENCE_PREFIX.as_str())?;
    if id.is_empty() || id.contains('/') || id.starts_with('_') {
        return None;
    }
    if payload.is_empty() {
        return Some(RavennaBusMsg::Presence { topic: topic.to_string(), doc: None });
    }
    let doc: serde_json::Value = serde_json::from_slice(payload).ok()?;
    doc.is_object().then(|| RavennaBusMsg::Presence { topic: topic.to_string(), doc: Some(doc) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_fields_host_links_and_presence_are_read() {
        let t = "APK.audio/System/Protocols/ravenna/Device/WBS-32ME-RIGHT_local/32ME-STREAM-1/destination";
        assert_eq!(
            classify(t, b"239.1.44.176"),
            Some(RavennaBusMsg::Field {
                host: "WBS-32ME-RIGHT_local".into(),
                stream: "32ME-STREAM-1".into(),
                key: "destination".into(),
                value: "239.1.44.176".into()
            })
        );
        assert!(matches!(
            classify("APK.audio/System/Protocols/ravenna/Device/WBS-32ME-RIGHT_local/presence_topic",
                     b"APK.audio/Discovery/ravenna/ravenna:WBS-32ME-RIGHT.local"),
            Some(RavennaBusMsg::HostPresence { .. })
        ));
        let doc = br#"{"lastDiscovered":"2026-09-26T04:22:59.119Z","lastOffline":null,"lastOnline":"2026-09-26T04:22:59.119Z"}"#;
        assert!(matches!(
            classify("APK.audio/Discovery/ravenna/ravenna:WBS-32ME-RIGHT.local", doc),
            Some(RavennaBusMsg::Presence { doc: Some(_), .. })
        ));
    }

    #[test]
    fn the_rest_of_the_branch_is_not_a_stream() {
        assert!(classify("APK.audio/System/Protocols/ravenna/config", b"{}").is_none());
        assert!(classify("APK.audio/System/Protocols/ravenna/Device/h/s/format", b"").is_none());
        assert!(classify("APK.audio/System/Protocols/ravenna/Device/h/s/x/y", b"1").is_none());
        assert!(classify("APK.audio/Discovery/sap/x", b"{}").is_none());
    }
}
