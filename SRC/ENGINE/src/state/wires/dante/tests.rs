// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.

use crate::dante::DanteMsg;
use crate::mdns::MdnsDiscovered;
use crate::ptp::PtpDiscovered;
use crate::state::now_secs;
use crate::state::test_support::*;

// ── DANTE, READ BACK OFF THE BUS ────────────────────────────────────────

/// ONE BOX, ONE ROW. Heard on mDNS and described by the controller, at the
/// same address: the roster must fold them, and the controller's name wins.
#[test]
fn test_dante_device_folds_into_the_roster_row_mdns_already_made() {
    let mut st = test_state(120);
    st.record_mdns(&MdnsDiscovered {
        service_type: "_netaudio-arc._sub._audinate._udp".to_string(),
        plugin_token: "dante".to_string(),
        device_name: "dante:192.168.1.40".to_string(),
        source_ip: "192.168.1.40".to_string(),
    });
    let out = st.record_dante(snapshot(true, false));
    assert!(out.evidence, "a live forward about an online device is evidence");
    assert_eq!(out.announce.as_ref().unwrap()["action"], "dante_device_found");

    let roster = st.roster(now_secs(), st.presence_ttl());
    assert_eq!(roster.len(), 1, "one address, one row: {roster:?}");
    let row = &roster[0];
    assert_eq!(row.address, "192.168.1.40");
    assert_eq!(row.name, "Stagebox");
    assert!(row.is_online);
    assert!(row.services.iter().any(|s| s.wire == "mdns"));
    let dante: Vec<_> = row.services.iter().filter(|s| s.wire == "dante").collect();
    assert_eq!(dante.len(), 3, "arc, cmc, chan");
    assert!(dante.iter().all(|s| s.plugin_token == "dante"));
    assert!(dante.iter().any(|s| s.kind == "_netaudio-arc._udp"));

    let c = st.get_counters();
    assert_eq!(c.dante_devices, 1);
    assert_eq!(c.dante_subscriptions, 2, "read off the snapshot until Routing is heard");
    assert!(st.events.iter().any(|e| e.category == "dante" && e.summary.contains("Stagebox")));
}

/// A departure a RUNNING controller reported is a death that erases the
/// device's tree and — being the last dante source — orphans the plugin.
#[test]
fn test_dante_departure_reported_live_dies_and_orphans_the_plugin() {
    let mut st = test_state(120);
    st.record_dante(snapshot(true, false));
    let out = st.record_dante(snapshot(false, false));
    assert!(!out.evidence);
    assert_eq!(out.announce.as_ref().unwrap()["action"], "dante_device_left");
    assert!(!st.service_has_live_source("dante"));

    let deaths = st.reap_dead();
    assert_eq!(deaths.len(), 1);
    let d = &deaths[0];
    assert_eq!(d.kind, "dante");
    assert_eq!(d.protocol, "dante");
    assert_eq!(d.ip, "192.168.1.40");
    assert!(d.reason.contains("reported it left"), "{}", d.reason);
    assert!(d.topics.contains(&"APK.audio/System/Protocols/dante/Device/Stagebox/snapshot".to_string()));
    assert!(d.topics.iter().any(|t| t.ends_with("/Device/Stagebox/Channel/Mic_1/last_online")));
    assert_eq!(d.orphaned_service.as_deref(), Some("dante"));
    assert!(st.dante_devices.is_empty());

    // Our own erasure echoes back as a zero-length snapshot: not a second death.
    let echo = st.record_dante(DanteMsg::Snapshot {
        segment: "Stagebox".to_string(), payload: None, retained: false,
    });
    assert!(echo.announce.is_none());
    assert!(st.reap_dead().is_empty());
}

/// A REPLAYED `online:false` is a ghost to clean up, not a controller
/// speaking — it dies and is erased, and orphans nothing.
#[test]
fn test_replayed_departure_is_erased_without_orphaning() {
    let mut st = test_state(120);
    st.record_dante(snapshot(false, true));
    let deaths = st.reap_dead();
    assert_eq!(deaths.len(), 1);
    assert!(deaths[0].reason.contains("no running controller"));
    assert!(deaths[0].orphaned_service.is_none());
}

