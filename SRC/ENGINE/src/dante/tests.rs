// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Snapshot fixtures shared by the Dante tests here and by `state.rs`'s.

use serde_json::{json, Value};

/// A `model::Device` as `serde_json` writes it, with the fields the
/// controller fills after a full interrogation.
pub(crate) fn stagebox_json(online: bool) -> Value {
    json!({
        "name": "Stagebox",
        "default_name": "AVIO-1234",
        "manufacturer": "Audinate",
        "model": "AVIO USB",
        "model_id": "DAI2",
        "software_version": "4.2.1",
        "firmware_version": "1.0.3",
        "mac": "00:1d:c1:12:34:56",
        "vendor": "Audinate Pty Ltd",
        "endpoints": {
            "addresses": ["fe80::1", "192.168.1.40"],
            "hostname": "Stagebox.local",
            "arc_port": 4440, "cmc_port": 8800, "dbc_port": null,
            "services": ["arc", "cmc", "chan"]
        },
        "settings": {"sample_rate": 48000, "pull_up": null, "encoding": 24,
                     "latency_us": 1000, "aes67_enabled": false, "locked": null},
        "clock": {"role": "leader", "preferred_leader": true, "locked": true,
                  "leader_id": "00:1d:c1:ff:fe:12:34:56", "domain": 0, "source": null},
        "tx_count": 2, "rx_count": 2,
        "tx": {"1": {"number": 1, "name": "Mic 1", "default_name": null, "sample_rate": 48000,
                     "encoding": 24, "status": null, "signal": true, "level_dbfs": null},
               "2": {"number": 2, "name": "Mic 2", "default_name": null, "sample_rate": null,
                     "encoding": null, "status": null, "signal": null, "level_dbfs": null}},
        "rx": {"1": {"number": 1, "name": "Out L", "default_name": null, "sample_rate": null,
                     "encoding": null, "status": "connected_unicast", "signal": null, "level_dbfs": null},
               "2": {"number": 2, "name": "Out R", "default_name": null, "sample_rate": null,
                     "encoding": null, "status": {"failed": 12}, "signal": null, "level_dbfs": null}},
        "subscriptions": [
            {"rx_device": "Stagebox", "rx_channel": 2, "rx_channel_name": "Out R",
             "tx_device": "Desk", "tx_channel_name": "Main R", "status": {"failed": 12}},
            {"rx_device": "Stagebox", "rx_channel": 1, "rx_channel_name": "Out L",
             "tx_device": "Desk", "tx_channel_name": "Main L", "status": "connected_unicast"}
        ],
        "flows": [],
        "txt": {},
        "online": online,
        "first_seen": 1000, "last_seen": 2000, "last_interrogated": 1990,
        "last_error": null
    })
}

/// A device that lists its flows the old way: a TX multicast flow and a
/// unicast RX flow WITH its channels, and a modern-style RX flow without.
pub(crate) fn desk_json() -> Value {
    json!({
        "name": "Desk",
        "tx": {"1": {"number": 1, "name": "Main L"}, "2": {"number": 2, "name": "Main R"},
               "3": {"number": 3, "name": ""}},
        "rx": {"1": {"number": 1, "name": "Talkback", "status": "connected_unicast"},
               "2": {"number": 2, "name": "Return", "status": "unresolved"},
               "5": {"number": 5, "name": "Spare"}},
        "subscriptions": [
            {"rx_device": "Desk", "rx_channel": 1, "rx_channel_name": "Talkback",
             "tx_device": "Stagebox", "tx_channel_name": "Mic 1", "status": "connected_unicast"},
            {"rx_device": "Desk", "rx_channel": 2, "rx_channel_name": "Return",
             "tx_device": "Laptop", "tx_channel_name": "Out 1", "status": "unresolved"},
            {"rx_device": "Desk", "rx_channel": 5, "rx_channel_name": "Spare",
             "tx_device": "", "tx_channel_name": "", "status": "none"}
        ],
        "flows": [
            {"id": 3, "direction": "tx", "multicast": true, "address": "239.255.1.3", "port": 4321,
             "channels": [2, 1, 3], "sample_rate": 48000, "encoding": 24, "latency_us": 1000, "peer": null},
            {"id": 1, "direction": "rx", "multicast": false, "address": "192.168.1.50", "port": 14336,
             "channels": [1], "sample_rate": 48000, "encoding": 24, "latency_us": 2000, "peer": "Stagebox"},
            {"id": 2, "direction": "rx", "multicast": false, "address": null, "port": null,
             "channels": [], "sample_rate": null, "encoding": null, "latency_us": null, "peer": "Laptop"},
            {"direction": "tx", "channels": [1]},
            {"id": 9, "direction": "sideways", "channels": []}
        ]
    })
}
