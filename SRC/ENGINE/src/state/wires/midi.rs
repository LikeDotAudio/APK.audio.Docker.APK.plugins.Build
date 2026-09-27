// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Plugin-MIDI's ports and presence documents, read off the bus, and the MIDI tab.

use serde::{Deserialize, Serialize};

use crate::state::{now_secs, DiscoveryState};

/// One MIDI port as Plugin-MIDI describes it on the bus (`midi_bus.rs`).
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
    pub fn record_midi_bus(&mut self, msg: crate::midi_bus::MidiBusMsg) {
        use crate::midi_bus::MidiBusMsg;
        let now = now_secs();
        match msg {
            // An empty `name` is Plugin-MIDI retracting the port at that index.
            MidiBusMsg::Leaf { key, leaf, value } if leaf == "name" && value.is_empty() => {
                if let Some(gone) = self.midi_ports.remove(&key) {
                    self.add_event("midi", "midi", &format!("MIDI port gone: {}", gone.name),
                        serde_json::json!({"action": "midi_port_gone", "port": gone.name, "direction": gone.direction}));
                }
            }
            MidiBusMsg::Leaf { key, leaf, value } => {
                let direction = if key.starts_with("Input/") { "input" } else { "output" };
                let entry = self.midi_ports.entry(key.clone()).or_insert_with(|| MidiPortEntry {
                    key,
                    direction: direction.to_string(),
                    name: String::new(),
                    presence_topic: String::new(),
                    first_seen: now,
                    last_seen: now,
                });
                entry.last_seen = now;
                match leaf.as_str() {
                    "name" if entry.name != value => {
                        let was_new = entry.name.is_empty();
                        entry.name = value.clone();
                        if was_new {
                            let dir = entry.direction.clone();
                            self.add_event("midi", "midi", &format!("MIDI {dir} port: {value}"),
                                serde_json::json!({"action": "midi_port_seen", "port": value, "direction": dir}));
                        }
                    }
                    "type" if matches!(value.as_str(), "input" | "output") => entry.direction = value,
                    "presence_topic" => entry.presence_topic = value,
                    _ => {}
                }
            }
            MidiBusMsg::Presence { topic, doc: Some(doc) } => {
                self.midi_presence.insert(topic, doc);
            }
            MidiBusMsg::Presence { topic, doc: None } => {
                self.midi_presence.remove(&topic);
            }
        }
    }

    /// True while Plugin-MIDI describes a port that is not the kernel's
    /// loopback — what keeps its idle timer honest (a touch, never a launch).
    pub fn midi_hardware_present(&self) -> bool {
        self.midi_ports.values().any(|p| !p.name.is_empty() && !crate::midi_bus::is_through(&p.name))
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
                    "through": crate::midi_bus::is_through(&p.name),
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
