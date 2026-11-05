// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Phase 1's rules: nothing is believed until it answers as itself.

use std::collections::HashMap;

use super::*;
use crate::scanner::device::VERIFIED_TTL_SECS;
use crate::scanner::gpib::walk::GPIB_BUS_RESCAN_SECS;
use crate::scanner::test_support::{agilent_33210a, idn_of, no_listers, scanner_at};

// ── IT SHOULD NOT TRUST ANYTHING ─────────────────────────────────────────

/// Listed on the bus, silent to `*IDN?`: a device named Unknown, LISTED
/// (kinda — never online) while the gateway lists it, replaced by what it
/// says when it answers, gone when the listing goes. Owner, 2026-11-05: a
/// pulled 66000A module read Online on the gateway's word alone.
#[test]
fn test_a_listed_address_that_will_not_identify_is_an_unknown_device() {
    let mut sc = scanner_at("/tmp/apk-test-unidentified.json");
    let gw = "44.44.44.222";
    let r = "TCPIP0::44.44.44.222::gpib7,30,1::INSTR";
    let t0 = 1_000_000;
    let listed = |_: &str| Some(vec!["gpib7,30,1".to_string()]);
    let silent = |_: &str, _: u16, _: &str| None;

    // Found through the gateway's Find with a known gateway on the list.
    sc.reconcile_or_insert_device(idn_of("HEWLETT-PACKARD", "34401A", "0"), gw, 1024, "TCPIP0::44.44.44.222::gpib7,4::INSTR", "", t0);
    sc.check_known_devices_with(t0, &HashMap::new(), &listed, &silent);
    let unknown: Vec<_> = sc.known_devices.values().filter(|d| d.resource == r).cloned().collect();
    assert_eq!(unknown.len(), 1, "the silent listener is on the list");
    assert!(unknown[0].is_unidentified() && !unknown[0].is_online, "listed is not online");
    assert_eq!(unknown[0].status, "listed");
    assert!(unknown[0].listed_now(t0));
    assert!(sc.live_devices_at(t0).values().any(|d| d.resource == r),
            "carried to the page while listed, so it can say so");

    // Still listed, still silent, well past the TTL: still listed, never online.
    let later = t0 + VERIFIED_TTL_SECS * 3;
    sc.check_known_devices_with(later, &HashMap::new(), &listed, &silent);
    assert!(sc.known_devices.values().any(|d| d.resource == r && !d.is_online && d.listed_now(later)));

    // A busy known instrument does not grow an Unknown twin.
    let twin = sc.reconcile_or_insert_device(ScpiInfo::unidentified(), gw, 1024, "TCPIP0::44.44.44.222::gpib7,4::INSTR", "", later);
    assert_eq!(twin.model, "34401A");

    // It answers: the Unknown is gone and the power supply is there.
    let answers = |_: &str, _: u16, _: &str| Some(idn_of("HEWLETT-PACKARD", "66312A", "US12345678"));
    sc.check_known_devices_with(later + GPIB_BUS_RESCAN_SECS, &HashMap::new(), &listed, &answers);
    let at: Vec<_> = sc.known_devices.values().filter(|d| d.resource == r).collect();
    assert_eq!(at.len(), 1);
    assert_eq!(at[0].model, "66312A");
    assert!(!at[0].is_unidentified());

    // Unplugged from the bus: absent, like any instrument.
    let empty = |_: &str| Some(Vec::new());
    sc.check_known_devices_with(later + GPIB_BUS_RESCAN_SECS + 1, &HashMap::new(), &empty, &silent);
    assert!(!sc.known_devices.values().any(|d| d.resource == r && d.is_online));
}

