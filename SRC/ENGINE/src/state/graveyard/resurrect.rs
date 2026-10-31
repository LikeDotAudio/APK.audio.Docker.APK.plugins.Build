// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Graveyard probe targets, and applying a probe's verdict.

use crate::state::{DiscoveryState, ResurrectOutcome};

impl DiscoveryState {
    /// Every graveyard row that can be probed, as (id, address, protocol).
    ///
    /// ⚠️ THE POINT OF THIS IS THAT PROBING MUST NOT HAPPEN UNDER THE LOCK.
    /// A liveness probe takes seconds — that is its whole nature — and the
    /// state mutex is held by the sweep, the patrol, the reaper and every HTTP
    /// read. Resurrecting ONE row under the lock was already a second of
    /// stalled engine; "resurrect all" would have multiplied that by the size
    /// of the graveyard and frozen everything while it ran.
    /// So the caller takes the targets (instant), probes them outside the lock
    /// and in parallel, and comes back with the answers.
    pub fn graveyard_probe_targets(&self) -> Vec<(String, String, String)> {
        self.deaths
            .iter()
            .filter(|d| !d.ip.trim().is_empty() && d.ip != "—")
            // A serial / USB instrument's address is a tty or a USB key, not a
            // host: there is nothing to probe. The VISA agent brings it back —
            // and so for every thing only its agent can reach (`can_probe`).
            .filter(|d| d.can_probe && d.kind != crate::state::wires::visa_serial::SERIAL_KIND)
            .map(|d| (d.id.clone(), d.ip.clone(), d.protocol.clone()))
            .collect()
    }

    /// Apply a probe's verdict to one graveyard row. Instant: no I/O.
    ///
    /// Ask one graveyard entry, right now, whether it is actually gone.
    ///
    /// THE PROBE IS THE ANSWER, NOT THE BUTTON. Resurrect does not put a row
    /// back because somebody wanted it back — it re-runs the same liveness
    /// probe that condemned it, and the row returns only if the host answers.
    /// A button that restored an entry on a click would be a button that
    /// writes fiction into the live maps, and everything downstream of those
    /// maps (the retained MQTT tree, the plugin supervisor) believes them.
    ///
    /// WHAT "BACK" MEANS DEPENDS ON THE KIND, and the two are not the same act:
    ///   · `device` was found by ACTIVE probing, so a probe that answers is the
    ///     whole of its evidence. It leaves the graveyard and the caller
    ///     triggers a sweep, which repopulates it and republishes its topics
    ///     through the ordinary path rather than a second one written here.
    ///   · `mdns` / `ptp` / `sap` were found by LISTENING. They died of silence
    ///     on the wire, and a TCP port answering is not the announcement coming
    ///     back — so the entry leaves the graveyard and its listener re-adds it
    ///     the moment the device next announces. Saying anything stronger would
    ///     be this engine asserting something the wire did not say.
    /// A row whose probe fails STAYS DEAD and the reason comes back with it.
    pub fn resurrect_with(&mut self, id: &str, alive: bool) -> ResurrectOutcome {
        let index = match self.deaths.iter().position(|d| d.id == id) {
            Some(i) => i,
            None => {
                return ResurrectOutcome {
                    resurrected: false,
                    known: false,
                    kind: String::new(),
                    label: String::new(),
                    sweep: false,
                    note: format!("Nothing in the graveyard is called {id}."),
                }
            }
        };

        let (ip, kind, label, protocol, can_probe) = {
            let d = &self.deaths[index];
            (d.ip.clone(), d.kind.clone(), d.label.clone(), d.protocol.clone(), d.can_probe)
        };

        if kind == crate::state::wires::visa_serial::SERIAL_KIND {
            return ResurrectOutcome {
                resurrected: false,
                known: true,
                kind,
                label,
                sweep: false,
                note: format!(
                    "{ip} is a serial/USB instrument: only the VISA agent can reach it. It leaves the graveyard by itself when it answers *IDN? again."
                ),
            };
        }

        if !can_probe {
            return ResurrectOutcome {
                resurrected: false,
                known: true,
                kind,
                label: label.clone(),
                sweep: false,
                note: format!(
                    "{label} is reported by its agent (Plugin-{}), and only that agent can vouch for it. It leaves the graveyard by itself when the agent sees it again.",
                    protocol.to_ascii_uppercase()
                ),
            };
        }

        if ip.trim().is_empty() || ip == "—" {
            return ResurrectOutcome {
                resurrected: false,
                known: true,
                kind,
                label,
                sweep: false,
                note: "This entry carries no address, so there is nothing to probe."
                    .to_string(),
            };
        }

        let _ = &protocol; // the probe that used `protocol` now happens above us
        if !alive {
            self.add_event(
                "engine",
                &protocol,
                &format!("Resurrect refused: {label} at {ip} still does not answer"),
                serde_json::json!({ "id": id, "ip": ip, "kind": kind }),
            );
            return ResurrectOutcome {
                resurrected: false,
                known: true,
                kind,
                label,
                sweep: false,
                note: format!("{ip} still does not answer. The row stays dead."),
            };
        }

        self.deaths.remove(index);
        let sweep = kind == "device";
        let note = if sweep {
            format!("{ip} answered. Cleared from the graveyard; a sweep is running to put it back on the maps.")
        } else {
            format!(
                "{ip} answered. Cleared from the graveyard — the {kind} listener re-adds it when the device next announces."
            )
        };
        self.add_event(
            "engine",
            &protocol,
            &format!("Resurrected: {label} at {ip} answered a probe"),
            serde_json::json!({ "id": id, "ip": ip, "kind": kind, "sweep": sweep }),
        );
        ResurrectOutcome { resurrected: true, known: true, kind, label, sweep, note }
    }

    /// One row, probed and applied. Kept for callers that have a single id and
    /// no lock to worry about — the HTTP routes use the split form above so the
    /// probe happens with the mutex released.
    pub fn resurrect(&mut self, id: &str) -> ResurrectOutcome {
        let target = self
            .deaths
            .iter()
            .find(|d| d.id == id)
            .map(|d| (d.ip.clone(), d.protocol.clone()));
        let alive = match target {
            Some((ip, protocol)) if !ip.trim().is_empty() && ip != "—" => {
                crate::killer::probe_host_liveness(&ip, None, &protocol)
            }
            _ => false,
        };
        self.resurrect_with(id, alive)
    }
}
