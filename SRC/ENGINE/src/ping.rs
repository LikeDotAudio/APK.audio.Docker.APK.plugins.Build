// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Ping, as the engine hears it FROM THE BUS — `apkaudio-ping` (container
//! `Plugin-PING`) says one JSON document per host that answered its ICMP echo.
//!
//! Owns: the one topic the engine reads and the tolerant parse of it. Must
//! not: send a ping, or link `apkaudio-ping` — the bus is the only coupling,
//! for the same reason `dante.rs` gives.
//!
//! THE TOPIC: `APK.audio/System/Protocols/ping/Device/{ip}` — unretained JSON,
//! said on change and restated every 30 s. There is no retraction: a host that
//! stops answering simply stops being said, and [`PING_TTL_SECS`] ages it out.

use serde::{Deserialize, Serialize};

pub static SUBSCRIPTION: std::sync::LazyLock<&'static str> =
    std::sync::LazyLock::new(|| crate::bus_topics::leak(format!("{}+", *PREFIX)));
static PREFIX: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| crate::bus_topics::device_prefix("ping"));

/// A host is live while its document was heard this recently: three restates,
/// so one lost QoS-0 message does not flicker a row.
pub const PING_TTL_SECS: u64 = 95;

/// What one document says. Every field but the address is optional.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PingSeen {
    pub ip: String,
    pub mac: Option<String>,
    pub hostname: Option<String>,
    pub vendor: Option<String>,
    pub rtt_ms: Option<f64>,
}

/// `Some` for a readable host document, `None` for anything else.
pub fn classify(topic: &str, payload: &[u8]) -> Option<PingSeen> {
    let segment = topic.strip_prefix(PREFIX.as_str())?;
    if segment.contains('/') {
        return None;
    }
    let doc: serde_json::Value = serde_json::from_slice(payload).ok()?;
    let text = |k: &str| doc.get(k).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    Some(PingSeen {
        ip: text("ip")?,
        mac: text("mac"),
        hostname: text("hostname"),
        vendor: text("vendor"),
        rtt_ms: doc.get("rtt_ms").and_then(|v| v.as_f64()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_document_is_read_and_anything_else_is_not() {
        let t = "APK.audio/System/Protocols/ping/Device/44_44_44_222";
        let got = classify(t, br#"{"ip":"44.44.44.222","mac":"00:30:D3:0A:1B:2C","hostname":null,"rtt_ms":0.41}"#).unwrap();
        assert_eq!(got.ip, "44.44.44.222");
        assert_eq!(got.mac.as_deref(), Some("00:30:D3:0A:1B:2C"));
        assert_eq!(got.hostname, None);
        assert_eq!(got.rtt_ms, Some(0.41));
        assert_eq!(classify(t, b"not json"), None);
        assert_eq!(classify(&format!("{t}/extra"), br#"{"ip":"1.2.3.4"}"#), None);
        assert_eq!(classify("APK.audio/System/Protocols/sap/Device/x", br#"{"ip":"1.2.3.4"}"#), None);
    }
}
