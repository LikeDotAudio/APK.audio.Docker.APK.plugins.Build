// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! What the agents said about each `reported` thing — its three retained
//! documents (`discovery_bus.rs`) — and which table rows the engine made of
//! it. ROAD-3437 step 3.
//!
//! This is NOT a live table: it mirrors the bus word for word, like
//! `RetainedMirror`. A thing's documents being erased forgets them here; its
//! ROWS leave their live tables only by dying (`state/wires/reported.rs`
//! retracts them, `bury` takes them in). Here rather than in `state/wires/`
//! because forgetting a document is a `remove`, and a wire never forgets.

use std::collections::BTreeMap;
use std::ops::Deref;

use apkaudio_contracts::device_record::DeviceRecord;

/// One row the engine made of a reported thing, by table.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum RowRef {
    Serial(String),
    Midi(String),
    Ravenna(String),
    PtpPlugin(String),
    Hardware((String, String, String)),
}

/// One reported thing's documents, as last said, and its rows.
#[derive(Debug, Clone, Default)]
pub struct ReportedThing {
    pub protocol: String,
    pub device_id: String,
    /// The status document, verbatim.
    pub status: Option<serde_json::Value>,
    pub record: Option<DeviceRecord>,
    /// (verified at, unix seconds; the agent that verified it).
    pub proof: Option<(u64, String)>,
    /// The rows on the live tables that this thing is, right now.
    pub rows: Vec<RowRef>,
}

impl ReportedThing {
    /// Nothing said and nothing on a table: nothing to remember.
    fn is_empty(&self) -> bool {
        self.status.is_none() && self.record.is_none() && self.proof.is_none() && self.rows.is_empty()
    }
}

/// Every reported thing, keyed by its status topic.
#[derive(Debug, Clone, Default)]
pub struct ReportedDocs {
    things: BTreeMap<String, ReportedThing>,
}

impl Deref for ReportedDocs {
    type Target = BTreeMap<String, ReportedThing>;
    fn deref(&self) -> &Self::Target {
        &self.things
    }
}

impl ReportedDocs {
    pub fn new() -> Self {
        Self::default()
    }

    /// The thing at `topic`, made when the mirror was not holding it.
    pub fn thing(&mut self, topic: &str, protocol: &str, device_id: &str) -> &mut ReportedThing {
        self.things.entry(topic.to_string()).or_insert_with(|| ReportedThing {
            protocol: protocol.to_string(),
            device_id: device_id.to_string(),
            ..ReportedThing::default()
        })
    }

    /// Record which rows `topic` is now; forget the thing once nothing about
    /// it is said and nothing of it is on a table.
    pub fn set_rows(&mut self, topic: &str, rows: Vec<RowRef>) {
        let forget = match self.things.get_mut(topic) {
            Some(t) => {
                t.rows = rows;
                t.is_empty()
            }
            None => false,
        };
        if forget {
            self.things.remove(topic);
        }
    }
}
