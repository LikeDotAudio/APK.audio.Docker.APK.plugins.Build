// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Every topic root the engine reads or writes, built from `apkaudio_contracts`.
//!
//! AUDIT 2026-10-30 (Duplication). Each bus reader (`capture`, `midi_bus`,
//! `ravenna_bus`, `ptp_bus`, `visa_bus`, `ping`, `dante::topics`, `reporter`)
//! used to spell `"APK.audio/System/Protocols/"` and `"APK.audio/Discovery/"`
//! itself, so a contract topic that moved would have left them reading the old
//! one. They take their roots from here now, and this file takes them from the
//! contract's own builders (`topics::protocols`, `topics::protocols_wildcard`,
//! `topics::discovery_wildcard`, `baremetal_io::all_module_api`) — no root is
//! written down in this crate outside its tests.
//!
//! Built once, kept `'static`: the subscription lists are handed around as
//! `&'static str`, exactly as the constants they replace were.

use std::sync::LazyLock;

use apkaudio_contracts::{baremetal_io, topics};

fn strip_wildcard(filter: String, wildcard: &str) -> String {
    filter.strip_suffix(wildcard).map(str::to_string).unwrap_or(filter)
}

/// `APK.audio/System/Protocols/` — the root every module's tree hangs off.
pub static PROTOCOLS: LazyLock<String> = LazyLock::new(|| strip_wildcard(topics::protocols_wildcard(), "#"));

/// `APK.audio/Discovery/` — the retained presence documents.
pub static DISCOVERY: LazyLock<String> =
    LazyLock::new(|| strip_wildcard(topics::discovery_wildcard(None).expect("no protocol is valid"), "#"));

/// `APK.audio/System/Protocols/<proto>` — panics only on a token that is not
/// a topic segment, i.e. a literal in this crate that is wrong.
pub fn protocol(proto: &str) -> String {
    topics::protocols(proto, &[]).unwrap_or_else(|e| panic!("engine topic literal: {e}"))
}

/// `APK.audio/System/Protocols/<proto>/<path…>`.
pub fn protocol_path(proto: &str, path: &[&str]) -> String {
    topics::protocols(proto, path).unwrap_or_else(|e| panic!("engine topic literal: {e}"))
}

/// `APK.audio/System/Protocols/<proto>/Device/` — a device tree's prefix.
pub fn device_prefix(proto: &str) -> String {
    format!("{}/", protocol_path(proto, &["Device"]))
}

/// `APK.audio/Discovery/<proto>/` — one protocol's presence prefix.
pub fn presence_prefix(proto: &str) -> String {
    strip_wildcard(topics::discovery_wildcard(Some(proto)).unwrap_or_else(|e| panic!("engine topic literal: {e}")), "+")
}

/// `APK.audio/Discovery/<proto>/+` — one protocol's presence documents.
pub fn presence_wildcard(proto: &str) -> String {
    topics::discovery_wildcard(Some(proto)).unwrap_or_else(|e| panic!("engine topic literal: {e}"))
}

/// `APK.audio/Discovery/<proto>/<deviceId>` through `topics::discovery` (SDK
/// audit BM-06), for what the engine itself announces. An id the contract
/// refuses is logged and still published at [`presence_topic`], so a device
/// is never silently dropped; `identity::device_id_for` makes valid ones.
pub fn discovery_topic(proto: &str, device_id: &str) -> String {
    topics::discovery(proto, device_id).unwrap_or_else(|e| {
        eprintln!("⚠️  [discovery] {e}; publishing presence under the raw id");
        presence_topic(proto, device_id)
    })
}

/// `APK.audio/Discovery/<proto>/<id>` with no validation of `id` — for the
/// patrol and the graveyard, which erase what a plugin wrote whatever it
/// wrote (an id that `topics::discovery` would refuse must still be erasable).
pub fn presence_topic(proto: &str, id: &str) -> String {
    format!("{}{proto}/{id}", *DISCOVERY)
}

/// `APK.audio/System/Protocols/+/incoming/api` — every runner's self-description.
pub static ALL_MODULE_API: LazyLock<String> = LazyLock::new(baremetal_io::all_module_api);

/// `{prefix}` → `&'static str`, for the lists that are passed as such.
pub fn leak(topic: String) -> &'static str {
    Box::leak(topic.into_boxed_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The wire strings, pinned: the builders must still produce what the
    /// plugins publish and the readers' tests feed in.
    #[test]
    fn the_roots_are_the_contracts_and_the_wire_is_unchanged() {
        assert_eq!(*PROTOCOLS, "APK.audio/System/Protocols/");
        assert_eq!(*DISCOVERY, "APK.audio/Discovery/");
        assert_eq!(protocol("dante"), "APK.audio/System/Protocols/dante");
        assert_eq!(device_prefix("midi"), "APK.audio/System/Protocols/midi/Device/");
        assert_eq!(presence_prefix("ravenna"), "APK.audio/Discovery/ravenna/");
        assert_eq!(presence_wildcard("midi"), "APK.audio/Discovery/midi/+");
        assert_eq!(presence_topic("sap", "sap:1.2.3.4"), "APK.audio/Discovery/sap/sap:1.2.3.4");
        assert_eq!(discovery_topic("sap", "sap:1.2.3.4"), "APK.audio/Discovery/sap/sap:1.2.3.4");
        assert_eq!(*ALL_MODULE_API, "APK.audio/System/Protocols/+/incoming/api");
    }
}