/// Silence kills on the Dante TTL — but never orphans the plugin, which is
/// the cut that stops "relaunch → stale entries time out → execute →
/// relaunch" from going round.
#[test]
fn test_silent_dante_device_dies_on_its_ttl_and_orphans_nothing() {
    let mut st = test_state(60);
    assert_eq!(st.dante_ttl(), 180);
    st.record_dante(snapshot(true, false));
    age_dante(&mut st, 120);
    assert!(st.reap_dead().is_empty(), "past the presence TTL, inside the Dante TTL");
    assert_eq!(st.get_counters().dying_entries, 1, "but past half of it");

    age_dante(&mut st, 400);
    let deaths = st.reap_dead();
    assert_eq!(deaths.len(), 1);
    assert!(deaths[0].reason.contains("no Dante evidence"));
    assert!(deaths[0].orphaned_service.is_none(), "silence never executes the controller");
}

/// The box talks PTP whether or not the controller does: a PTP packet from
/// its address is evidence independent of the plugin, and keeps it alive.
#[test]
fn test_ptp_from_the_device_keeps_a_quiet_dante_device_alive() {
    let mut st = test_state(60);
    st.record_dante(snapshot(true, false));
    age_dante(&mut st, 400);
    st.record_ptp(&PtpDiscovered {
        clock_identity: "00-1d-c1-ff-fe-12-34-56".to_string(),
        domain: 0,
        message_type: "Sync".to_string(),
        version: 2,
        source_ip: "192.168.1.40".to_string(),
        port: 319,
        sequence_id: 1,
        raw: Vec::new(),
    });
    assert!(st.reap_dead().is_empty());
    assert_eq!(st.dante_devices.len(), 1);
    let v = st.dante_json(now_secs());
    assert_eq!(v["devices"][0]["alive"], true);
}

/// A running controller with devices under control keeps Plugin-DANTE
/// from being executed when the engine's own mDNS sniffer loses the box.
#[test]
fn test_live_dante_device_vetoes_orphaning_by_mdns_death() {
    let mut st = test_state(60);
    st.record_mdns(&MdnsDiscovered {
        service_type: "_audinate._udp".to_string(),
        plugin_token: "dante".to_string(),
        device_name: "Other-Box".to_string(),
        source_ip: "192.168.1.99".to_string(),
    });
    for e in st.mdns_services.values_mut() {
        e.last_seen = now_secs() - 300;
    }
    st.record_dante(snapshot(true, false));
    let deaths = st.reap_dead();
    assert_eq!(deaths.len(), 1);
    assert_eq!(deaths[0].kind, "mdns");
    assert!(deaths[0].orphaned_service.is_none(), "the controller still has a live device");
}

/// A broker replay may create an entry but never refreshes one.
#[test]
fn test_a_replay_is_not_evidence() {
    let mut st = test_state(120);
    let first = st.record_dante(snapshot(true, true));
    assert!(!first.evidence, "a replay proves nothing about now");
    assert_eq!(st.dante_devices.len(), 1, "but it does put the device on the page");
    age_dante(&mut st, 100);
    let before = st.dante_devices["Stagebox"].last_seen;
    st.record_dante(snapshot(true, true));
    assert_eq!(st.dante_devices["Stagebox"].last_seen, before, "replay did not refresh");
    st.record_dante(snapshot(true, false));
    assert!(st.dante_devices["Stagebox"].last_seen > before, "a live forward did");
    // Retained events are stale leftovers and are ignored entirely.
    let ev = serde_json::json!({"kind": "device_updated", "device": "Stagebox", "ts": 1});
    assert!(!st.record_dante(DanteMsg::Event { event: ev, retained: true }).evidence);
    assert!(st.dante_events.is_empty());
}

