// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The lifecycle's own tests, and one block per kind that used to have no
//! death: MIDI ports, RAVENNA streams, Plugin-PTP's clocks, ping hosts, and
//! NIC / Wi-Fi / Bluetooth things. Each dies by its TTL (where its agent
//! restates), by retraction (where its wire has one), with its agent, and
//! comes back from the graveyard on a fresh sighting.

use super::agents::AgentPulses;
use super::model::DEATHS_KEPT;
use crate::state::test_support::test_state;
use crate::state::{now_secs, DiscoveryState};

/// Every agent has pulsed just now.
fn all_live(st: &mut DiscoveryState) {
    let now = now_secs();
    for t in ["midi", "ravenna", "ptp", "ping", "nic", "wifi", "bluetooth", "visa"] {
        st.agents.pulse(t, now);
    }
}

/// `token` pulsed long ago and has been silent since.
fn agent_gone(st: &mut DiscoveryState, token: &str) {
    st.agents.pulse(token, now_secs() - 600);
}

fn graves(st: &DiscoveryState, kind: &str) -> usize {
    st.deaths.iter().filter(|d| d.kind == kind).count()
}

// ── The agent judgement ──────────────────────────────────────────────────────

#[test]
fn an_agent_is_live_for_three_ticks_and_judged_only_after_three() {
    let mut a = AgentPulses::new(1_000);
    assert!(a.dead("midi", 1_040).is_none(), "never heard, but not yet judged");
    let why = a.dead("midi", 1_046).expect("never heard in 46 s of watching");
    assert!(why.contains("Plugin-MIDI is not live"), "{why}");
    a.pulse("midi", 1_050);
    assert!(a.dead("midi", 1_095).is_none());
    assert!(a.dead("midi", 1_096).unwrap().contains("past 3 missed ticks (45s)"));
    a.declare_tick("midi", Some(30));
    assert!(a.dead("midi", 1_096).is_none(), "a slower tick is a wider window");
    a.declare_tick("midi", None);
    assert_eq!(a.window("midi"), 45);
}

// ── One path ─────────────────────────────────────────────────────────────────

#[test]
fn the_graveyard_keeps_one_number_of_deaths() {
    let mut st = test_state(60);
    all_live(&mut st);
    for i in 0..(DEATHS_KEPT + 20) {
        st.record_ping(crate::ping::PingSeen { ip: format!("10.0.{}.{}", i / 250, i % 250), mac: None, hostname: None, vendor: None, rtt_ms: None });
    }
    for e in st.ping_hosts.values_mut() {
        e.last_seen = now_secs() - crate::ping::PING_TTL_SECS - 1;
    }
    let dead = st.reap_dead();
    assert_eq!(dead.len(), DEATHS_KEPT + 20);
    assert_eq!(st.deaths.len(), DEATHS_KEPT);
    assert_eq!(st.deaths_total, (DEATHS_KEPT + 20) as u64);
}

// ── MIDI ports ───────────────────────────────────────────────────────────────

fn midi(st: &mut DiscoveryState, leaf: &str, value: &str) -> Option<crate::state::DeathRecord> {
    let t = format!("APK.audio/System/Protocols/midi/Device/Input/Dev1/{leaf}");
    st.record_midi_bus(crate::midi_bus::classify(&t, value.as_bytes()).unwrap())
}

#[test]
fn a_retracted_midi_port_is_buried_as_having_left() {
    let mut st = test_state(60);
    all_live(&mut st);
    midi(&mut st, "name", "Keystation 88 MK3:Keystation 88 MK3 MIDI 1 20:0");
    assert!(st.midi_hardware_present());
    let rec = midi(&mut st, "name", "").expect("a death");
    assert!(rec.reason.starts_with("left:"), "{}", rec.reason);
    assert!(rec.topics.is_empty(), "Plugin-MIDI's leaves are its own");
    assert!(!rec.can_probe);
    assert_eq!(rec.orphaned_service.as_deref(), Some("midi"), "its last real port left");
    assert!(st.midi_ports.is_empty());
    assert_eq!(graves(&st, "midi"), 1);
    assert!(midi(&mut st, "name", "").is_none(), "already buried");
}

