// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Dante, as the engine hears it FROM THE BUS — the Dante controller's
//! (`apkaudio-dante`, container `Plugin-DANTE`) retained device snapshots,
//! its routing matrix and its event stream, read back into engine-local types.
//!
//! Owns: the topic contract the engine consumes (which topics, what a
//! zero-length payload means, which leaves a Dante device owns so a death can
//! erase them) and the tolerant parse of the controller's JSON into
//! [`DanteDeviceEntry`] / [`DanteRoute`]. Must not: talk to a Dante device, or
//! link `apkaudio-dante`.
//!
//! WHY NOT DEPEND ON THE DANTE CRATE. The bus is the only coupling between the
//! controller and the engine, and it stays that way on purpose: the engine is a
//! supervisor that kills and relaunches that plugin, and a supervisor that
//! cannot build while the thing it supervises is mid-edit is not supervising
//! anything. So the controller's `model::Device` is read here as
//! `serde_json::Value` and pulled apart by field name — every field optional,
//! every unknown field ignored. A controller that adds a field breaks nothing;
//! one that renames a field blanks one column, not the engine.
//!
//! THE TOPICS (contract: `DANTE_CONTRACT.md`, "MQTT topic contract"):
//!   · `APK.audio/System/Protocols/dante/Device/{seg}/snapshot` — retained JSON
//!     of one `model::Device`. `{seg}` is `sanitize_segment(name)`. A
//!     zero-length retained publish CLEARS it (rename, or an erase — ours).
//!     `"online": false` is the controller saying the device LEFT.
//!   · `APK.audio/System/Protocols/dante/Routing` — retained JSON array of
//!     `model::Subscription`, the whole matrix every time.
//!   · `APK.audio/System/Protocols/dante/Event` — ephemeral, one JSON object
//!     per controller hook event: `{kind, device, ts, …}`.
//!
//! AND ONE THE ENGINE WRITES — the flows (see [`DanteFlowEntry`]):
//!   · `APK.audio/Discovery/dante/_flow/{seg}/{tx|rx}-{id}` — retained JSON of
//!     one flow the device REPORTED, channels nested, routing joined in.
//!   · `APK.audio/Discovery/dante/_flow/{seg}/rx-from-{peer seg}` — retained
//!     JSON of one flow the engine INFERRED from the device's subscriptions
//!     (`"origin": "inferred"`), because modern devices list their receive
//!     flows without the channels in them.
//!   · `APK.audio/Discovery/dante/_flows` — retained JSON array, one summary
//!     row per flow, channels counted rather than nested.


mod device;
mod flows;
mod json;
mod msg;
mod owned;
mod route;
mod topics;
#[cfg(test)]
pub(crate) mod tests;

pub use device::{DanteChannelEntry, DanteDeviceEntry};
pub use flows::{join_destinations, parse_flows, DanteFlowEntry, ORIGIN_INFERRED};
pub use msg::{classify, event_is_news, DanteMsg};
pub use route::{parse_route, parse_routes, status_label, summarise, DanteRoute, DanteSubscriptionSummary};
pub use topics::*;