/// THE FLOW TREE: published on change only, erased when a flow goes, and
/// a death erases a device's flows with the rest of its topics — once.
#[test]
fn test_dante_flow_topics_diff_and_erase() {
    let mut st = test_state(120);
    st.record_dante(DanteMsg::Snapshot {
        segment: "Desk".to_string(),
        payload: Some(crate::dante::tests::desk_json()),
        retained: false,
    });
    let first = st.dante_flow_publications();
    let topics: Vec<&str> = first.iter().map(|(t, _)| t.as_str()).collect();
    assert!(topics.contains(&"APK.audio/Discovery/dante/_flow/Desk/tx-3"));
    assert!(topics.contains(&"APK.audio/Discovery/dante/_flow/Desk/rx-from-Laptop"));
    assert!(topics.contains(&*crate::dante::FLOWS_SUMMARY_TOPIC));
    assert_eq!(first.len(), 4 + 1, "four flows and the summary");
    let tx: serde_json::Value = serde_json::from_slice(
        &first.iter().find(|(t, _)| t.ends_with("/Desk/tx-3")).unwrap().1,
    )
    .unwrap();
    assert_eq!(tx["channels"][0]["name"], "Main R");
    assert_eq!(tx["origin"], "reported");
    let summary: serde_json::Value = serde_json::from_slice(&first.last().unwrap().1).unwrap();
    assert_eq!(summary.as_array().unwrap().len(), 4);
    assert!(summary[0].get("channels").is_none(), "the summary counts channels, it does not nest them");

    // Nothing changed: nothing to publish.
    st.record_dante(DanteMsg::Snapshot {
        segment: "Desk".to_string(),
        payload: Some(crate::dante::tests::desk_json()),
        retained: false,
    });
    assert!(st.dante_flow_publications().is_empty(), "only on change");

    // A matrix naming a receiver of Desk's tx changes exactly the tx flow.
    let routes = crate::dante::parse_routes(&serde_json::json!([
        {"rx_device": "Amp", "rx_channel": 1, "rx_channel_name": "In",
         "tx_device": "Desk", "tx_channel_name": "Main L", "status": "connected_multicast"}
    ]))
    .unwrap();
    st.record_dante(DanteMsg::Routing { routes: Some(routes), retained: false });
    let changed = st.dante_flow_publications();
    assert!(changed.iter().any(|(t, p)| t.ends_with("/Desk/tx-3")
        && String::from_utf8_lossy(p).contains("In@Amp")));
    assert!(!changed.iter().any(|(t, _)| t.ends_with("/Desk/rx-1")), "untouched flows stay quiet");

    // A flow disappears from the snapshot: erased (zero-length), once.
    let mut v = crate::dante::tests::desk_json();
    v["flows"].as_array_mut().unwrap().remove(0);
    st.record_dante(DanteMsg::Snapshot { segment: "Desk".to_string(), payload: Some(v), retained: false });
    let gone = st.dante_flow_publications();
    assert!(gone.iter().any(|(t, p)| t.ends_with("/Desk/tx-3") && p.is_empty()));
    assert!(!st.dante_flow_publications().iter().any(|(t, _)| t.ends_with("/Desk/tx-3")));

    let c = st.get_counters();
    assert_eq!(c.dante_flows, 3);
    assert_eq!(c.dante_flow_channels, 2, "rx-1's one channel and the inferred Laptop one");
    let api = st.dante_json(now_secs());
    assert_eq!(api["flows"].as_array().unwrap().len(), 3);
    assert_eq!(api["devices"][0]["flow_count"], 3);
    assert_eq!(api["devices"][0]["inferred_flow_count"], 1);
}

#[test]
fn test_dante_death_erases_flow_topics() {
    let mut st = test_state(120);
    st.record_dante(snapshot(true, false));
    let pubs = st.dante_flow_publications();
    assert!(pubs.iter().any(|(t, _)| t == "APK.audio/Discovery/dante/_flow/Stagebox/rx-from-Desk"));

    st.record_dante(snapshot(false, false));
    st.dante_flow_publications();
    let deaths = st.reap_dead();
    assert_eq!(deaths.len(), 1);
    assert!(
        deaths[0].topics.contains(&"APK.audio/Discovery/dante/_flow/Stagebox/rx-from-Desk".to_string()),
        "the death erases the flow exactly like the device's other topics"
    );
    // Already erased by the death: the diff only has the summary left to say.
    let after = st.dante_flow_publications();
    assert_eq!(after.len(), 1, "{after:?}");
    assert_eq!(after[0].0, *crate::dante::FLOWS_SUMMARY_TOPIC);
    assert_eq!(after[0].1, b"[]".to_vec());
    assert_eq!(st.get_counters().dante_flows, 0);
}

