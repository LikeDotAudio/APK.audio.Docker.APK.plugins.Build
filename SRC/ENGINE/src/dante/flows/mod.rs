// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Dante flows: what actually goes on the wire, reported by the device or
//! inferred by the engine from its subscriptions.

// ── FLOWS ────────────────────────────────────────────────────────────────────
//
// A Dante flow is what actually goes on the wire: one RTP stream carrying up to
// N channels, unicast to one receiver or multicast to a group. The controller
// reports each device's flows as `model::Flow` — `{id, direction, multicast,
// address, port, channels: [channel numbers in slot order], sample_rate,
// encoding, latency_us, peer}` — and says nothing about which channel is which
// or who is listening. That is joined here: names from the device's own
// channel maps, the receive side's sources from its own subscriptions, and the
// transmit side's receivers from the whole routing matrix.
//
// REPORTED VS INFERRED. Modern Dante firmware lists its RX flows with an
// EMPTY channel list, and some devices list no flows at all. The receive side
// is still knowable — the subscriptions say which rx channel listens to which
// tx channel on which device — so those subscriptions are grouped by
// transmitter into one `rx-from-{peer}` row each. Such a row is marked
// `origin: "inferred"` everywhere it appears: it describes the routing, not a
// packet stream the device vouched for (a unicast subscription to one peer
// could in truth span two flows, or ride a multicast one).

mod join;
mod links;
mod model;
mod parse;

pub use join::join_destinations;
pub use model::{DanteFlowEntry, ORIGIN_INFERRED};
pub use parse::parse_flows;
