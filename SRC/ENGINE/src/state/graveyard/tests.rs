// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.

use crate::mdns::MdnsDiscovered;
use crate::scanner::DiscoveredDevice;
use crate::state::now_secs;
use crate::state::test_support::*;

#[test]
fn test_fresh_entries_survive_the_reaper() {
    let mut state = test_state(120);
    state.record_mdns(&MdnsDiscovered {
        service_type: "_audinate._udp".to_string(),
        plugin_token: "dante".to_string(),
        device_name: "Mixer-01".to_string(),
        source_ip: "192.168.1.21".to_string(),
    });
    assert!(state.reap_dead().is_empty(), "just-seen entries are not dead");
    assert_eq!(state.mdns_services.len(), 1);
    assert_eq!(state.deaths_total, 0);
}

#[test]
fn test_silent_mdns_service_dies_and_orphans_its_plugin() {
    let mut state = test_state(60);
    state.record_mdns(&MdnsDiscovered {
        service_type: "_audinate._udp".to_string(),
        plugin_token: "dante".to_string(),
        device_name: "Mixer-01".to_string(),
        source_ip: "192.168.1.21".to_string(),
    });
    // Drag its last sighting back past the TTL: the box was switched off.
    for e in state.mdns_services.values_mut() {
        e.last_seen = now_secs() - 300;
    }

    let deaths = state.reap_dead();
    assert_eq!(deaths.len(), 1);
    let d = &deaths[0];
    assert_eq!(d.kind, "mdns");
    assert_eq!(d.protocol, "dante");
    assert!(d.silent_secs >= 300);
    assert_eq!(
        d.topics,
        vec!["APK.audio/Discovery/dante/Mixer-01".to_string()],
        "the retained presence topic is named for erasure"
    );
    assert_eq!(
        d.orphaned_service.as_deref(),
        Some("dante"),
        "it was the last dante source, so Plugin-DANTE is serving nothing"
    );

    assert!(state.mdns_services.is_empty(), "no ghosts left in the map");
    assert_eq!(state.deaths_total, 1);
    assert_eq!(state.deaths.len(), 1);
    assert!(state.events.iter().any(|e| e.category == "death"));
}

#[test]
fn test_plugin_is_only_orphaned_when_its_last_source_goes() {
    let mut state = test_state(60);
    for name in ["Mixer-01", "Mixer-02"] {
        state.record_mdns(&MdnsDiscovered {
            service_type: "_audinate._udp".to_string(),
            plugin_token: "dante".to_string(),
            device_name: name.to_string(),
            source_ip: "192.168.1.21".to_string(),
        });
    }
    // Only the first one goes quiet.
    for (k, e) in state.mdns_services.iter_mut() {
        if k.contains("Mixer-01") {
            e.last_seen = now_secs() - 300;
        }
    }

    let deaths = state.reap_dead();
    assert_eq!(deaths.len(), 1);
    assert!(
        deaths[0].orphaned_service.is_none(),
        "Mixer-02 is still announcing, so Plugin-DANTE stays up"
    );
    assert_eq!(state.mdns_services.len(), 1);
}

#[test]
fn test_device_gets_a_longer_rope_than_a_passive_announcement() {
    // TTL 60s, circler every 30s — a probed device is given 4 sweeps (120s).
    let mut state = test_state(60);
    assert_eq!(state.presence_ttl(), 60);
    assert_eq!(state.device_ttl(), 120);

    let mut dev = DiscoveredDevice {
        id: "scope-1".to_string(),
        ip: "192.168.1.50".to_string(),
        port: 5025,
        protocol: "visa".to_string(),
        family: "Scope".to_string(),
        make: "Keysight".to_string(),
        model: "DSO-X".to_string(),
        serial: "MY123".to_string(),
        firmware: "1.0".to_string(),
        raw_idn: "IDN".to_string(),
        resource: "TCPIP0::192.168.1.50::5025::SOCKET".to_string(),
        status: "identified".to_string(),
        is_online: false,
        first_seen: 0,
        last_seen: now_secs() - 90,
        ..Default::default()
    };
    state.record_device(dev.clone());
    assert!(
        state.reap_dead().is_empty(),
        "90s of silence is past the passive TTL but inside the device TTL"
    );

    dev.last_seen = now_secs() - 200;
    state.record_device(dev);
    let deaths = state.reap_dead();
    assert_eq!(deaths.len(), 1);
    let d = &deaths[0];
    assert_eq!(d.kind, "device");
    assert!(d.orphaned_service.is_none(), "devices own no plugin container");
    // ONE presence topic, named by the D2 contract — serial wins, so the
    // id is the serial and not this engine's `{model}-{serial}` spelling.
    // Two spellings here is the duplicate-34401A bug seen from the erase
    // side: it would leave the real row behind while clearing invented ones.
    assert_eq!(
        d.topics.iter().filter(|t| t.starts_with("APK.audio/Discovery/")).count(),
        1,
        "a device owns exactly one presence topic: {:?}",
        d.topics
    );
    assert!(
        d.topics.contains(&"APK.audio/Discovery/visa/visa:MY123".to_string()),
        "erases the D2 topic the sighting wrote: {:?}",
        d.topics
    );
    assert!(
        !d.topics.iter().any(|t| t.starts_with("APK.audio/System/Protocols/visa/Device/")),
        "the VISA device tree is the hunter's to wipe, not this engine's: {:?}",
        d.topics
    );
    assert!(state.devices.is_empty());
}
