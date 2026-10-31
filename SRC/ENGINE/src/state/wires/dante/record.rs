// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Folding one Dante controller message into the state.

use crate::dante::{self, DanteDeviceEntry, DanteMsg};
use crate::state::{now_secs, DiscoveryState};

/// What one Dante message changed, for the caller to act on.
#[derive(Debug, Clone, Default)]
pub struct DanteOutcome {
    /// A LIVE FORWARD from a running controller about a device that is here.
    /// The caller refreshes `Plugin-DANTE`'s idle timer on it (never launches
    /// it — see `record_dante`). A broker replay is never evidence.
    pub evidence: bool,
    /// Something worth putting on the engine's own `_event` stream.
    pub announce: Option<serde_json::Value>,
    /// The retirement a cleared snapshot caused, already in the graveyard;
    /// the caller reports it.
    pub death: Option<crate::state::DeathRecord>,
}

impl DiscoveryState {
    /// ── ONE MESSAGE FROM THE DANTE CONTROLLER.
    ///
    /// EVIDENCE IS A LIVE FORWARD, NEVER A REPLAY. On subscribe the broker
    /// replays every retained snapshot with the RETAIN flag set, including
    /// those of devices — and of a controller — that died while the engine was
    /// down. A replay may CREATE an entry (so the page is not empty for the
    /// minutes before the controller next speaks), stamped with the engine's
    /// clock so it gets one full `dante_ttl` to be confirmed; it never
    /// REFRESHES one. Anything no wire confirms in that window dies and is
    /// erased, which is how the ghosts of a dead controller leave the tree.
    ///
    /// A ZERO-LENGTH SNAPSHOT IS A RETIREMENT: the controller clears the old
    /// name on a rename, and the engine's own erasure after a death echoes
    /// back the same way (then the table no longer holds it, and nothing
    /// happens). A retirement still goes to the graveyard — no thing leaves a
    /// table any other way — worded as what it is, and it never orphans
    /// Plugin-DANTE: the controller that said it is plainly running.
    ///
    /// `online:false` IS A DEPARTURE. It is kept on the map until the next
    /// reap, which turns it into a death record — one path for every death.
    pub fn record_dante(&mut self, msg: DanteMsg) -> DanteOutcome {
        let now = now_secs();
        match msg {
            DanteMsg::Snapshot { segment, payload: None, .. } => {
                let reason = "retired from the bus by the Dante controller (snapshot cleared: a rename, or the device was removed)".to_string();
                match self.dante_devices.retract(&segment, now, reason) {
                    Some(mut gone) => {
                        gone.may_orphan = false;
                        let name = gone.record.label.clone();
                        self.forget_dante_flows(&gone.record.topics);
                        let death = self.bury(vec![gone]).pop();
                        DanteOutcome {
                            evidence: false,
                            announce: Some(serde_json::json!({
                                "protocol": "dante", "action": "dante_device_cleared", "device": name,
                            })),
                            death,
                        }
                    }
                    None => DanteOutcome::default(),
                }
            }

            DanteMsg::Snapshot { segment, payload: Some(v), retained } => {
                let mut entry = DanteDeviceEntry::from_snapshot(&segment, &v, now);
                let prev = self.dante_devices.get(&segment);
                let was_online = prev.map(|p| p.online);
                if let Some(p) = prev {
                    entry.first_seen = p.first_seen;
                    entry.last_seen = if retained { p.last_seen } else { now };
                    entry.left_reported_live = p.left_reported_live;
                }
                if entry.online {
                    entry.left_reported_live = false;
                } else if !retained {
                    entry.left_reported_live = true;
                }

                let addr = entry.primary_address().unwrap_or("-").to_string();
                let details = serde_json::json!({
                    "protocol": "dante",
                    "device": entry.name,
                    "manufacturer": entry.manufacturer,
                    "model": entry.model,
                    "address": addr,
                    "tx": entry.tx_count,
                    "rx": entry.rx_count,
                    "clock_role": entry.clock_role,
                    "online": entry.online,
                    "replayed": retained,
                });
                let (summary, action) = match (was_online, entry.online) {
                    (None, true) => (
                        format!(
                            "Dante device found: '{}' ({} {}) at {} — {} tx / {} rx, clock {}",
                            entry.name, entry.manufacturer, entry.model, addr,
                            entry.tx_count, entry.rx_count, entry.clock_role
                        ),
                        Some("dante_device_found"),
                    ),
                    (Some(true), false) | (None, false) => (
                        format!("Dante controller reports '{}' left ({})", entry.name, addr),
                        Some("dante_device_left"),
                    ),
                    (Some(false), true) => (
                        format!("Dante device '{}' is back ({})", entry.name, addr),
                        Some("dante_device_back"),
                    ),
                    _ => (String::new(), None),
                };
                let evidence = !retained && entry.online;
                let seen = self.dante_devices.see(segment, entry);
                if entry_online_now(&seen, evidence) {
                    self.note_seen(&seen, "the Dante controller describes it live again");
                }
                let announce = action.map(|a| {
                    self.add_event("dante", "dante", &summary, details.clone());
                    let mut d = details;
                    d["action"] = serde_json::json!(a);
                    d
                });
                DanteOutcome { evidence, announce, death: None }
            }

            DanteMsg::Routing { routes, retained } => {
                let before = dante::summarise(&self.dante_routing_view());
                match routes {
                    Some(r) => {
                        self.dante_routing = r;
                        self.dante_routing_at = Some(now);
                    }
                    None => {
                        self.dante_routing = Vec::new();
                        self.dante_routing_at = None;
                    }
                }
                // Every receiver the matrix names is a device the controller
                // is talking to right now.
                if !retained {
                    let rx: Vec<String> = self.dante_routing.iter().map(|r| r.rx_device.clone()).collect();
                    for name in rx {
                        self.touch_dante(&name, now);
                    }
                }
                let after = dante::summarise(&self.dante_routing_view());
                if after != before {
                    self.add_event(
                        "dante",
                        "dante",
                        &format!(
                            "Dante routing: {} subscription(s) — {} connected, {} unresolved, {} failed",
                            after.total, after.connected, after.unresolved, after.failed
                        ),
                        serde_json::json!({"subscriptions": after, "replayed": retained}),
                    );
                }
                DanteOutcome { evidence: !retained && !self.dante_routing.is_empty(), announce: None, death: None }
            }

            DanteMsg::Event { event, retained } => {
                // The event stream is ephemeral by contract; a retained one is
                // a stale leftover and says nothing about now.
                if retained {
                    return DanteOutcome::default();
                }
                let kind = event.get("kind").and_then(|k| k.as_str()).unwrap_or("event").to_string();
                let device = event.get("device").and_then(|d| d.as_str()).unwrap_or("").to_string();
                let evidence = !device.is_empty() && self.touch_dante(&device, now);

                let mut stamped = event.clone();
                if let Some(obj) = stamped.as_object_mut() {
                    obj.insert("received_at".to_string(), serde_json::json!(now));
                }
                self.dante_events.insert(0, stamped);
                self.dante_events.truncate(50);

                if dante::event_is_news(&kind) {
                    let detail = event
                        .get("detail")
                        .and_then(|d| d.as_str())
                        .map(|d| format!(" — {d}"))
                        .unwrap_or_default();
                    let on = if device.is_empty() { String::new() } else { format!(" on '{device}'") };
                    self.add_event("dante", "dante", &format!("Dante {kind}{on}{detail}"), event);
                }
                DanteOutcome { evidence, announce: None, death: None }
            }
        }
    }

    /// Fresh bus evidence for one device, by name or topic segment. True when
    /// the device is known and online (the evidence counted).
    fn touch_dante(&mut self, name: &str, now: u64) -> bool {
        let key = self.dante_key_for(name);
        match key.and_then(|k| self.dante_devices.get_mut(&k)) {
            Some(e) if e.online => {
                e.last_seen = e.last_seen.max(now);
                true
            }
            _ => false,
        }
    }

    fn dante_key_for(&self, name: &str) -> Option<String> {
        let seg = apkaudio_contracts::topics::sanitize_segment(name);
        if self.dante_devices.contains_key(&seg) {
            return Some(seg);
        }
        self.dante_devices.iter().find(|(_, e)| e.name == name).map(|(k, _)| k.clone())
    }
}

/// A Dante box leaves the graveyard only on a LIVE word that it is online —
/// never on a broker replay of a dead controller's retained snapshot.
fn entry_online_now(seen: &crate::state::Seen, evidence: bool) -> bool {
    seen.news && evidence
}
