// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The topic contract: what the engine reads off the controller's branch,
//! where it files flows, and which leaves a Dante device owns.

use std::sync::LazyLock;

use crate::bus_topics::{leak, presence_prefix, protocol, protocol_path};

// Built from the contract's builders (`crate::bus_topics`), not spelled here
// (audit 2026-10-30). `'static`, as the constants they replace were.

/// Everything under the controller's branch: `…/Protocols/dante`.
pub static DANTE_ROOT: LazyLock<&'static str> = LazyLock::new(|| leak(protocol("dante")));
/// One retained `model::Device` per device: `…/dante/Device/+/snapshot`.
pub static SNAPSHOT_FILTER: LazyLock<&'static str> =
    LazyLock::new(|| leak(format!("{}/Device/+/snapshot", *DANTE_ROOT)));
/// The whole routing matrix, retained: `…/dante/Routing`.
pub static ROUTING_TOPIC: LazyLock<&'static str> = LazyLock::new(|| leak(protocol_path("dante", &["Routing"])));
/// One ephemeral JSON object per controller event: `…/dante/Event`.
pub static EVENT_TOPIC: LazyLock<&'static str> = LazyLock::new(|| leak(protocol_path("dante", &["Event"])));

/// Where the engine files each flow it derives, one retained JSON per flow:
/// `APK.audio/Discovery/dante/_flow`.
pub static FLOW_TOPIC_ROOT: LazyLock<&'static str> = LazyLock::new(|| leak(format!("{}_flow", presence_prefix("dante"))));
/// One retained array summarising every flow: `APK.audio/Discovery/dante/_flows`.
pub static FLOWS_SUMMARY_TOPIC: LazyLock<&'static str> =
    LazyLock::new(|| leak(format!("{}_flows", presence_prefix("dante"))));

/// What the engine subscribes to, in one place so `/api/looking-for`, the
/// README and the connection thread cannot disagree.
pub static SUBSCRIPTIONS: LazyLock<[&'static str; 3]> = LazyLock::new(|| [*SNAPSHOT_FILTER, *ROUTING_TOPIC, *EVENT_TOPIC]);

/// Is this one of the topics [`SUBSCRIPTIONS`] names — the ones `classify`
/// is meant to read? Anything else under [`DANTE_ROOT`] reaches the engine
/// through capture's wider subscription and is not this reader's business.
pub fn reads(topic: &str) -> bool {
    topic == *ROUTING_TOPIC
        || topic == *EVENT_TOPIC
        || topic
            .strip_prefix(*DANTE_ROOT)
            .and_then(|rest| rest.strip_prefix("/Device/"))
            .and_then(|rest| rest.strip_suffix("/snapshot"))
            .is_some_and(|segment| !segment.is_empty() && !segment.contains('/'))
}

/// The per-device leaves the Dante plugin keeps retained beside the snapshot
/// (`PLUGIN.DANTE/SRC/src/lib.rs` `DEVICE_KEYS`). A death erases every one of
/// them — the retained tree answers "what is on this network now".
pub const DEVICE_LEAVES: [&str; 14] = [
    "device", "manufacturer", "model", "discovery", "services", "channels",
    "addresses", "mac", "vendor", "port", "hostname", "status", "last_online",
    "online_since",
];

/// The per-channel leaves (`CHANNEL_KEYS` there), under `.../Channel/{ch}/`.
pub const CHANNEL_LEAVES: [&str; 11] = [
    "channel", "device", "id", "sample_rate", "bit_depth", "latency_ms",
    "frames_per_packet", "flow_channels", "redundancy", "last_online",
    "online_since",
];
