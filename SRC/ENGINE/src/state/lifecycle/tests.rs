// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The lifecycle's own tests, and one block per kind that used to have no
//! death: MIDI ports, RAVENNA streams, Plugin-PTP's clocks, ping hosts, and
//! NIC / Wi-Fi / Bluetooth things. Each dies when its proof ages past its
//! agent's window, when its agent withdraws it, with its agent, and comes
//! back from the graveyard when its agent proves it again.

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
// Every reported kind below is fed as its agent says it on the bus since
// ROAD-3437 step 3: a record and a proof (`state/wires/reported.rs`).

use crate::state::wires::reported::test_feed::{record, say, say_now, withdraw};

const KEYS: &str = "Keystation 88 MK3:Keystation 88 MK3 MIDI 1 20:0";

fn midi_rec(name: &str) -> serde_json::Value {
    record("midi", &format!("midi:{}", name.replace([' ', ':'], "_")), name, name,
        serde_json::json!({"midi": {"direction": "input", "portIndex": 1}}))
}

#[test]
fn a_withdrawn_midi_port_is_buried_as_having_left() {
    let mut st = test_state(60);
    all_live(&mut st);
    say_now(&mut st, "midi", &midi_rec(KEYS));
    assert!(st.midi_hardware_present());
    let rec = withdraw(&mut st, "midi", midi_rec(KEYS)["deviceId"].as_str().unwrap()).pop().expect("a death");
    assert!(rec.reason.contains("withdrew"), "{}", rec.reason);
    assert!(rec.topics.is_empty(), "Plugin-MIDI's documents are its own");
    assert!(!rec.can_probe);
    assert_eq!(rec.orphaned_service.as_deref(), Some("midi"), "its last real port left");
    assert!(st.midi_ports.is_empty());
    assert_eq!(graves(&st, "midi"), 1);
}

#[test]
fn a_midi_port_dies_with_plugin_midi() {
    let mut st = test_state(60);
    all_live(&mut st);
    say_now(&mut st, "midi", &midi_rec(KEYS));
    assert!(st.reap_dead().is_empty());
    agent_gone(&mut st, "midi");
    let dead = st.reap_dead();
    assert_eq!(dead.len(), 1);
    assert!(dead[0].reason.contains("Plugin-MIDI is not live"), "{}", dead[0].reason);
    assert_eq!(dead[0].orphaned_service, None, "a dead agent is the watchdog's, never orphaned");
    assert!(st.midi_ports.is_empty());
    // The agent is back and proves it again: on the table, out of the graveyard.
    all_live(&mut st);
    say_now(&mut st, "midi", &midi_rec(KEYS));
    assert_eq!(graves(&st, "midi"), 0);
    assert_eq!(st.midi_ports.len(), 1);
}

// ── RAVENNA streams ──────────────────────────────────────────────────────────

fn ravenna_rec() -> serde_json::Value {
    record("ravenna", "ravenna:WBS-32ME.local", "WBS-32ME.local", "WBS-32ME.local",
        serde_json::json!({"ravenna": {"streams": [{"session": "STREAM-1", "destination": "239.1.44.176"}]}}))
}

#[test]
fn a_ravenna_stream_whose_proof_ages_past_its_window_is_buried_not_dropped() {
    let mut st = test_state(60);
    all_live(&mut st);
    let ttl = st.agents.reported_ttl("ravenna");
    let at = now_secs() - ttl + 2;
    say(&mut st, "ravenna", &ravenna_rec(), at);
    assert!(st.reap_dead().is_empty(), "inside the window");
    // The reaper's next look, after the window has passed with no new proof.
    let deaths = st.reap_reported_things(at + ttl + 1);
    let dead = st.bury(deaths);
    assert_eq!(dead.len(), 1, "{:?}", st.deaths);
    assert_eq!((dead[0].kind.as_str(), dead[0].ip.as_str()), ("ravenna", "239.1.44.176"));
    assert!(dead[0].reason.contains("has not re-verified it"), "{}", dead[0].reason);
    assert_eq!(dead[0].orphaned_service.as_deref(), Some("ravenna"));
    assert_eq!(graves(&st, "ravenna"), 1);
}