/// Routing prefers the controller's whole matrix once it has been heard;
/// events refresh the device they name and log what is news.
#[test]
fn test_dante_routing_and_events() {
    let mut st = test_state(120);
    st.record_dante(snapshot(true, false));
    assert_eq!(st.dante_json(now_secs())["routing_source"], "device_snapshots");

    let routes = crate::dante::parse_routes(&serde_json::json!([
        {"rx_device": "Stagebox", "rx_channel": 1, "rx_channel_name": "Out L",
         "tx_device": "Desk", "tx_channel_name": "Main L", "status": "connected_multicast"},
        {"rx_device": "Stagebox", "rx_channel": 2, "rx_channel_name": "Out R",
         "tx_device": "", "tx_channel_name": "", "status": "none"},
    ]))
    .unwrap();
    age_dante(&mut st, 100);
    let out = st.record_dante(DanteMsg::Routing { routes: Some(routes), retained: false });
    assert!(out.evidence);
    assert!(now_secs() - st.dante_devices["Stagebox"].last_seen < 5, "a named receiver was refreshed");
    let v = st.dante_json(now_secs());
    assert_eq!(v["routing_source"], "routing_topic");
    assert_eq!(v["summary"]["total"], 1, "an empty rx channel is not a subscription");
    assert_eq!(st.get_counters().dante_subscriptions, 1);
    assert!(st.events.iter().any(|e| e.summary.starts_with("Dante routing: 1 subscription")));

    let ev = serde_json::json!({"kind": "subscription_changed", "device": "Stagebox", "ts": 1});
    assert!(st.record_dante(DanteMsg::Event { event: ev, retained: false }).evidence);
    assert_eq!(st.dante_events.len(), 1);
    assert!(st.events.iter().any(|e| e.summary == "Dante subscription_changed on 'Stagebox'"));
    let meter = serde_json::json!({"kind": "metering", "device": "Stagebox"});
    let logged = st.events.len();
    st.record_dante(DanteMsg::Event { event: meter, retained: false });
    assert_eq!(st.events.len(), logged, "metering is evidence, not news");

    // Status carries it all.
    let snap = st.status_snapshot_json();
    assert_eq!(snap["engine"]["stats"]["dante_devices"], 1);
    assert_eq!(snap["dante"]["devices"][0]["name"], "Stagebox");
}

/// DANTE ADDRESS FOLLOWS THE LIVE SOURCE, not the head of the list.
#[test]
fn test_dante_address_follows_the_live_source() {
    let mut st = state_with_arp(&[]);
    st.record_dante(metro16_snapshot(&["44.44.44.152", "44.44.44.164"]));
    let e = st.dante_devices.values().next().unwrap().clone();
    assert_eq!(
        st.dante_current_address(&e, now_secs()),
        Some(("44.44.44.152".to_string(), false)),
        "with nothing heard, the list is only a last-known hint"
    );
    dante_mdns(&mut st, "44.44.44.164", 1);
    assert_eq!(st.dante_current_address(&e, now_secs()), Some(("44.44.44.164".to_string(), true)));
    let json = st.dante_json(now_secs());
    assert_eq!(json["devices"][0]["address"], "44.44.44.164");
    assert_eq!(json["devices"][0]["address_current"], true);
    // ARP naming the MAC settles it outright.
    st.observe_arp([("44.44.44.170".to_string(), DANTE_MAC.to_string())].into(), now_secs());
    assert_eq!(st.dante_current_address(&e, now_secs()), Some(("44.44.44.170".to_string(), true)));
}