/// The pulled module: listed and silent, then the listing goes — it is
/// offline at once, not on the gateway's old word.
#[test]
fn test_a_listed_unknown_goes_when_its_listing_goes() {
    let mut sc = scanner_at("/tmp/apk-test-listed-goes.json");
    let r = "TCPIP0::44.44.44.222::gpib7,30,3::INSTR";
    let t0 = 2_000_000;
    let listed = |_: &str| Some(vec!["gpib7,30,3".to_string()]);
    let silent = |_: &str, _: u16, _: &str| None;
    sc.reconcile_or_insert_device(ScpiInfo::unidentified(), "44.44.44.222", 1024, r, "", t0);
    sc.check_known_devices_with(t0 + 1, &HashMap::new(), &listed, &silent);
    let dev = sc.known_devices.values().find(|d| d.resource == r).unwrap().clone();
    assert!(!dev.is_online && dev.listed_now(t0 + 1));
    let pulled = |_: &str| Some(vec!["gpib7,30,0".to_string()]);
    let events = sc.check_known_devices_with(t0 + 2, &HashMap::new(), &pulled, &silent);
    let dev = sc.known_devices.values().find(|d| d.resource == r).unwrap();
    assert_eq!(dev.status, "offline");
    assert!(!dev.listed_now(t0 + 2) && !sc.live_devices_at(t0 + 2).values().any(|d| d.resource == r));
    assert!(events.iter().any(|e| matches!(e, ScannerEvent::DeviceOffline(d) if d.resource == r)),
            "its leaving is told, so the page stops showing it listed");
}

/// DHCP moved the 33210A .155 → .152 and a Google Cast group took .155.
/// At .155 nothing answers `*IDN?`, so it is NOT there — and the sweep's
/// reconcile-by-serial files it at .152 with the new resource.
#[test]
fn test_moved_instrument_goes_offline_at_the_old_ip_and_relocates() {
    let mut sc = scanner_at("/tmp/test_moved_instrument.json");
    let t0 = 10_000;
    sc.reconcile_or_insert_device(agilent_33210a(), "44.44.44.155", 5025, "TCPIP0::44.44.44.155::5025::SOCKET", "00:30:d3:0a:be:d9", t0);

    let arp: HashMap<String, String> =
        [("44.44.44.155".to_string(), "f4:f5:d8:00:00:01".to_string())].into();
    let nothing = |_: &str, _: u16, _: &str| None;
    let events = sc.check_known_devices_with(t0 + 30, &arp, &no_listers, &nothing);
    assert!(events.iter().any(|e| matches!(e, ScannerEvent::DeviceOffline(d) if d.serial == "MY48000299")));
    assert!(sc.live_devices_at(t0 + 30).is_empty(), "not online at .155 any more");

    // The sweep finds it at .152.
    let moved = sc.reconcile_or_insert_device(agilent_33210a(), "44.44.44.152", 5025, "TCPIP0::44.44.44.152::5025::SOCKET", "00:30:d3:0a:be:d9", t0 + 40);
    assert_eq!(sc.known_devices.len(), 1, "one instrument, one record");
    assert_eq!(moved.ip, "44.44.44.152");
    assert_eq!(moved.resource, "TCPIP0::44.44.44.152::5025::SOCKET");
    let live = sc.live_devices_at(t0 + 40);
    assert_eq!(live.len(), 1);
    assert!(live.values().all(|d| d.ip == "44.44.44.152"));
}

/// A DIFFERENT INSTRUMENT ANSWERING IS NOT A VERIFICATION. The old record
/// goes offline; the one that answered is recorded as itself.
#[test]
fn test_a_different_instrument_at_a_known_ip_does_not_verify_the_old_one() {
    let mut sc = scanner_at("/tmp/test_other_instrument.json");
    let t0 = 10_000;
    sc.reconcile_or_insert_device(agilent_33210a(), "44.44.44.152", 5025, "TCPIP0::44.44.44.152::5025::SOCKET", "", t0);
    let other = |_: &str, _: u16, _: &str| Some(idn_of("Agilent Technologies", "33220A", "MY44044028"));
    let events = sc.check_known_devices_with(t0 + 30, &HashMap::new(), &no_listers, &other);

    assert!(!events.iter().any(|e| matches!(e, ScannerEvent::DeviceVerified(d) if d.serial == "MY48000299")));
    assert!(!sc.known_devices["33210a-my48000299"].is_online);
    assert!(events.iter().any(|e| matches!(e, ScannerEvent::DeviceDiscovered(d) if d.serial == "MY44044028")));
    let live = sc.live_devices_at(t0 + 30);
    assert_eq!(live.len(), 1);
    assert!(live.contains_key("33220a-my44044028"));

    // And the same instrument answering IS a verification.
    let same = |_: &str, _: u16, _: &str| Some(agilent_33210a());
    let mut sc = scanner_at("/tmp/test_same_instrument.json");
    sc.reconcile_or_insert_device(agilent_33210a(), "44.44.44.152", 5025, "TCPIP0::44.44.44.152::5025::SOCKET", "", t0);
    let events = sc.check_known_devices_with(t0 + 30, &HashMap::new(), &no_listers, &same);
    assert!(matches!(&events[..], [ScannerEvent::DeviceVerified(d)] if d.last_seen == t0 + 30));
}