#[test]
fn a_ravenna_stream_dies_with_plugin_ravenna_and_comes_back_when_proven() {
    let mut st = test_state(60);
    all_live(&mut st);
    say_now(&mut st, "ravenna", &ravenna_rec());
    agent_gone(&mut st, "ravenna");
    let dead = st.reap_dead();
    assert!(dead[0].reason.contains("Plugin-RAVENNA is not live"), "{}", dead[0].reason);
    assert_eq!(dead[0].orphaned_service, None);
    all_live(&mut st);
    say_now(&mut st, "ravenna", &ravenna_rec());
    assert_eq!(graves(&st, "ravenna"), 0, "proven again: exhumed");
    assert_eq!(st.ravenna_live_streams(now_secs()), 1);
}

#[test]
fn a_reported_thing_whose_agent_comes_back_is_put_back_by_the_reaper() {
    let mut st = test_state(60);
    all_live(&mut st);
    say_now(&mut st, "ravenna", &ravenna_rec());
    agent_gone(&mut st, "ravenna");
    st.reap_dead();
    assert!(st.ravenna_streams.is_empty());
    // Its proof is still fresh; the agent pulses again.
    all_live(&mut st);
    st.reap_dead();
    assert_eq!(st.ravenna_streams.len(), 1, "alive again by stage 4: back on its table");
}

// ── Plugin-PTP's clocks ──────────────────────────────────────────────────────

fn ptp_rec() -> serde_json::Value {
    let mut r = record("ptp", "ptp:00_0A_92_FF_FE_01_56_A3-1-d0", "00_0A_92_FF_FE_01_56_A3-1-d0", "PTP Clock",
        serde_json::json!({"ptp": {"clockIdentity": "00:0A:92:FF:FE:01:56:A3", "domain": 0}}));
    r["serial"] = "00_0A_92_FF_FE_01_56_A3-1-d0".into();
    r
}

#[test]
fn a_plugin_ptp_clock_lives_while_proven_and_dies_past_its_window() {
    let mut st = test_state(60);
    all_live(&mut st);
    st.agents.declare_verify_period("ptp", Some(90));
    say_now(&mut st, "ptp", &ptp_rec());
    assert_eq!(st.ptp_plugin_clocks.len(), 1);
    assert_eq!(st.agents.reported_ttl("ptp"), 90);
    // A proof restated 91 s ago is already past the window: buried as it is read.
    let dead = say(&mut st, "ptp", &ptp_rec(), now_secs() - 91);
    assert_eq!(dead.len(), 1);
    assert_eq!(dead[0].kind, "ptp-plugin");
    assert!(dead[0].reason.contains("Plugin-PTP has not re-verified it"), "{}", dead[0].reason);
    assert_eq!(dead[0].orphaned_service, None, "PTP is always on: never orphaned");
}

/// ROAD-3462: the always-on set is the state's own (copied from the launcher),
/// not a process global — the same death orphans PTP once it is not in it.
#[test]
fn the_always_on_set_that_spares_a_plugin_is_the_states() {
    let mut st = test_state(60);
    st.always_on.remove("ptp");
    all_live(&mut st);
    st.agents.declare_verify_period("ptp", Some(90));
    say_now(&mut st, "ptp", &ptp_rec());
    let dead = say(&mut st, "ptp", &ptp_rec(), now_secs() - 91);
    assert_eq!(dead.len(), 1);
    assert_eq!(dead[0].orphaned_service.as_deref(), Some("ptp"), "not always-on here: orphaned");
}

#[test]
fn a_withdrawn_plugin_ptp_clock_is_buried_and_back_when_said_again() {
    let mut st = test_state(60);
    all_live(&mut st);
    say_now(&mut st, "ptp", &ptp_rec());
    let rec = withdraw(&mut st, "ptp", "ptp:00_0A_92_FF_FE_01_56_A3-1-d0").pop().expect("a death");
    assert!(rec.reason.contains("withdrew"));
    assert_eq!(graves(&st, "ptp-plugin"), 1);
    say_now(&mut st, "ptp", &ptp_rec());
    assert_eq!(graves(&st, "ptp-plugin"), 0);
}

