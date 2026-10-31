// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Serial / USB VISA instruments heard on the bus, and their deaths.
//!
//! Owns: the live table `serial_instruments` (topic → instrument) and the one
//! rule for when such an instrument leaves it — into the GRAVEYARD, like every
//! other thing this engine has seen die, never just off the table.
//!
//! WHY THIS EXISTS. A LAN instrument is the engine's own: it probes it, and
//! the patrol buries it when it stops answering (killer/patrol/devices.rs). A
//! serial or USB one is the VISA agent's — the engine may not open its port
//! (visa_bus.rs says why) and only reads the agent's retained document. That
//! table had no death at all: a retraction deleted the row without a trace, an
//! `unreachable` document stayed in the table as an offline row for ever, and
//! a document the agent stopped re-verifying (the agent itself dead) was shown
//! as online for as long as the engine ran. An instrument that goes offline
//! now goes to the graveyard, with the reason the agent gave.
//!
//! WHEN IT IS DEAD — the agent's own words, read literally:
//!   · RETRACTED: an empty retained payload at its topic (the agent's sweep
//!     wipes a document it did not republish — unplugged, or now mute).
//!   · NOT CONNECTED: `connected` 0 with any status but `stale` — `unreachable`
//!     is the heartbeat's verdict after its misses, `unidentified` a port that
//!     no longer answers `*IDN?`.
//!   · NOT RE-VERIFIED: `verified_at` older than VERIFIED_TTL_SECS (300 s). The
//!     house rule — nothing unverified for five minutes is trusted — and the
//!     only death a dead agent can still cause, since it publishes nothing.
//! `stale` alone is NOT death: it is the agent's clean slate before a rescan
//! (connected 0, `verified_at` kept) and every healthy meter wears it until it
//! answers again. Burying on it would empty the table on every Rescan. A
//! `stale` row stays, shown offline, and dies by the TTL if it never answers.
//!
//! BACK FROM THE DEAD only as the agent says: a document that is connected and
//! freshly verified puts the instrument back and takes its graveyard rows out.
//! The Resurrect button cannot help — a tty is not a TCP port to probe.

use crate::scanner::{DiscoveredDevice, VERIFIED_TTL_SECS};
use crate::state::{iso_now, now_secs, DeathRecord, DiscoveryState};
use crate::visa_bus::VisaBusMsg;

/// The graveyard `kind` of a serial / USB instrument the VISA agent reported.
pub const SERIAL_KIND: &str = "visa-serial";

/// Is this document one that keeps (or puts) an instrument on the live table?
fn verified(dev: &DiscoveredDevice, now: u64) -> bool {
    dev.is_online && dev.last_seen > 0 && now.saturating_sub(dev.last_seen) <= VERIFIED_TTL_SECS
}

impl DiscoveryState {
    /// Fold one VISA-agent document into the table. Returns the death it
    /// caused, if any — already in the graveyard; the caller reports it.
    pub fn record_visa_bus(&mut self, msg: VisaBusMsg) -> Option<DeathRecord> {
        let now = now_secs();
        match msg {
            VisaBusMsg::Seen(topic, mut dev) => {
                if verified(&dev, now) {
                    if let Some(prev) = self.serial_instruments.get(&topic) {
                        if prev.id == dev.id && prev.first_seen > 0 {
                            dev.first_seen = prev.first_seen.min(dev.first_seen.max(1));
                        }
                    }
                    self.exhume_serial(&dev);
                    self.serial_instruments.insert(topic, dev);
                    return None;
                }
                if dev.status == "stale" {
                    // The clean slate: keep it, offline, until it answers or
                    // its `verified_at` runs out (reap_serial_instruments).
                    if self.serial_instruments.contains_key(&topic) {
                        self.serial_instruments.insert(topic, dev);
                    }
                    return None;
                }
                let why = if dev.is_online {
                    format!("the VISA agent has not re-verified it for {}s (TTL {VERIFIED_TTL_SECS}s)", now.saturating_sub(dev.last_seen))
                } else {
                    let status = if dev.status.is_empty() { "not connected" } else { dev.status.as_str() };
                    format!("the VISA agent reports it {status}")
                };
                self.bury_serial(&topic, now, why)
            }
            VisaBusMsg::Gone(topic) => {
                self.bury_serial(&topic, now, "the VISA agent withdrew its document (unplugged, or no longer answering *IDN?)".to_string())
            }
        }
    }

