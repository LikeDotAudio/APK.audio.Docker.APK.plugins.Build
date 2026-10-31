// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! PTP clocks as Plugin-PTP hears them — read FROM THE BUS.
//!
//! Owns: the one branch the engine reads for Plugin-PTP's clocks and its parse.
//! Must not: open a PTP socket. The engine already holds UDP 319/320 itself
//! (ptp.rs); what the plugin adds is LAYER 2 — gPTP / 802.1AS and PTP over
//! raw Ethernet (0x88F7), which the engine's UDP sniffer never sees. Without
//! this file a clock the plugin heard on L2 was on the bus and not on the page.
//!
//! THE TOPIC: `APK.audio/System/Protocols/ptp/Device/{seg}/{leaf}` — one
//! attribute per leaf (`clock_id`, `domain`, `messages` = "Pdelay_Req ×81, …",
//! `port`, `last_online` = -1 while heard, …). Empty payload retracts a leaf.

use std::collections::BTreeMap;

pub static SUBSCRIPTION: std::sync::LazyLock<&'static str> =
    std::sync::LazyLock::new(|| crate::bus_topics::leak(format!("{}+/+", *PREFIX)));
static PREFIX: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| crate::bus_topics::device_prefix("ptp"));

#[derive(Debug, Clone, PartialEq)]
pub struct PtpLeaf {
    pub seg: String,
    pub leaf: String,
    pub value: String,
}

pub fn classify(topic: &str, payload: &[u8]) -> Option<PtpLeaf> {
    let rest = topic.strip_prefix(PREFIX.as_str())?;
    let (seg, leaf) = rest.split_once('/')?;
    if seg.is_empty() || leaf.contains('/') {
        return None;
    }
    Some(PtpLeaf { seg: seg.to_string(), leaf: leaf.to_string(), value: String::from_utf8_lossy(payload).trim().to_string() })
}

/// "Pdelay_Req ×81, Sync ×3" → {Pdelay_Req: 81, Sync: 3}.
pub fn parse_messages(text: &str) -> BTreeMap<String, u64> {
    text.split(',')
        .filter_map(|part| {
            let (name, n) = part.trim().split_once('×')?;
            Some((name.trim().to_string(), n.trim().parse().ok()?))
        })
        .collect()
}

/// A clock identity with the separators taken out and upper-cased, so
/// `00:0A:92:FF:FE:01:56:A3`, `00-0A-92-…` and `000a92…` compare equal.
pub fn norm_identity(id: &str) -> String {
    id.chars().filter(|c| c.is_ascii_hexdigit()).collect::<String>().to_ascii_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_and_messages_are_read() {
        let l = classify("APK.audio/System/Protocols/ptp/Device/00_0A_92_FF_FE_01_56_A3-1-d0/messages", "Pdelay_Req ×81".as_bytes()).unwrap();
        assert_eq!((l.seg.as_str(), l.leaf.as_str()), ("00_0A_92_FF_FE_01_56_A3-1-d0", "messages"));
        assert_eq!(parse_messages("Pdelay_Req ×81, Sync ×3").get("Sync"), Some(&3));
        assert!(classify("APK.audio/System/Protocols/ptp/Agent/state", b"listening").is_none());
        assert_eq!(norm_identity("00-07-F5-FF-FE-42-06-A2"), norm_identity("00:07:f5:ff:fe:42:06:a2"));
    }
}
