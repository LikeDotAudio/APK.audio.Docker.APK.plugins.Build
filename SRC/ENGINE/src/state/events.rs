// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The Live Activity Log: a ring of the engine's last hundred events.

use serde::{Deserialize, Serialize};

use crate::state::{iso_now, now_secs, DiscoveryState};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveryEventEntry {
    pub id: u64,
    pub timestamp: u64,
    pub iso_time: String,
    pub category: String, // "scanner", "ptp", "sap", "mdns", "launcher", "engine"
    pub protocol: String,
    pub summary: String,
    pub details: serde_json::Value,
}

impl DiscoveryState {
    pub fn add_event(&mut self, category: &str, protocol: &str, summary: &str, details: serde_json::Value) {
        let id = self.next_event_id;
        self.next_event_id += 1;
        let event = DiscoveryEventEntry {
            id,
            timestamp: now_secs(),
            iso_time: iso_now(),
            category: category.to_string(),
            protocol: protocol.to_string(),
            summary: summary.to_string(),
            details,
        };
        self.events.insert(0, event);
        if self.events.len() > 100 {
            self.events.truncate(100);
        }
    }
}
