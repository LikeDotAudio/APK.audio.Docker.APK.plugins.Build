// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! What a discovered thing must say about itself, and what a sighting and a
//! death hand back.

use crate::state::DeathRecord;

/// How many deaths the graveyard keeps, newest first. One number: the reaper
/// kept 50 and the patrol 100, so the graveyard's length depended on which of
/// them had buried last.
pub const DEATHS_KEPT: usize = 100;

/// How the engine knows a thing is there (the rule book's "Check" table).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KnownBy {
    /// The engine asks the thing itself (LAN SCPI/LXI, the kernel's sysfs).
    Probed,
    /// The thing announces itself and the engine's sniffer hears it (mDNS, PTP, SAP).
    Heard,
    /// A plugin agent vouches for it. It dies with that agent.
    Reported { agent: String },
}

/// One row of a live table.
pub trait Discovered {
    /// The graveyard `kind` ("mdns", "device", "midi", …).
    fn kind(&self) -> String;
    /// The MQTT branch it was published under (plugin token or protocol).
    fn protocol(&self) -> String;
    fn label(&self) -> String;
    /// Where it is: an address, a tty, a USB key, or "—".
    fn address(&self) -> String;
    fn known_by(&self) -> KnownBy;
    fn first_seen(&self) -> u64;
    /// The last moment it answered as itself (`last_seen` for an announcement).
    fn verified_at(&self) -> u64;
    /// Set `verified_at`: the thing was proven again, now.
    fn stamp(&mut self, now: u64);
    /// Only the retained topics THIS ENGINE wrote for it. Never an agent's tree.
    fn owned_topics(&self) -> Vec<String>;
    /// The reason for a death by silence, in words.
    fn silence(&self, silent: u64, ttl: u64) -> String {
        format!("not proven for {silent}s (TTL {ttl}s)")
    }
    /// The `on-sighting` plugin a thing of this kind is served by, if any. Its
    /// last live thing dying orphans it (`bury`).
    fn plugin(&self) -> Option<String> {
        None
    }
    /// Is this row evidence that its plugin is serving (`serving`)? Midi
    /// Through is a port and never a reason; a Dante box the controller says
    /// left is not one either.
    fn serves(&self, _now: u64) -> bool {
        true
    }
    /// The graveyard id; the table key unless the kind names itself otherwise.
    fn grave_id(&self, key: &str) -> String {
        key.to_string()
    }
    /// Can the Resurrect button probe it? Never a tty or a USB key.
    fn can_probe(&self) -> bool {
        matches!(self.known_by(), KnownBy::Probed)
    }
}

/// What one sighting did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Seen {
    /// The table was not holding this key: first sighting, or back from death.
    pub news: bool,
    /// News of a heard/probed thing with a plugin: the plugin to excite. A
    /// reported thing never excites — its agent is the one reporting it, and a
    /// message that could start its own author is a loop (coordinator/dante.rs).
    pub excite: Option<String>,
    /// (kind, graveyard id) to take out of the graveyard: a fresh sighting is proof.
    pub exhume: Option<(String, String)>,
}

/// A thing off its table, on its way to the graveyard.
#[derive(Debug, Clone)]
pub struct Death {
    pub record: DeathRecord,
    /// The plugin that served it (`Discovered::plugin`).
    pub plugin: Option<String>,
    /// Whether this death may orphan that plugin. A death of silence on the
    /// agent's side, or of the agent itself, never does: a dead agent is the
    /// watchdog's business, and executing a plugin for its own silence is the
    /// loop orphans.rs describes for Dante.
    pub may_orphan: bool,
}
