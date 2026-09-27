// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.

use crate::mdns::MdnsDiscovered;
use crate::scanner::VERIFIED_TTL_SECS;
use crate::state::test_support::*;
use crate::state::{is_gateway_bus_resource, now_secs};

/// A GPIB INSTRUMENT IS NOT A HOST. Two instruments on the E5810's bus
/// share its address and must still be two rows, each showing it.
#[test]
fn test_instruments_behind_one_gateway_are_separate_rows() {
    let mut st = test_state(120);
    st.record_device(gpib_instrument("a", "34401A", "TCPIP0::44.44.44.222::gpib7,4::INSTR"));
    st.record_device(gpib_instrument("b", "54641D", "TCPIP0::44.44.44.222::gpib7,16::INSTR"));
    let roster = st.roster(now_secs(), st.presence_ttl());
    assert_eq!(roster.len(), 2, "one row per instrument on the bus: {roster:?}");
    assert!(roster.iter().all(|r| r.address == "44.44.44.222"));
    let mut names: Vec<_> = roster.iter().map(|r| r.name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["HEWLETT-PACKARD 34401A", "HEWLETT-PACKARD 54641D"]);
}

#[test]
fn test_gateway_bus_resource() {
    assert!(is_gateway_bus_resource("TCPIP0::44.44.44.222::gpib7,4::INSTR"));
    assert!(is_gateway_bus_resource("TCPIP::44.44.44.222::gpib0,22::INSTR"));
    assert!(!is_gateway_bus_resource("TCPIP0::44.44.44.33::5025::SOCKET"));
    assert!(!is_gateway_bus_resource("TCPIP0::44.44.44.66::inst0::INSTR"));
    assert!(!is_gateway_bus_resource("TCPIP0::44.44.44.66::INSTR"));
}

/// THE BENCH AFTER DHCP: the 33210A holds .152, the Metro16 moved to .164
/// but the controller still lists .152 first and its clock was heard from
/// .152. Two boxes, two rows — the generator's row carries nothing Dante.
#[test]
fn test_a_shared_ip_does_not_merge_two_boxes() {
    let mut st = state_with_arp(&[("44.44.44.152", AGILENT_MAC), ("44.44.44.164", DANTE_MAC)]);
    st.record_device(agilent_at("44.44.44.152"));
    st.record_dante(metro16_snapshot(&["44.44.44.152", "44.44.44.164"]));
    dante_mdns(&mut st, "44.44.44.152", 100);
    dante_mdns(&mut st, "44.44.44.164", 1);
    dante_clock(&mut st, "44.44.44.152");

    let roster = st.roster(now_secs(), st.presence_ttl());
    assert_eq!(roster.len(), 2, "{roster:#?}");
    let generator = roster.iter().find(|r| r.mac.as_deref() == Some(AGILENT_MAC)).unwrap();
    assert_eq!(generator.address, "44.44.44.152");
    assert_eq!(generator.name, "Agilent Technologies 33210A");
    assert!(generator.address_current && generator.is_online);
    assert!(generator.services.iter().all(|s| s.wire == "visa"), "no Dante evidence on the generator: {:?}", generator.services);

    let metro = roster.iter().find(|r| r.mac.as_deref() == Some(DANTE_MAC)).unwrap();
    assert_eq!(metro.address, "44.44.44.164");
    assert_eq!(metro.name, "Metro16-DANTE2AVB");
    assert!(metro.address_current && metro.is_online);
    assert!(metro.services.iter().any(|s| s.wire == "dante"));
    let ptp = metro.services.iter().find(|s| s.wire == "ptp").expect("its own clock, on its own row");
    assert!(ptp.stale, "heard from .152, which is not its address any more");
}

/// TWO MACS AT ONE IP OVER TIME ARE TWO ROWS. A clock whose EUI-64 names
/// box X was heard at .152; ARP now puts box Y there. And an mDNS
/// announcement heard at .152 before Y arrived is X's, so Y does not get it.
#[test]
fn test_two_macs_at_one_ip_over_time_are_two_rows() {
    let mut st = state_with_arp(&[("44.44.44.152", DANTE_MAC)]);
    dante_clock(&mut st, "44.44.44.152");
    st.record_mdns(&MdnsDiscovered {
        service_type: "_airplay._tcp".to_string(),
        plugin_token: "appletv".to_string(),
        device_name: "Old Box".to_string(),
        source_ip: "44.44.44.152".to_string(),
    });
    for e in st.mdns_services.values_mut() {
        e.last_seen = now_secs() - 20;
    }
    // DHCP hands .152 to the generator.
    st.observe_arp([("44.44.44.152".to_string(), AGILENT_MAC.to_string())].into(), now_secs() - 10);
    st.record_device(agilent_at("44.44.44.152"));

    let roster = st.roster(now_secs(), st.presence_ttl());
    assert_eq!(roster.len(), 2, "{roster:#?}");
    let generator = roster.iter().find(|r| r.mac.as_deref() == Some(AGILENT_MAC)).unwrap();
    assert!(generator.services.iter().all(|s| s.wire == "visa"), "{:?}", generator.services);
    assert_eq!(generator.name, "Agilent Technologies 33210A");
    let old = roster.iter().find(|r| r.mac.as_deref() == Some(DANTE_MAC)).unwrap();
    assert_eq!(old.address, "44.44.44.152");
    assert!(!old.is_online && !old.address_current, "last-known, not current");
}

/// Past VERIFIED_TTL_SECS an instrument is not online and its address is
/// last-known — in the roster and in the counters.
#[test]
fn test_an_instrument_past_the_verified_ttl_is_history() {
    let mut st = state_with_arp(&[]);
    let mut dev = agilent_at("44.44.44.152");
    dev.last_seen = now_secs() - VERIFIED_TTL_SECS - 1;
    st.record_device(dev);
    let roster = st.roster(now_secs(), st.presence_ttl());
    assert_eq!(roster.len(), 1);
    assert!(!roster[0].is_online && !roster[0].address_current);
    assert_eq!(st.get_counters().online_devices, 0);
    assert_eq!(st.status_snapshot_json()["devices"][0]["is_online"], false);
}