    /// The reaper's arm: every live row the agent has not re-verified inside
    /// the TTL — the death a dead agent causes by saying nothing at all.
    pub(in crate::state) fn reap_serial_instruments(&mut self, now: u64) -> Vec<DeathRecord> {
        let lapsed: Vec<String> = self
            .serial_instruments
            .iter()
            .filter(|(_, d)| now.saturating_sub(d.last_seen) > VERIFIED_TTL_SECS)
            .map(|(t, _)| t.clone())
            .collect();
        lapsed
            .into_iter()
            .filter_map(|topic| {
                let silent = now.saturating_sub(self.serial_instruments.get(&topic)?.last_seen);
                let d = self.serial_instruments.remove(&topic)?;
                Some(serial_death(&d, now, format!(
                    "the VISA agent has not re-verified it for {silent}s (TTL {VERIFIED_TTL_SECS}s)"
                )))
            })
            .collect()
    }

    /// Take the row at `topic` off the table and into the graveyard. Nothing
    /// when it was not on the table (already buried, or never an instrument).
    fn bury_serial(&mut self, topic: &str, now: u64, reason: String) -> Option<DeathRecord> {
        let dev = self.serial_instruments.remove(topic)?;
        let rec = serial_death(&dev, now, reason);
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
        if self.deaths.len() > 50 {
            self.deaths.truncate(50);
        }
        Some(rec)
    }

    /// The agent verified it again: it is not dead, whatever the graveyard says.
    fn exhume_serial(&mut self, dev: &DiscoveredDevice) {
        let before = self.deaths.len();
        self.deaths.retain(|d| !(d.kind == SERIAL_KIND && d.id == dev.id));
        if self.deaths.len() != before {
            let label = format!("{} {}", dev.make, dev.model).trim().to_string();
            self.add_event(
                "engine",
                "visa",
                &format!("Back from the graveyard: {label} [{}] answered the VISA agent as itself", dev.ip),
                serde_json::json!({ "action": "resurrected", "kind": SERIAL_KIND, "id": dev.id, "ip": dev.ip }),
            );
        }
    }
}

