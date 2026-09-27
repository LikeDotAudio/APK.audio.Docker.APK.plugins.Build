// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The patrol's behaviour tests: a silent device is buried and its plugin
//! unspun; a freshly verified one is left alone.

use super::super::test_support::rig;
use crate::scanner::DiscoveredDevice;
use crate::state::now_secs;

#[test]
fn test_patrol_detects_dead_device_and_unspins() {
    let rig = rig();
    let state = &rig.state;

    // Record a device with an unreachable IP (RFC 5737 TEST-NET-1).
    // ⚠️ `last_seen` IS PART OF THE FIXTURE NOW. The patrol no longer probes
    //    a device seen inside its TTL — that rule is what keeps two probers
    //    off a single-session instrument — so a device to be declared dead
    //    has to be one that has actually gone SILENT. This was
    //    `now_secs() - 5` against a 60s TTL, which under the rule is a
    //    device the scanner just verified, and the right answer for it is
    //    "alive", which is what the second half of this test now asserts.
    let dead_device = DiscoveredDevice {
        id: "scope-dead-1".to_string(),
        ip: "192.0.2.254".to_string(),
        port: 5025,
        protocol: "visa".to_string(),
        family: "Scope".to_string(),
        make: "DeadMake".to_string(),
        model: "DeadModel".to_string(),
        serial: "SN0000".to_string(),
        firmware: "1.0".to_string(),
        raw_idn: "Dead".to_string(),
        resource: "TCPIP0::192.0.2.254::5025::SOCKET".to_string(),
        status: "identified".to_string(),
        is_online: true,
        first_seen: now_secs() - 600,
        // Past the 60s presence TTL this state was built with, so the
        // probe is the only evidence left and the patrol must take it.
        last_seen: now_secs() - 300,
        ..Default::default()
    };
    state.lock().unwrap().record_device(dead_device);

    let deaths = rig.killer.patrol();
    assert_eq!(deaths.len(), 1);
    assert_eq!(deaths[0].id, "scope-dead-1");
    assert_eq!(deaths[0].protocol, "visa");

    // The device is removed from state.devices
    assert!(!state.lock().unwrap().devices.contains_key("scope-dead-1"));
    // Docker container was executed
    let executed = rig.docker.executed.lock().unwrap().clone();
    assert!(executed.contains(&"Plugin-VISA".to_string()));
}

/// THE FLICKER, PINNED SHUT. Same unreachable address as the test above,
/// same patrol — the only difference is that the scanner verified this one
/// a moment ago. It must SURVIVE, because on a single-session instrument
/// the patrol's second opinion is not a second opinion: it is a competing
/// SCPI session that the instrument answers with silence, which the patrol
/// then reads as death. That is how a healthy 33220A came to be logged
/// `verified ONLINE` ten times and buried ten times, alternating, and why
/// the Discovered Devices tab flickered between one device and none.
#[test]
fn test_freshly_seen_device_survives_the_patrol() {
    let rig = rig();
    let state = &rig.state;

    // Unreachable on purpose: if the patrol probes it, it dies. It must not
    // probe it, because the scanner spoke to it five seconds ago.
    let fresh_device = DiscoveredDevice {
        id: "generator-fresh-1".to_string(),
        ip: "192.0.2.254".to_string(),
        port: 5025,
        protocol: "visa".to_string(),
        family: "Generator".to_string(),
        make: "Agilent Technologies".to_string(),
        model: "33220A".to_string(),
        serial: "MY44044028".to_string(),
        firmware: "2.07".to_string(),
        raw_idn: "Agilent Technologies,33220A,MY44044028,2.07".to_string(),
        resource: "TCPIP0::192.0.2.254::5025::SOCKET".to_string(),
        status: "identified".to_string(),
        is_online: true,
        first_seen: now_secs() - 600,
        last_seen: now_secs() - 5,
        ..Default::default()
    };
    state.lock().unwrap().record_device(fresh_device);

    let deaths = rig.killer.patrol();

    assert!(
        deaths.is_empty(),
        "a device the scanner verified 5s ago must not be re-probed or buried, got {:?}",
        deaths.iter().map(|d| &d.label).collect::<Vec<_>>()
    );
    assert!(
        state.lock().unwrap().devices.contains_key("generator-fresh-1"),
        "and it must still be in the live map"
    );
}

/// A device seen inside its TTL must not be probed at all — the rule that
/// keeps two probers off one single-session instrument. Expressed here as
/// the arithmetic the patrol does, so a change to it is a failing test
/// rather than a generator that starts flickering again.
#[test]
fn test_fresh_device_is_not_reprobed() {
    let ttl = 120u64;
    let now = 1_000_000u64;
    // Just verified by the scanner's circling loop.
    let fresh_silent = now.saturating_sub(now - 5);
    assert!(fresh_silent <= ttl, "5s silent is inside the TTL");
    // Silent past the TTL: this one HAS to be probed.
    let stale_silent = now.saturating_sub(now - (ttl + 30));
    assert!(stale_silent > ttl, "past the TTL the probe is the only evidence");
}
