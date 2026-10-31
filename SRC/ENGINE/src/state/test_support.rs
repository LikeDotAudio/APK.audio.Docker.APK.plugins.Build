// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Fixtures the state tests share across files.

use crate::dante::DanteMsg;
use crate::mdns::MdnsDiscovered;
use crate::ptp::PtpDiscovered;
use crate::scanner::DiscoveredDevice;
use crate::state::{now_secs, DiscoveryState};

pub(in crate::state) fn test_state(ttl: u64) -> DiscoveryState {
    let mut st = DiscoveryState::new(
        8120,
        "127.0.0.1".to_string(),
        1883,
        30,
        300,
        ttl,
        "docker-compose.yml".to_string(),
    );
    // What the coordinator copies from the launcher at boot (boot/stores.rs):
    // the fixture compose tree's always-on plugins.
    st.always_on = crate::launcher::test_support::fixture_always_on().into_iter().collect();
    st
}

pub(in crate::state) fn snapshot(online: bool, retained: bool) -> DanteMsg {
    DanteMsg::Snapshot {
        segment: "Stagebox".to_string(),
        payload: Some(crate::dante::tests::stagebox_json(online)),
        retained,
    }
}

/// Drag every Dante device's bus evidence back by `secs`.
pub(in crate::state) fn age_dante(st: &mut DiscoveryState, secs: u64) {
    for e in st.dante_devices.values_mut() {
        e.last_seen = now_secs() - secs;
    }
}

pub(in crate::state) fn gpib_instrument(id: &str, model: &str, resource: &str) -> DiscoveredDevice {
    DiscoveredDevice {
        id: id.to_string(),
        ip: "44.44.44.222".to_string(),
        port: 1024,
        protocol: "visa".to_string(),
        family: "Multimeter".to_string(),
        make: "HEWLETT-PACKARD".to_string(),
        model: model.to_string(),
        serial: "0".to_string(),
        firmware: "11-5-3".to_string(),
        raw_idn: format!("HEWLETT-PACKARD,{model},0,11-5-3"),
        resource: resource.to_string(),
        status: "identified".to_string(),
        is_online: true,
        first_seen: now_secs(),
        last_seen: now_secs(),
        ..Default::default()
    }
}

// ── IT SHOULD NOT TRUST ANYTHING: ONE BOX, ONE ROW, BY MAC ───────────────

pub(in crate::state) const AGILENT_MAC: &str = "00:30:d3:0a:be:d9";
pub(in crate::state) const DANTE_MAC: &str = "00:1d:c1:aa:bb:cc";

/// A state whose ARP view is exactly `arp` — nothing from this host's table.
pub(in crate::state) fn state_with_arp(arp: &[(&str, &str)]) -> DiscoveryState {
    let mut st = test_state(120);
    st.arp_macs.clear();
    st.arp_history.clear();
    let macs = arp.iter().map(|(ip, mac)| (ip.to_string(), mac.to_string())).collect();
    st.observe_arp(macs, 1);
    st
}

pub(in crate::state) fn agilent_at(ip: &str) -> DiscoveredDevice {
    DiscoveredDevice {
        id: "33210a-my48000299".to_string(),
        ip: ip.to_string(),
        port: 5025,
        protocol: "visa".to_string(),
        family: "Generator".to_string(),
        make: "Agilent Technologies".to_string(),
        model: "33210A".to_string(),
        serial: "MY48000299".to_string(),
        resource: format!("TCPIP0::{ip}::5025::SOCKET"),
        status: "identified".to_string(),
        is_online: true,
        first_seen: now_secs(),
        last_seen: now_secs(),
        mac: AGILENT_MAC.to_string(),
        identified_at: now_secs(),
        ..Default::default()
    }
}

pub(in crate::state) fn metro16_snapshot(addresses: &[&str]) -> DanteMsg {
    let mut v = crate::dante::tests::stagebox_json(true);
    v["name"] = serde_json::json!("Metro16-DANTE2AVB");
    v["mac"] = serde_json::json!(DANTE_MAC);
    v["endpoints"]["addresses"] = serde_json::json!(addresses);
    DanteMsg::Snapshot { segment: "Metro16-DANTE2AVB".to_string(), payload: Some(v), retained: false }
}

pub(in crate::state) fn dante_mdns(st: &mut DiscoveryState, ip: &str, age: u64) {
    st.record_mdns(&MdnsDiscovered {
        service_type: "_netaudio-arc._sub._audinate._udp".to_string(),
        plugin_token: "dante".to_string(),
        device_name: "Metro16-DANTE2AVB".to_string(),
        source_ip: ip.to_string(),
    });
    for e in st.mdns_services.values_mut().filter(|e| e.source_ip == ip) {
        e.last_seen = now_secs() - age;
    }
}

pub(in crate::state) fn dante_clock(st: &mut DiscoveryState, ip: &str) {
    st.record_ptp(&PtpDiscovered {
        clock_identity: "00:1d:c1:ff:fe:aa:bb:cc".to_string(),
        domain: 0,
        message_type: "Sync".to_string(),
        version: 2,
        source_ip: ip.to_string(),
        port: 319,
        sequence_id: 1,
        raw: Vec::new(),
    });
}
