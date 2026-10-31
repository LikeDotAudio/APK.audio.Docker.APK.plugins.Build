// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! ONE LIFECYCLE FOR EVERY DISCOVERED THING: discovery → excitement → usage →
//! check → death. The rule book is `contracts/DISCOVERY-LIFECYCLE.md`; this is
//! the engine half of it.
//!
//! Every live table in `state/store.rs` is a [`LiveTable`] of rows that are
//! [`Discovered`]. A table offers `see` (a sighting: news, and the graveyard
//! row it exhumes), `touch`, `reap` (TTL), `reap_agents` (a reported thing
//! dies with its agent) and `retract` (someone said it left). It offers no
//! `remove`, `retain` or `clear`: a thing leaves a table only as a [`Death`],
//! and a death reaches the graveyard only through `DiscoveryState::bury`
//! (`bury.rs`). `check.sh lifecycle` holds the rest of the tree to that.
//!
//! Only `mod` and `pub use` lines below.

mod model;
mod table;
mod agents;
mod bury;
mod kinds;
mod retained;
mod reported;
#[cfg(test)]
mod tests;

pub use model::{Death, Discovered, KnownBy, Seen};
pub use table::LiveTable;
pub use agents::AgentPulses;
pub use kinds::{PluginPtpClock, SerialInstrument};
pub use reported::{ReportedDocs, ReportedThing, RowRef};
pub use retained::RetainedMirror;