#[test]
fn a_plugin_ptp_clock_dies_with_plugin_ptp() {
    let mut st = test_state(60);
    all_live(&mut st);
    say_now(&mut st, "ptp", &ptp_rec());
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

fn peer() -> serde_json::Value {
    record("bluetooth", "bluetooth:D2-cd", "D2:cd", "Headphones",
        serde_json::json!({"bluetoothPeer": {"key": "D2-cd", "name": "Headphones"}}))
}

fn nic() -> serde_json::Value {
    record("nic", "nic:aa-bb", "aa:bb", "eth0", serde_json::json!({"nicInterface": {"key": "aa:bb", "name": "eth0"}}))
}

#[test]
fn a_bluetooth_peer_the_plugin_says_offline_left_and_is_not_worded_as_a_failure() {
    let mut st = test_state(60);
    all_live(&mut st);
    say_now(&mut st, "bluetooth", &peer());
    let off = br#"{"lastDiscovered":"2026-10-31T10:00:00.000Z","lastOffline":"2026-10-31T10:01:00.000Z","lastOnline":"2026-10-31T10:00:00.000Z"}"#;
    let dead = st.record_discovery(crate::discovery_bus::classify("APK.audio/Discovery/bluetooth/bluetooth:D2-cd", off).unwrap());
    assert_eq!(dead.len(), 1);
    assert_eq!(dead[0].kind, "bluetooth");
    assert!(dead[0].reason.starts_with("left:"), "{}", dead[0].reason);
    assert!(dead[0].label.contains("Headphones"));
    assert!(st.hardware.is_empty());
}

#[test]
fn a_hardware_thing_dies_with_its_plugin_and_returns_when_proven() {
    let mut st = test_state(60);
    all_live(&mut st);
    say_now(&mut st, "nic", &nic());
    say_now(&mut st, "bluetooth", &peer());
    agent_gone(&mut st, "nic");
    let dead = st.reap_dead();
    assert_eq!(dead.len(), 1, "only Plugin-NIC's things");
    assert!(dead[0].reason.contains("Plugin-NIC is not live"));
    assert_eq!(st.hardware.len(), 1);
    all_live(&mut st);
    say_now(&mut st, "nic", &nic());
    assert_eq!(graves(&st, "nic"), 0);
    assert_eq!(st.hardware_count("nic", "interfaces"), 1);
}

#[test]
fn a_record_that_drops_a_field_is_not_a_death() {
    let mut st = test_state(60);
    all_live(&mut st);
    let mut r = nic();
    r["extra"]["nicInterface"]["ipv4"] = "10.0.0.2/24".into();
    say_now(&mut st, "nic", &r);
    say_now(&mut st, "nic", &nic());
    assert_eq!(st.hardware.len(), 1, "a changed record changes the row, not the thing");
    assert!(st.hardware_json(now_secs())["nic"]["interfaces"][0].get("ipv4").is_none());
    assert!(st.reap_dead().is_empty());
}

// ── Usage ────────────────────────────────────────────────────────────────────

#[test]
fn serving_is_one_question_across_the_tables() {
    let mut st = test_state(60);
    all_live(&mut st);
    let now = now_secs();
    assert!(!st.serving("midi", now));
    say_now(&mut st, "midi", &midi_rec("Midi Through:Midi Through Port-0 14:0"));
    assert!(!st.serving("midi", now), "Midi Through is never a reason");
    say_now(&mut st, "ravenna", &ravenna_rec());
    assert!(st.serving("ravenna", now));
    assert!(st.serving_plugins(now).contains("ravenna"));
    assert!(!st.serving_plugins(now).contains("ping"), "nothing raises Plugin-PING on a sighting");
}
