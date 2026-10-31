// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Plugin-MIDI's ports and presence documents, and the MIDI tab. The ports
//! are built from `Discovery/midi/+/record` (`extra.midi.ports`) by
//! `reported.rs`; the presence documents are its status documents, mirrored
//! as said. A port name ALSA gives both directions is one record and two rows.

use serde::{Deserialize, Serialize};

use crate::state::{now_secs, Discovered, DiscoveryState};

/// The kernel's loopback. Always there, so it is a port but never evidence
/// that anything is plugged in.
pub fn is_through(name: &str) -> bool {
    name.starts_with("Midi Through")
}

/// One MIDI port as Plugin-MIDI's record describes it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MidiPortEntry {
    /// `{Input|Output}/Dev{n}` — the plugin's index, not an identity.
    pub key: String,
    pub direction: String,
    pub name: String,
    pub presence_topic: String,
    pub first_seen: u64,
    pub last_seen: u64,
}

impl DiscoveryState {
    /// True while Plugin-MIDI describes a port that is not the kernel's
    /// loopback — what keeps its idle timer honest (a touch, never a launch).
    pub fn midi_hardware_present(&self) -> bool {
        let now = now_secs();
        self.midi_ports.values().any(|p| p.serves(now))
    }

    /// The MIDI tab: the ports Plugin-MIDI has attached, inputs first, each
    /// with its presence document; then the presence documents no current port
    /// claims — ports that were here and left.
    pub fn midi_json(&self) -> serde_json::Value {
        let mut ports: Vec<&MidiPortEntry> = self.midi_ports.values().filter(|p| !p.name.is_empty()).collect();
        ports.sort_by(|a, b| (a.direction != "input", &a.key).cmp(&(b.direction != "input", &b.key)));
        let claimed: std::collections::HashSet<&str> = ports.iter().map(|p| p.presence_topic.as_str()).collect();
        let ports_json: Vec<serde_json::Value> = ports
            .iter()
            .map(|p| {
                serde_json::json!({
                    "key": p.key,
                    "direction": p.direction,
                    "name": p.name,
                    "through": is_through(&p.name),
                    "presence_topic": p.presence_topic,
                    "presence": self.midi_presence.get(&p.presence_topic),
                    "first_seen": p.first_seen,
                    "last_seen": p.last_seen,
                })
            })
            .collect();
        let departed: Vec<serde_json::Value> = self
            .midi_presence
            .iter()
            .filter(|(t, _)| !claimed.contains(t.as_str()))
            .map(|(t, doc)| serde_json::json!({"topic": t, "presence": doc}))
            .collect();
        serde_json::json!({ "ports": ports_json, "departed": departed })
    }
}