#[test]
fn a_midi_port_has_no_ttl_while_plugin_midi_lives_and_dies_with_it() {
    let mut st = test_state(60);
    all_live(&mut st);
    midi(&mut st, "name", "Keystation 88 MK3:Keystation 88 MK3 MIDI 1 20:0");
    // Retained and never restated: an old `last_seen` is not silence.
    st.midi_ports.values_mut().for_each(|p| p.last_seen = now_secs() - 3_600);
    assert!(st.reap_dead().is_empty());
    agent_gone(&mut st, "midi");
    let dead = st.reap_dead();
    assert_eq!(dead.len(), 1);
    assert!(dead[0].reason.contains("Plugin-MIDI is not live"), "{}", dead[0].reason);
    assert_eq!(dead[0].orphaned_service, None, "a dead agent is the watchdog's, never orphaned");
    assert!(st.midi_ports.is_empty());
}

#[test]
fn a_buried_midi_port_described_again_leaves_the_graveyard() {
    let mut st = test_state(60);
    all_live(&mut st);
    midi(&mut st, "name", "Keystation");
    midi(&mut st, "name", "");
    assert_eq!(graves(&st, "midi"), 1);
    midi(&mut st, "name", "Keystation");
    assert_eq!(graves(&st, "midi"), 0);
    assert_eq!(st.midi_ports.len(), 1);
}

// ── RAVENNA streams ──────────────────────────────────────────────────────────

fn ravenna(st: &mut DiscoveryState) {
    let t = "APK.audio/System/Protocols/ravenna/Device/WBS-32ME_local/STREAM-1/destination";
    st.record_ravenna_bus(crate::ravenna_bus::classify(t, b"239.1.44.176").unwrap());
}

#[test]
fn a_ravenna_stream_unsaid_past_its_ttl_is_buried_not_dropped() {
    let mut st = test_state(60);
    all_live(&mut st);
    ravenna(&mut st);
    st.ravenna_streams.values_mut().for_each(|s| s.last_seen = now_secs() - crate::ravenna_bus::STREAM_TTL_SECS);
    assert!(st.reap_dead().is_empty(), "inside the TTL");
    st.ravenna_streams.values_mut().for_each(|s| s.last_seen = now_secs() - crate::ravenna_bus::STREAM_TTL_SECS - 1);
    let dead = st.reap_dead();
    assert_eq!(dead.len(), 1);
    assert_eq!((dead[0].kind.as_str(), dead[0].ip.as_str()), ("ravenna", "239.1.44.176"));
    assert!(dead[0].reason.contains("stopped restating"), "{}", dead[0].reason);
    assert_eq!(dead[0].orphaned_service.as_deref(), Some("ravenna"));
    assert_eq!(graves(&st, "ravenna"), 1);
}

#[test]
fn a_ravenna_stream_dies_with_plugin_ravenna_and_comes_back_when_restated() {
    let mut st = test_state(60);
    all_live(&mut st);
    ravenna(&mut st);
    agent_gone(&mut st, "ravenna");
    let dead = st.reap_dead();
    assert!(dead[0].reason.contains("Plugin-RAVENNA is not live"), "{}", dead[0].reason);
    assert_eq!(dead[0].orphaned_service, None);
    all_live(&mut st);
    ravenna(&mut st);
    assert_eq!(graves(&st, "ravenna"), 0, "restated: exhumed");
    assert_eq!(st.ravenna_live_streams(now_secs()), 1);
}

// RAVENNA has no retraction on its wire: a stream leaves by no longer being
// said (ravenna_bus.rs), which is the TTL death above.

// ── Plugin-PTP's clocks ──────────────────────────────────────────────────────

