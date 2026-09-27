// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.

use std::collections::BTreeMap;

use crate::state::{ptp_role, DiscoveryState};

/// The roles, against the four clocks actually on this bench (screenshot
/// 2026-09-24): two Sync-ing clocks on domain 95, a Follow_Up and a
/// Delay_Req on domain 44. The Delay_Req one was being drawn in a list
/// headed "PTP Clocks Detected" beside the others, which reads as four
/// peers when it is two leaders and two other things entirely.
#[test]
fn test_ptp_role_is_read_from_every_message_not_the_last_one() {
    let tally = |pairs: &[(&str, u64)]| -> BTreeMap<String, u64> {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    };

    // Syncing: holding office on this domain.
    assert_eq!(ptp_role(&tally(&[("Sync", 40)])), "leader");
    // Two-step: Sync plus the Follow_Up that carries the timestamp.
    assert_eq!(ptp_role(&tally(&[("Sync", 40), ("Follow_Up", 40)])), "leader");
    // Announcing only: standing for election, not distributing time.
    assert_eq!(ptp_role(&tally(&[("Announce", 8)])), "announcer");
    // ⚠️ THE ONE THAT WAS WRONG. Delay_Req is what a SLAVE sends.
    assert_eq!(ptp_role(&tally(&[("Delay_Req", 12)])), "follower");
    assert_eq!(ptp_role(&tally(&[("Pdelay_Req", 3)])), "follower");
    // Answering delay measurement is master-side, but weaker evidence than
    // a Sync — it must not be promoted to leader.
    assert_eq!(ptp_role(&tally(&[("Delay_Resp", 12)])), "responder");
    // Strongest evidence wins: a clock that does both is the leader.
    assert_eq!(
        ptp_role(&tally(&[("Delay_Resp", 12), ("Announce", 4), ("Sync", 40)])),
        "leader"
    );
    assert_eq!(ptp_role(&tally(&[])), "unknown");
}

/// A follower that later starts syncing is promoted on the packet that
/// proves it — the tally is the record, the role is read back off it.
#[test]
fn test_ptp_clock_is_promoted_when_it_starts_syncing() {
    let mut st = DiscoveryState::new(
        8120,
        "127.0.0.1".to_string(),
        1883,
        30,
        300,
        120,
        String::new(),
    );
    let packet = |kind: &str| crate::ptp::PtpDiscovered {
        clock_identity: "00:07:f5:ff:fe:42:06:a2".to_string(),
        domain: 44,
        message_type: kind.to_string(),
        version: 2,
        source_ip: "44.44.44.168".to_string(),
        port: 319,
        sequence_id: 1,
        raw: Vec::new(),
    };

    st.record_ptp(&packet("Delay_Req"));
    let key = "00:07:f5:ff:fe:42:06:a2:44";
    assert_eq!(st.ptp_clocks[key].role, "follower");
    assert!(!st.ptp_clocks[key].two_step);

    st.record_ptp(&packet("Sync"));
    assert_eq!(st.ptp_clocks[key].role, "leader", "a Sync makes it the leader");

    st.record_ptp(&packet("Follow_Up"));
    assert!(st.ptp_clocks[key].two_step, "Follow_Up means two-step");
    assert_eq!(st.ptp_clocks[key].role, "leader");
    // And the whole history is kept, not just the newest packet.
    assert_eq!(st.ptp_clocks[key].messages["Delay_Req"], 1);
    assert_eq!(st.ptp_clocks[key].messages["Sync"], 1);
}