/// A serial-less GPIB instrument is who its gateway lists AND what that
/// name answers: a 34401A swapped for a 54641D at gpib7,4 is not the 34401A.
#[test]
fn test_gateway_listing_needs_the_same_model_to_reidentify() {
    let mut sc = scanner_at("/tmp/test_gateway_reidentify.json");
    let t0 = 10_000;
    let r = "TCPIP0::44.44.44.222::gpib7,4::INSTR";
    sc.reconcile_or_insert_device(idn_of("HEWLETT-PACKARD", "34401A", "0"), "44.44.44.222", 1024, r, "", t0);
    sc.known_devices.values_mut().for_each(|d| d.is_online = false); // e.g. loaded from disk
    let listed = |_: &str| Some(vec!["gpib7,4".to_string()]);
    let scope = |_: &str, _: u16, _: &str| Some(idn_of("AGILENT TECHNOLOGIES", "54641D", "0"));
    sc.check_known_devices_with(t0 + 30, &HashMap::new(), &listed, &scope);
    assert!(!sc.known_devices["34401a-tcpip0-44-44-44-222-gpib7-4-instr"].is_online);
    assert!(sc.known_devices["54641d-tcpip0-44-44-44-222-gpib7-4-instr"].is_online);
    assert_eq!(sc.live_devices_at(t0 + 30).len(), 1);
}

/// THE FIVE-MINUTE RULE. A gateway instrument refreshed by its listing
/// alone still has to answer `*IDN?` within the TTL, or it decays.
#[test]
fn test_a_finding_decays_after_verified_ttl() {
    let mut sc = scanner_at("/tmp/test_decay.json");
    let t0 = 10_000;
    let r = "TCPIP0::44.44.44.222::gpib7,4::INSTR";
    sc.reconcile_or_insert_device(idn_of("HEWLETT-PACKARD", "34401A", "0"), "44.44.44.222", 1024, r, "", t0);
    assert_eq!(sc.live_devices_at(t0 + VERIFIED_TTL_SECS).len(), 1, "trusted up to the TTL");
    assert!(sc.live_devices_at(t0 + VERIFIED_TTL_SECS + 1).is_empty(), "and not a second past it");

    let listed = |_: &str| Some(vec!["gpib7,4".to_string()]);
    let silent = |_: &str, _: u16, _: &str| None;
    // Listed, recently identified: refreshed without a bus exchange.
    sc.check_known_devices_with(t0 + 100, &HashMap::new(), &listed, &silent);
    assert_eq!(sc.known_devices.values().next().unwrap().last_seen, t0 + 100);
    // Due a re-identify that gets no answer: NOT refreshed...
    sc.check_known_devices_with(t0 + 200, &HashMap::new(), &listed, &silent);
    assert_eq!(sc.known_devices.values().next().unwrap().last_seen, t0 + 100);
    assert_eq!(sc.live_devices_at(t0 + 200).len(), 1, "...not condemned yet either");
    // ...and five minutes after the last verification it is history.
    let events = sc.check_known_devices_with(t0 + 100 + VERIFIED_TTL_SECS + 1, &HashMap::new(), &listed, &silent);
    assert!(matches!(&events[..], [ScannerEvent::DeviceOffline(_)]));
    assert!(sc.live_devices_at(t0 + 100 + VERIFIED_TTL_SECS + 1).is_empty());
}