fn ptp_leaf(st: &mut DiscoveryState, leaf: &str, value: &str) -> Option<crate::state::DeathRecord> {
    let t = format!("APK.audio/System/Protocols/ptp/Device/00_0A_92_FF_FE_01_56_A3-1-d0/{leaf}");
    st.record_ptp_bus(crate::ptp_bus::classify(&t, value.as_bytes()).unwrap())
}

#[test]
fn a_plugin_ptp_clock_lives_from_its_clock_id_and_dies_by_its_ttl() {
    let mut st = test_state(60);
    all_live(&mut st);
    ptp_leaf(&mut st, "domain", "0");
    assert!(st.ptp_plugin_clocks.is_empty(), "a leaf of an unnamed clock holds nothing");
    ptp_leaf(&mut st, "clock_id", "00:0A:92:FF:FE:01:56:A3");
    ptp_leaf(&mut st, "domain", "0");
    assert_eq!(st.ptp_plugin_clocks.len(), 1);
    st.ptp_plugin_clocks.values_mut().for_each(|c| c.last_seen = now_secs() - super::PTP_PLUGIN_TTL_SECS - 1);
    let dead = st.reap_dead();
    assert_eq!(dead.len(), 1);
    assert_eq!(dead[0].kind, "ptp-plugin");
    assert!(dead[0].reason.contains("Plugin-PTP stopped restating"), "{}", dead[0].reason);
    assert_eq!(dead[0].orphaned_service, None, "PTP is always on: never orphaned");
}

#[test]
fn a_retracted_plugin_ptp_clock_is_buried_and_back_when_said_again() {
    let mut st = test_state(60);
    all_live(&mut st);
    ptp_leaf(&mut st, "clock_id", "00:0A:92:FF:FE:01:56:A3");
    let rec = ptp_leaf(&mut st, "clock_id", "").expect("a death");
    assert!(rec.reason.contains("Plugin-PTP retracted"));
    assert_eq!(graves(&st, "ptp-plugin"), 1);
    ptp_leaf(&mut st, "clock_id", "00:0A:92:FF:FE:01:56:A3");
    assert_eq!(graves(&st, "ptp-plugin"), 0);
}

#[test]
fn a_plugin_ptp_clock_dies_with_plugin_ptp() {
    let mut st = test_state(60);
    all_live(&mut st);
    ptp_leaf(&mut st, "clock_id", "00:0A:92:FF:FE:01:56:A3");
    agent_gone(&mut st, "ptp");
    let dead = st.reap_dead();
    assert_eq!(dead.len(), 1);
    assert!(dead[0].reason.contains("Plugin-PTP is not live"));
}

// ── Ping hosts ───────────────────────────────────────────────────────────────

fn ping(st: &mut DiscoveryState, ip: &str) {
    st.record_ping(crate::ping::PingSeen { ip: ip.into(), mac: Some("00:30:D3:0A:1B:2C".into()), hostname: None, vendor: None, rtt_ms: Some(0.4) });
}

#[test]
fn a_ping_host_unsaid_past_its_ttl_is_buried_so_the_table_no_longer_only_grows() {
    let mut st = test_state(60);
    all_live(&mut st);
    ping(&mut st, "44.44.44.222");
    st.ping_hosts.values_mut().for_each(|h| h.last_seen = now_secs() - crate::ping::PING_TTL_SECS - 1);
    let dead = st.reap_dead();
    assert_eq!(dead.len(), 1);
    assert_eq!((dead[0].kind.as_str(), dead[0].ip.as_str()), ("ping", "44.44.44.222"));
    assert!(dead[0].reason.contains("Plugin-PING"), "{}", dead[0].reason);
    assert!(!dead[0].can_probe, "Plugin-PING is the one that pings");
    assert!(st.ping_hosts.is_empty());
}

