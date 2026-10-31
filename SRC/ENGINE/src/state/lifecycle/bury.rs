// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The one way into the graveyard (`bury`), the one way out (`exhume`), and
//! the one question the launcher asks of the tables (`serving`).

use std::collections::BTreeSet;

use super::model::{Death, Seen, DEATHS_KEPT};
use crate::state::{now_secs, DeathRecord, DiscoveryState};

impl DiscoveryState {
    /// ── EVERY DEATH, ONE PATH. The things are already off their tables
    /// (`LiveTable::reap`, `reap_agents`, `retract`). Here: who is orphaned,
    /// the counter, the event, the graveyard row (newest first, `DEATHS_KEPT`).
    /// The caller erases `topics` from the broker (`Reporter::report_death`)
    /// and executes the orphaned plugins.
    ///
    /// ORPHANING. A plugin is orphaned when a death that MAY orphan it
    /// (`Death::may_orphan`) leaves no live thing it serves, and it is raised
    /// on sighting — an always-on listener is never orphaned, the tick raises
    /// it again (rule book, Death step 5).
    pub fn bury(&mut self, deaths: Vec<Death>) -> Vec<DeathRecord> {
        let now = now_secs();
        let always_on = crate::launcher::always_on_services();
        let mut records = Vec::with_capacity(deaths.len());
        for d in deaths {
            let mut rec = d.record;
            if d.may_orphan {
                if let Some(p) = d.plugin {
                    if !always_on.contains(&p) && !self.serving(&p, now) {
                        rec.orphaned_service = Some(p);
                    }
                }
            }
            records.push(rec);
        }
        for rec in &records {
            self.deaths_total += 1;
            self.add_event(
                "death",
                &rec.protocol,
                &format!("DIED: {} [{}] — {}", rec.label, rec.ip, rec.reason),
                serde_json::json!({
                    "action": "death",
                    "kind": rec.kind,
                    "id": rec.id,
                    "ip": rec.ip,
                    "silent_secs": rec.silent_secs,
                    "topics_erased": rec.topics,
                    "orphaned_service": rec.orphaned_service,
                }),
            );
            self.deaths.insert(0, rec.clone());
        }
        self.deaths.truncate(DEATHS_KEPT);
        records
    }

    /// ── BACK ON PROOF. A fresh sighting that verifies a thing as itself
    /// takes its rows out of the graveyard. Nothing else does, but the
    /// Resurrect button's liveness probe for a probed thing (resurrect.rs).
    pub fn exhume(&mut self, kind: &str, id: &str, why: &str) -> bool {
        let (back, kept): (Vec<DeathRecord>, Vec<DeathRecord>) =
            std::mem::take(&mut self.deaths).into_iter().partition(|d| d.kind == kind && d.id == id);
        self.deaths = kept;
        let Some(first) = back.first() else { return false };
        self.add_event(
            "engine",
            &first.protocol,
            &format!("Back from the graveyard: {} [{}] — {why}", first.label, first.ip),
            serde_json::json!({ "action": "resurrected", "kind": kind, "id": id, "ip": first.ip }),
        );
        true
    }

    /// What a sighting asks of the graveyard: news exhumes its row.
    pub fn note_seen(&mut self, seen: &Seen, why: &str) {
        if let Some((kind, id)) = &seen.exhume {
            self.exhume(kind, id, why);
        }
    }

    /// ── USAGE. Is any live thing served by `plugin` on any table? One
    /// question, not a case per protocol: each kind says which plugin serves
    /// it and when a row is evidence (`Discovered::plugin`, `serves`).
    pub fn serving(&self, plugin: &str, now: u64) -> bool {
        self.mdns_services.serving(plugin, now)
            || self.ptp_clocks.serving(plugin, now)
            || self.sap_sessions.serving(plugin, now)
            || self.devices.serving(plugin, now)
            || self.serial_instruments.serving(plugin, now)
            || self.dante_devices.serving(plugin, now)
            || self.serial_ports.serving(plugin, now)
            || self.usb_devices.serving(plugin, now)
            || self.midi_ports.serving(plugin, now)
            || self.ravenna_streams.serving(plugin, now)
            || self.ptp_plugin_clocks.serving(plugin, now)
            || self.hardware.serving(plugin, now)
            || self.ping_hosts.serving(plugin, now)
    }

    /// Every plugin some live thing is served by — what the tick touches.
    pub fn serving_plugins(&self, now: u64) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        out.extend(self.mdns_services.serving_plugins(now));
        out.extend(self.ptp_clocks.serving_plugins(now));
        out.extend(self.sap_sessions.serving_plugins(now));
        out.extend(self.devices.serving_plugins(now));
        out.extend(self.serial_instruments.serving_plugins(now));
        out.extend(self.dante_devices.serving_plugins(now));
        out.extend(self.serial_ports.serving_plugins(now));
        out.extend(self.usb_devices.serving_plugins(now));
        out.extend(self.midi_ports.serving_plugins(now));
        out.extend(self.ravenna_streams.serving_plugins(now));
        out.extend(self.ptp_plugin_clocks.serving_plugins(now));
        out.extend(self.hardware.serving_plugins(now));
        out.extend(self.ping_hosts.serving_plugins(now));
        out
    }

    /// ── CHECK, FOR THE REPORTED KINDS. Agents first (a dead agent's word is
    /// worth nothing, and its reason names it), then each kind's TTL: the
    /// agent's restatement ×3, never above five minutes. MIDI ports are
    /// retained and never restated, so the live agent's pulse is their
    /// re-verification and they have no TTL of their own.
    pub(in crate::state) fn reap_reported(&mut self, now: u64) -> Vec<Death> {
        let agents = &self.agents;
        let mut out = Vec::new();
        out.extend(self.serial_instruments.reap_agents(now, agents));
        out.extend(self.ping_hosts.reap_agents(now, agents));
        out.extend(self.ravenna_streams.reap_agents(now, agents));
        out.extend(self.ptp_plugin_clocks.reap_agents(now, agents));
        out.extend(self.midi_ports.reap_agents(now, agents));
        out.extend(self.hardware.reap_agents(now, agents));
        out.extend(self.ping_hosts.reap(now, crate::ping::PING_TTL_SECS));
        out.extend(self.ravenna_streams.reap(now, crate::ravenna_bus::STREAM_TTL_SECS));
        out.extend(self.ptp_plugin_clocks.reap(now, super::PTP_PLUGIN_TTL_SECS));
        out.extend(self.hardware.reap(now, super::HARDWARE_TTL_SECS));
        out
    }
}
