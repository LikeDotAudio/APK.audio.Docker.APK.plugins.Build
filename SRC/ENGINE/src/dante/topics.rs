// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The topic contract: what the engine reads off the controller's branch,
//! where it files flows, and which leaves a Dante device owns.

/// Everything under the controller's branch.
pub const DANTE_ROOT: &str = "APK.audio/System/Protocols/dante";
/// One retained `model::Device` per device.
pub const SNAPSHOT_FILTER: &str = "APK.audio/System/Protocols/dante/Device/+/snapshot";
/// The whole routing matrix, retained.
pub const ROUTING_TOPIC: &str = "APK.audio/System/Protocols/dante/Routing";
/// One ephemeral JSON object per controller event.
pub const EVENT_TOPIC: &str = "APK.audio/System/Protocols/dante/Event";

/// Where the engine files each flow it derives, one retained JSON per flow.
pub const FLOW_TOPIC_ROOT: &str = "APK.audio/Discovery/dante/_flow";
/// One retained array summarising every flow.
pub const FLOWS_SUMMARY_TOPIC: &str = "APK.audio/Discovery/dante/_flows";

/// What the engine subscribes to, in one place so `/api/looking-for`, the
/// README and the connection thread cannot disagree.
pub const SUBSCRIPTIONS: [&str; 3] = [SNAPSHOT_FILTER, ROUTING_TOPIC, EVENT_TOPIC];

/// Is this one of the topics [`SUBSCRIPTIONS`] names — the ones `classify`
/// is meant to read? Anything else under [`DANTE_ROOT`] reaches the engine
/// through capture's wider subscription and is not this reader's business.
pub fn reads(topic: &str) -> bool {
    topic == ROUTING_TOPIC
        || topic == EVENT_TOPIC
        || topic
            .strip_prefix("APK.audio/System/Protocols/dante/Device/")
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