#[test]
fn ping_hosts_die_with_plugin_ping_and_come_back_with_it() {
    let mut st = test_state(60);
    all_live(&mut st);
    ping(&mut st, "44.44.44.222");
    ping(&mut st, "44.44.44.223");
    agent_gone(&mut st, "ping");
    let dead = st.reap_dead();
    assert_eq!(dead.len(), 2);
    assert!(dead.iter().all(|d| d.reason.contains("Plugin-PING is not live") && d.orphaned_service.is_none()));
    assert_eq!(graves(&st, "ping"), 2);
    // Probing it is refused: only the agent can bring it back.
    assert!(st.graveyard_probe_targets().iter().all(|(_, _, p)| p != "ping"));
    assert!(!st.resurrect_with("44.44.44.222", true).resurrected);
    // Plugin-PING is back and says it again.
    all_live(&mut st);
    ping(&mut st, "44.44.44.222");
    assert_eq!(graves(&st, "ping"), 1);
    assert!(st.deaths.iter().all(|d| d.id != "44.44.44.222"));
}

// Plugin-PING has no retraction: a host that stops answering stops being
// said (ping.rs), which is the TTL death above.

// ── NIC / Wi-Fi / Bluetooth ──────────────────────────────────────────────────

fn hw(st: &mut DiscoveryState, topic: &str, value: &str) {
    st.record_hardware_bus(crate::hardware_bus::classify(topic, value.as_bytes()).unwrap());
}

const PEER: &str = "APK.audio/System/Protocols/bluetooth/Peer/D2-cd/name";
const NIC: &str = "APK.audio/System/Protocols/nic/Device/Interface/aa:bb/name";

#[test]
fn a_bluetooth_peer_gone_quiet_left_and_is_not_worded_as_a_failure() {
    let mut st = test_state(60);
    all_live(&mut st);
    hw(&mut st, PEER, "Headphones");
    st.hardware.values_mut().for_each(|e| e.last_seen = now_secs() - super::HARDWARE_TTL_SECS - 1);
    let dead = st.reap_dead();
    assert_eq!(dead.len(), 1);
    assert_eq!(dead[0].kind, "bluetooth");
    assert!(dead[0].reason.starts_with("left:"), "{}", dead[0].reason);
    assert!(dead[0].label.contains("Headphones"));
    assert!(st.hardware.is_empty());
}

#[test]
fn a_hardware_thing_dies_with_its_plugin_and_returns_when_restated() {
    let mut st = test_state(60);
    all_live(&mut st);
    hw(&mut st, NIC, "eth0");
    hw(&mut st, PEER, "Headphones");
    agent_gone(&mut st, "nic");
    let dead = st.reap_dead();
    assert_eq!(dead.len(), 1, "only Plugin-NIC's things");
    assert!(dead[0].reason.contains("Plugin-NIC is not live"));
    assert_eq!(st.hardware.len(), 1);
    all_live(&mut st);
    hw(&mut st, NIC, "eth0");
    assert_eq!(graves(&st, "nic"), 0);
    assert_eq!(st.hardware_count("nic", "interfaces", now_secs(), 120), 1);
}

#[test]
fn a_cleared_hardware_field_is_not_a_death() {
    let mut st = test_state(60);
    all_live(&mut st);
    hw(&mut st, NIC, "eth0");
    hw(&mut st, NIC, "");
    assert_eq!(st.hardware.len(), 1, "an empty payload clears one field, not the thing");
    assert!(st.reap_dead().is_empty());
}

// ── Usage ────────────────────────────────────────────────────────────────────

#[test]
fn serving_is_one_question_across_the_tables() {
    let mut st = test_state(60);
    all_live(&mut st);
    let now = now_secs();
    assert!(!st.serving("midi", now));
    midi(&mut st, "name", "Midi Through:Midi Through Port-0 14:0");
    assert!(!st.serving("midi", now), "Midi Through is never a reason");
    ravenna(&mut st);
    assert!(st.serving("ravenna", now));
    assert!(st.serving_plugins(now).contains("ravenna"));
    assert!(!st.serving_plugins(now).contains("ping"), "nothing raises Plugin-PING on a sighting");
}
