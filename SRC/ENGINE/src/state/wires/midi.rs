// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Plugin-MIDI's ports and presence documents, read off the bus, and the MIDI tab.

use serde::{Deserialize, Serialize};

use crate::state::{now_secs, DeathRecord, Discovered, DiscoveryState};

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
    /// Fold one Plugin-MIDI word in. Returns the death it caused, if any —
    /// already in the graveyard; the caller reports it.
    ///
    /// A MIDI PORT IS A REPORTED THING. Its leaves are retained and never
    /// restated, so Plugin-MIDI's own pulse is what keeps it verified: it dies
    /// when the agent retracts it (an empty `name`: unplugged) or when the
    /// agent is not live (`reap_reported`), and comes back when the agent
    /// describes it again.
    pub fn record_midi_bus(&mut self, msg: crate::midi_bus::MidiBusMsg) -> Option<DeathRecord> {
        use crate::midi_bus::MidiBusMsg;
        let now = now_secs();
        match msg {
            // An empty `name` is Plugin-MIDI retracting the port at that index.
            MidiBusMsg::Leaf { key, leaf, value } if leaf == "name" && value.is_empty() => {
                let death = self.midi_ports.retract(&key, now, "left: Plugin-MIDI retracted the port (unplugged)".to_string())?;
                self.bury(vec![death]).pop()
            }
            MidiBusMsg::Leaf { key, leaf, value } => {
                let direction = if key.starts_with("Input/") { "input" } else { "output" };
                let (entry, seen) = self.midi_ports.see_with(key.clone(), || MidiPortEntry {
                    key,
                    direction: direction.to_string(),
                    name: String::new(),
                    presence_topic: String::new(),
                    first_seen: now,
                    last_seen: now,
                });
                entry.last_seen = now;
                let mut announce = None;
                match leaf.as_str() {
                    "name" if entry.name != value => {
                        let was_new = entry.name.is_empty();
                        entry.name = value.clone();
                        if was_new {
                            announce = Some((entry.direction.clone(), value));
                        }
                    }
                    "type" if matches!(value.as_str(), "input" | "output") => entry.direction = value,
                    "presence_topic" => entry.presence_topic = value,
                    _ => {}
                }
                if let Some((dir, value)) = announce {
                    self.add_event("midi", "midi", &format!("MIDI {dir} port: {value}"),
                        serde_json::json!({"action": "midi_port_seen", "port": value, "direction": dir}));
                }
                self.note_seen(&seen, "Plugin-MIDI describes the port again");
                None
            }
            MidiBusMsg::Presence { topic, doc } => {
                self.midi_presence.said(topic, doc);
                None
            }
        }
    }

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
