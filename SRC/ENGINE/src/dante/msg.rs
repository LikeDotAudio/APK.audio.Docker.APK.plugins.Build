// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! What one publish on the Dante branch is, and which events are news.

use serde_json::Value;

use crate::dante::{parse_routes, DanteRoute, DANTE_ROOT, EVENT_TOPIC, ROUTING_TOPIC};

/// One message off the Dante branch, already classified and parsed.
#[derive(Debug, Clone)]
pub enum DanteMsg {
    /// `payload: None` is the zero-length clear.
    Snapshot { segment: String, payload: Option<Value>, retained: bool },
    /// `routes: None` is the zero-length clear.
    Routing { routes: Option<Vec<DanteRoute>>, retained: bool },
    Event { event: Value, retained: bool },
}

/// Read one publish. `None` for a topic that is not ours, or a payload that is
/// not the JSON the contract promises — a malformed message is dropped, never
/// allowed to invent a device.
///
/// `retained` is the MQTT RETAIN flag AS RECEIVED: set only on the broker's
/// replay when we subscribe, clear on a live forward. That difference is the
/// whole of the "is this evidence?" question — see `DiscoveryState::record_dante`.
pub fn classify(topic: &str, payload: &[u8], retained: bool) -> Option<DanteMsg> {
    let empty = payload.iter().all(|b| b.is_ascii_whitespace());
    if topic == *ROUTING_TOPIC {
        if empty {
            return Some(DanteMsg::Routing { routes: None, retained });
        }
        let v: Value = serde_json::from_slice(payload).ok()?;
        return Some(DanteMsg::Routing { routes: Some(parse_routes(&v)?), retained });
    }
    if topic == *EVENT_TOPIC {
        if empty {
            return None;
        }
        let v: Value = serde_json::from_slice(payload).ok()?;
        return v.is_object().then_some(DanteMsg::Event { event: v, retained });
    }
    let rest = topic.strip_prefix(*DANTE_ROOT)?.strip_prefix("/Device/")?;
    let segment = rest.strip_suffix("/snapshot")?;
    if segment.is_empty() || segment.contains('/') {
        return None;
    }
    if empty {
        return Some(DanteMsg::Snapshot { segment: segment.to_string(), payload: None, retained });
    }
    let v: Value = serde_json::from_slice(payload).ok()?;
    v.is_object().then(|| DanteMsg::Snapshot { segment: segment.to_string(), payload: Some(v), retained })
}

/// Is this event kind worth a line in the activity log? Metering is a
/// firehose and `device_updated` fires on every re-read; both still count as
/// evidence, they are just not news.
pub fn event_is_news(kind: &str) -> bool {
    let k = kind.to_ascii_lowercase();
    !(k.contains("meter") || k == "device_updated" || k == "deviceupdated")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dante::tests::stagebox_json;

    #[test]
    fn classify_reads_the_three_topics_and_nothing_else() {
        let snap = serde_json::to_vec(&stagebox_json(true)).unwrap();
        match classify("APK.audio/System/Protocols/dante/Device/Stagebox/snapshot", &snap, true) {
            Some(DanteMsg::Snapshot { segment, payload: Some(_), retained: true }) => {
                assert_eq!(segment, "Stagebox")
            }
            other => panic!("not a snapshot: {other:?}"),
        }
        // Zero-length is the MQTT erase.
        assert!(matches!(
            classify("APK.audio/System/Protocols/dante/Device/Stagebox/snapshot", b"", false),
            Some(DanteMsg::Snapshot { payload: None, .. })
        ));
        // A leaf is not a snapshot; a nested path is not a device.
        assert!(classify("APK.audio/System/Protocols/dante/Device/Stagebox/model", b"x", false).is_none());
        assert!(classify("APK.audio/System/Protocols/dante/Device/A/Channel/B/snapshot", b"{}", false).is_none());
        // Garbage is dropped, not turned into a device.
        assert!(classify("APK.audio/System/Protocols/dante/Device/X/snapshot", b"not json", false).is_none());
        assert!(classify("APK.audio/System/Protocols/dante/Device/X/snapshot", b"[1]", false).is_none());

        let routing = br#"[{"rx_device":"B","rx_channel":2,"rx_channel_name":"r2","tx_device":"A","tx_channel_name":"t","status":"unresolved"},
                           {"rx_device":"A","rx_channel":1,"rx_channel_name":"r1","tx_device":"B","tx_channel_name":"t","status":"in_progress"}]"#;
        match classify(*ROUTING_TOPIC, routing, false) {
            Some(DanteMsg::Routing { routes: Some(r), retained: false }) => {
                assert_eq!(r.len(), 2);
                assert_eq!(r[0].rx_device, "A", "sorted by receiver");
                assert_eq!(r[1].category, "unresolved");
            }
            other => panic!("not routing: {other:?}"),
        }
        assert!(matches!(classify(*ROUTING_TOPIC, b"", true), Some(DanteMsg::Routing { routes: None, .. })));
        assert!(classify(*ROUTING_TOPIC, b"{}", false).is_none(), "an object is not a matrix");

        assert!(matches!(
            classify(*EVENT_TOPIC, br#"{"kind":"device_left","device":"A","ts":1}"#, false),
            Some(DanteMsg::Event { .. })
        ));
        assert!(classify("APK.audio/System/Protocols/ptp/Device/x/snapshot", b"{}", false).is_none());
    }

    #[test]
    fn metering_is_evidence_but_not_news() {
        assert!(!event_is_news("metering"));
        assert!(!event_is_news("device_updated"));
        assert!(event_is_news("subscription_changed"));
        assert!(event_is_news("device_left"));
    }
}
