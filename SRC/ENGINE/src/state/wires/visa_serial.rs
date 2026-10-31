// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Serial / USB VISA instruments the VISA agent reports, and their deaths.
//!
//! Owns: the graveyard kind of the live table `serial_instruments` (status
//! topic → instrument). The rows are built from the agent's
//! `Discovery/visa/+/record` by `reported.rs` (ROAD-3437 step 3), and leave
//! the table the one way every reported thing does — into the GRAVEYARD, never
//! just off the table.
//!
//! WHY THIS EXISTS. A LAN instrument is the engine's own: it probes it, and
//! the patrol buries it when it stops answering (killer/patrol/devices.rs). A
//! serial or USB one is the VISA agent's — the engine may not open its port
//! (two processes walking one port is two sets of bytes on one instrument's
//! line, and the bench's 34401As beep for every line they cannot parse).
//!
//! WHEN IT IS DEAD — the rule book's stage 4 for a `reported` thing
//! (`reported.rs`): its record withdrawn (the agent cleared it — unplugged,
//! unreachable, no longer answering `*IDN?`), its `…/verified` proof older
//! than the agent's window (≤ 300 s: nothing unverified for five minutes is
//! trusted), its status saying offline, or the agent itself not live.
//!
//! BACK FROM THE DEAD only as the agent says: a record with a fresh proof puts
//! the instrument back and takes its graveyard rows out. The Resurrect button
//! cannot help — a tty is not a TCP port to probe.

/// The graveyard `kind` of a serial / USB instrument the VISA agent reported.
pub const SERIAL_KIND: &str = "visa-serial";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::now_secs;
    use crate::state::wires::reported::test_feed::{record, say, say_now, withdraw};
    use crate::state::DiscoveryState;

    const ID: &str = "visa:ASRL-dev-ttyUSB0::INSTR";

    fn dmm() -> serde_json::Value {
        let mut rec = record("visa", ID, "ASRL/dev/ttyUSB0::INSTR", "34401A", serde_json::json!({
            "visa": {"resource": "ASRL/dev/ttyUSB0::INSTR", "port": "/dev/ttyUSB0", "usbSerial": "EGCQb2A8J14"}}));
        rec["make"] = "HEWLETT-PACKARD".into();
        rec["firmware"] = "11-5-3".into();
        rec["rawIdn"] = "HEWLETT-PACKARD,34401A,0,11-5-3".into();
        rec
    }

    fn live(st: &mut DiscoveryState) {
        st.agents.pulse("visa", now_secs());
        st.agents.declare_verify_period("visa", Some(300));
    }

    fn graves(st: &DiscoveryState) -> usize {
        st.deaths.iter().filter(|d| d.kind == SERIAL_KIND).count()
    }

    #[test]
    fn a_withdrawn_instrument_goes_to_the_graveyard_not_just_off_the_table() {
        let mut st = crate::state::test_support::test_state(120);
        live(&mut st);
        assert!(say_now(&mut st, "visa", &dmm()).is_empty());
        assert_eq!(st.serial_instruments.len(), 1);
        let rec = withdraw(&mut st, "visa", ID).pop().expect("a death");
        assert!(st.serial_instruments.is_empty());
        assert_eq!((rec.kind.as_str(), rec.protocol.as_str()), (SERIAL_KIND, "visa"));
        assert_eq!(rec.id, "usb:EGCQb2A8J14");
        assert_eq!(rec.ip, "/dev/ttyUSB0");
        assert!(rec.reason.contains("withdrew"), "{}", rec.reason);
        assert!(rec.topics.is_empty(), "the agent's documents are not the engine's to erase");
        assert_eq!(graves(&st), 1);
        assert_eq!(st.deaths_total, 1);
        assert!(withdraw(&mut st, "visa", ID).is_empty(), "already buried");
    }

    #[test]
    fn an_instrument_the_agent_stops_verifying_dies_by_its_window() {
        let mut st = crate::state::test_support::test_state(120);
        live(&mut st);
        let now = now_secs();
        say(&mut st, "visa", &dmm(), now);
        // VISA declares 300 s: a 100 s period, a 300 s window.
        assert!(st.reap_dead().is_empty(), "inside the window");
        let dead = st.reap_reported_things(now + 301);
        assert_eq!(dead.len(), 1);
        assert!(dead[0].record.reason.contains("has not re-verified it for 301s (TTL 300s)"), "{}", dead[0].record.reason);
        assert!(st.serial_instruments.is_empty());
    }

    #[test]
    fn a_record_whose_proof_is_already_stale_is_never_shown() {
        let mut st = crate::state::test_support::test_state(120);
        live(&mut st);
        say(&mut st, "visa", &dmm(), now_secs() - 400);
        assert!(st.serial_instruments.is_empty(), "never shown online: it was already unverified");
        assert_eq!(graves(&st), 0, "and never on the table, so nothing to bury");
    }

    #[test]
    fn a_buried_instrument_proven_again_leaves_the_graveyard() {
        let mut st = crate::state::test_support::test_state(120);
        live(&mut st);
        say_now(&mut st, "visa", &dmm());
        withdraw(&mut st, "visa", ID);
        assert_eq!(graves(&st), 1);
        assert!(say_now(&mut st, "visa", &dmm()).is_empty());
        assert_eq!(graves(&st), 0);
        assert!(st.serial_instruments.values().all(|d| d.is_online));
        let deaths = st.reap_dead();
        assert!(deaths.iter().all(|d| d.orphaned_service.is_none()), "an instrument owns no plugin container");
    }
}