/// The death record of one serial instrument. It erases NO topic: the
/// document is the VISA agent's tree, and this engine does not write there.
fn serial_death(d: &DiscoveredDevice, now: u64, reason: String) -> DeathRecord {
    DeathRecord {
        id: d.id.clone(),
        kind: SERIAL_KIND.to_string(),
        protocol: "visa".to_string(),
        label: format!("{} {}", d.make, d.model).trim().to_string(),
        ip: d.ip.clone(),
        first_seen: d.first_seen,
        last_seen: d.last_seen,
        died_at: now,
        iso_died: iso_now(),
        silent_secs: now.saturating_sub(d.last_seen),
        reason,
        topics: Vec::new(),
        orphaned_service: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: &str = "APK.audio/System/Protocols/visa/Device/DMM/34401A/DevttyUSB0";

    fn doc(connected: u8, status: &str, verified_at: u64) -> Vec<u8> {
        format!(
            r#"{{"resource":"ASRL/dev/ttyUSB0::INSTR","port":"/dev/ttyUSB0","status":"{status}",
            "model":"34401A","manufacturer":"HEWLETT-PACKARD","serial":"0","firmware":"11-5-3",
            "raw_idn":"HEWLETT-PACKARD,34401A,0,11-5-3","connected":{connected},"verified_at":{verified_at},
            "usb_serial":"EGCQb2A8J14"}}"#
        )
        .into_bytes()
    }

    fn feed(st: &mut DiscoveryState, payload: &[u8]) -> Option<DeathRecord> {
        st.record_visa_bus(crate::visa_bus::classify(T, payload).expect("an instrument document"))
    }

    fn graves(st: &DiscoveryState) -> usize {
        st.deaths.iter().filter(|d| d.kind == SERIAL_KIND).count()
    }

    #[test]
    fn an_unreachable_instrument_goes_to_the_graveyard_not_just_off_the_table() {
        let mut st = crate::state::test_support::test_state(120);
        assert!(feed(&mut st, &doc(1, "identified", now_secs())).is_none());
        assert_eq!(st.serial_instruments.len(), 1);
        let rec = feed(&mut st, &doc(0, "unreachable", now_secs())).expect("a death");
        assert!(st.serial_instruments.is_empty());
        assert_eq!((rec.kind.as_str(), rec.protocol.as_str()), (SERIAL_KIND, "visa"));
        assert_eq!(rec.id, "usb:EGCQb2A8J14");
        assert_eq!(rec.ip, "/dev/ttyUSB0");
        assert!(rec.reason.contains("unreachable"), "{}", rec.reason);
        assert!(rec.topics.is_empty(), "the agent's tree is not the engine's to erase");
        assert_eq!(graves(&st), 1);
        assert_eq!(st.deaths_total, 1);
    }

    #[test]
    fn a_retraction_buries_it() {
        let mut st = crate::state::test_support::test_state(120);
        feed(&mut st, &doc(1, "identified", now_secs()));
        let rec = feed(&mut st, b"").expect("a death");
        assert!(rec.reason.contains("withdrew"));
        assert_eq!(graves(&st), 1);
        // A second retraction of the same topic is nothing: it is already buried.
        assert!(feed(&mut st, b"").is_none());
        assert_eq!(graves(&st), 1);
    }

    #[test]
    fn the_clean_slate_before_a_rescan_is_not_a_death() {
        let mut st = crate::state::test_support::test_state(120);
        let at = now_secs();
        feed(&mut st, &doc(1, "identified", at));
        assert!(feed(&mut st, &doc(0, "stale", at)).is_none());
        assert_eq!(graves(&st), 0);
        let row = st.serial_instruments.get(T).expect("kept, pending re-verification");
        assert!(!row.is_online, "shown offline while it is unverified");
        // It answers again: online, and nothing ever went to the graveyard.
        feed(&mut st, &doc(1, "identified", now_secs()));
        assert!(st.serial_instruments[T].is_online);
        assert_eq!(graves(&st), 0);
    }

    #[test]
    fn an_instrument_the_agent_stops_verifying_dies_by_the_ttl() {
        let mut st = crate::state::test_support::test_state(120);
        let now = now_secs();
        feed(&mut st, &doc(1, "identified", now));
        assert!(st.reap_serial_instruments(now + VERIFIED_TTL_SECS).is_empty(), "inside the TTL");
        let dead = st.reap_serial_instruments(now + VERIFIED_TTL_SECS + 1);
        assert_eq!(dead.len(), 1);
        assert!(dead[0].reason.contains("not re-verified"));
        assert!(st.serial_instruments.is_empty());
    }

    #[test]
    fn the_reaper_records_serial_deaths_in_the_graveyard() {
        let mut st = crate::state::test_support::test_state(120);
        // A retained document the agent last verified long ago: the agent is gone.
        st.record_visa_bus(crate::visa_bus::classify(T, &doc(1, "identified", now_secs() - VERIFIED_TTL_SECS - 60)).unwrap());
        assert!(st.serial_instruments.is_empty(), "never shown online: it was already unverified");
        assert_eq!(graves(&st), 0, "and never on the table, so nothing to bury");
        // One verified, then the agent goes silent: the reaper buries it.
        let at = now_secs();
        feed(&mut st, &doc(1, "identified", at));
        st.serial_instruments.get_mut(T).unwrap().last_seen = at - VERIFIED_TTL_SECS - 1;
        let deaths = st.reap_dead();
        assert!(deaths.iter().any(|d| d.kind == SERIAL_KIND));
        assert_eq!(graves(&st), 1);
        assert!(deaths.iter().all(|d| d.orphaned_service.is_none()), "an instrument owns no plugin container");
    }

    #[test]
    fn a_buried_instrument_that_answers_again_leaves_the_graveyard() {
        let mut st = crate::state::test_support::test_state(120);
        feed(&mut st, &doc(1, "identified", now_secs()));
        feed(&mut st, &doc(0, "unreachable", now_secs()));
        assert_eq!(graves(&st), 1);
        assert!(feed(&mut st, &doc(1, "identified", now_secs())).is_none());
        assert_eq!(graves(&st), 0);
        assert!(st.serial_instruments[T].is_online);
    }
}
