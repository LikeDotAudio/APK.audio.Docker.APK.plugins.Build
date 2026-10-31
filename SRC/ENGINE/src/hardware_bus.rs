// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! This machine's network cards, Wi-Fi and Bluetooth, as the engine hears
//! them FROM THE BUS. Plugin-NIC, Plugin-WIFI and Plugin-BLUETOOTH own the
//! sockets (netlink, nl80211, HCI, BlueZ); the engine only reads what they said.
//!
//! Owns: which plugin branches make the Network / Wi-Fi / Bluetooth tabs, and
//! the parse of one leaf. Must not: open a radio or a netlink socket.
//!
//! ONE SHAPE FOR ALL THREE. Each plugin restates, unretained, one topic per
//! field of each thing it sees: `APK.audio/System/Protocols/<proto>/<class
//! path>/<key>/<field>`. A family below names a class path; the record is
//! keyed (proto, class, key) and `last_seen` is its liveness — nothing here is
//! believed once its plugin stops restating it (`HardwareEntry` + the TTL in
//! `hardware_json`). An empty payload clears that one field.
//!
//! THE FAMILIES ARE WIRE CONSTANTS, not a device list: the class paths each
//! plugin's README declares (PLUGIN.NIC, PLUGIN.WIFI, PLUGIN.BLUETOOTH).

/// (proto, class path under the proto, the name the status JSON gives it).
pub const FAMILIES: &[(&str, &str, &str)] = &[
    ("nic", "Device/Interface", "interfaces"),
    ("nic", "Device/Neighbor", "neighbors"),
    ("nic", "Device/Partner", "partners"),
    ("bluetooth", "Device", "controllers"),
    ("bluetooth", "Peer", "peers"),
    ("wifi", "Device", "radios"),
    ("wifi", "Network", "networks"),
];

/// One `<class>/#` filter per family.
pub static SUBSCRIPTIONS: std::sync::LazyLock<Vec<&'static str>> = std::sync::LazyLock::new(|| {
    FAMILIES
        .iter()
        .map(|(proto, class, _)| crate::bus_topics::leak(format!("{}/{class}/#", crate::bus_topics::protocol(proto))))
        .collect()
});

#[derive(Debug, Clone, PartialEq)]
pub struct HardwareLeaf {
    pub proto: &'static str,
    pub family: &'static str,
    pub key: String,
    pub field: String,
    pub value: String,
}

/// `Some` for exactly `<proto>/<class>/<key>/<field>` of a family; a deeper
/// or shallower topic is not a field of a thing.
pub fn classify(topic: &str, payload: &[u8]) -> Option<HardwareLeaf> {
    let rest = topic.strip_prefix(crate::bus_topics::PROTOCOLS.as_str())?;
    // Longest class first, so `bluetooth/Device` never takes `nic/Device/Interface`'s shape.
    for (proto, class, family) in FAMILIES {
        let Some(tail) = rest.strip_prefix(proto).and_then(|t| t.strip_prefix('/')).and_then(|t| t.strip_prefix(class)).and_then(|t| t.strip_prefix('/'))
        else {
            continue;
        };
        let parts: Vec<&str> = tail.split('/').collect();
        let [key, field] = parts.as_slice() else { continue };
        if key.is_empty() || field.is_empty() {
            continue;
        }
        return Some(HardwareLeaf {
            proto,
            family,
            key: key.to_string(),
            field: field.to_string(),
            value: String::from_utf8_lossy(payload).trim().to_string(),
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_of_each_family_is_read() {
        let l = classify("APK.audio/System/Protocols/nic/Device/Interface/34:5a:60:be:6f:e8/ipv4", b"44.44.44.168/16").unwrap();
        assert_eq!((l.proto, l.family, l.key.as_str(), l.field.as_str(), l.value.as_str()), ("nic", "interfaces", "34:5a:60:be:6f:e8", "ipv4", "44.44.44.168/16"));
        let l = classify("APK.audio/System/Protocols/bluetooth/Device/D2-ab/status", b"up").unwrap();
        assert_eq!((l.proto, l.family), ("bluetooth", "controllers"));
        let l = classify("APK.audio/System/Protocols/bluetooth/Peer/D2-cd/rssi", b"-61").unwrap();
        assert_eq!(l.family, "peers");
        let l = classify("APK.audio/System/Protocols/nic/Device/Neighbor/00:30:d3:05:70:7e/ips", b"[]").unwrap();
        assert_eq!(l.family, "neighbors");
    }

    #[test]
    fn other_shapes_and_other_plugins_are_not() {
        assert!(classify("APK.audio/System/Protocols/nic/incoming/state", b"listening").is_none());
        assert!(classify("APK.audio/System/Protocols/nic/Device/Interface/x", b"").is_none());
        assert!(classify("APK.audio/System/Protocols/nic/Device/Interface/x/y/z", b"").is_none());
        assert!(classify("APK.audio/System/Protocols/midi/Device/Input/Dev0/name", b"x").is_none());
        // `nic/Device/<other>` is not a bluetooth controller.
        assert!(classify("APK.audio/System/Protocols/nic/Device/Other/k/f", b"x").is_none());
    }

    #[test]
    fn an_empty_payload_is_a_cleared_field() {
        assert_eq!(classify("APK.audio/System/Protocols/bluetooth/Peer/k/name", b"").unwrap().value, "");
    }
}
