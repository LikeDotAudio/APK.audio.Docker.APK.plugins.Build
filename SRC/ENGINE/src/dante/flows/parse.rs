// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Deriving one device's flows: the reported ones, then one inferred RX flow
//! per transmitter.

use serde_json::Value;

use super::links::{channel_name, is_live_route, source_link};
use super::model::{DanteFlowChannel, DanteFlowEntry, ORIGIN_INFERRED, ORIGIN_REPORTED};
use crate::dante::json::{opt_num, s};
use crate::dante::{DanteChannelEntry, DanteRoute};

/// Every flow on one device: its `flows` array, read tolerantly (a flow with
/// no id or no recognisable direction is skipped — it could not be filed), then
/// one inferred RX flow per transmitter for every live subscription whose rx
/// channel no reported RX flow carries.
pub fn parse_flows(
    device: &str,
    segment: &str,
    v: &Value,
    tx: &[DanteChannelEntry],
    rx: &[DanteChannelEntry],
    routes: &[DanteRoute],
) -> Vec<DanteFlowEntry> {
    let mut out: Vec<DanteFlowEntry> = Vec::new();
    for f in v.get("flows").and_then(Value::as_array).into_iter().flatten() {
        let Some(id) = opt_num::<u16>(f, "id") else { continue };
        let direction = s(f, "direction").to_ascii_lowercase();
        if direction != "tx" && direction != "rx" {
            continue;
        }
        let key = format!("{device}:{direction}:{id}");
        // Two flows with one id and direction would share a topic; the first wins.
        if out.iter().any(|e| e.key == key) {
            continue;
        }
        let numbers: Vec<u16> = f
            .get("channels")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_u64).filter_map(|n| u16::try_from(n).ok()).collect())
            .unwrap_or_default();
        let channels: Vec<DanteFlowChannel> = numbers
            .iter()
            .enumerate()
            .map(|(i, &number)| {
                let is_tx = direction == "tx";
                DanteFlowChannel {
                    slot: u16::try_from(i + 1).unwrap_or(u16::MAX),
                    number,
                    name: channel_name(if is_tx { tx } else { rx }, number),
                    source: if is_tx {
                        None
                    } else {
                        routes.iter().find(|r| r.rx_channel == number && is_live_route(r)).map(source_link)
                    },
                    destinations: Vec::new(),
                }
            })
            .collect();
        let peer = Some(s(f, "peer")).filter(|p| !p.is_empty());
        out.push(DanteFlowEntry {
            key,
            device: device.to_string(),
            device_segment: segment.to_string(),
            direction,
            id: Some(id),
            origin: ORIGIN_REPORTED.to_string(),
            multicast: f.get("multicast").and_then(Value::as_bool),
            address: Some(s(f, "address")).filter(|a| !a.is_empty()),
            port: opt_num(f, "port"),
            sample_rate: opt_num(f, "sample_rate"),
            encoding: opt_num(f, "encoding"),
            latency_us: opt_num(f, "latency_us"),
            peer,
            channel_count: channels.len(),
            channels,
        });
    }

    // Receive channels some reported RX flow already accounts for.
    let covered: Vec<u16> = out
        .iter()
        .filter(|f| f.direction == "rx")
        .flat_map(|f| f.channels.iter().map(|c| c.number))
        .collect();
    let mut by_peer: std::collections::BTreeMap<&str, Vec<&DanteRoute>> = std::collections::BTreeMap::new();
    for r in routes.iter().filter(|r| is_live_route(r) && !covered.contains(&r.rx_channel)) {
        by_peer.entry(r.tx_device.as_str()).or_default().push(r);
    }
    for (peer, mut subs) in by_peer {
        subs.sort_by_key(|r| r.rx_channel);
        subs.dedup_by_key(|r| r.rx_channel);
        let channels: Vec<DanteFlowChannel> = subs
            .iter()
            .enumerate()
            .map(|(i, r)| DanteFlowChannel {
                slot: u16::try_from(i + 1).unwrap_or(u16::MAX),
                number: r.rx_channel,
                // The device's own map first, then the name the route carries.
                name: rx
                    .iter()
                    .find(|c| c.number == r.rx_channel && !c.name.is_empty())
                    .map(|c| c.name.clone())
                    .or_else(|| Some(r.rx_channel_name.clone()).filter(|n| !n.is_empty()))
                    .unwrap_or_else(|| format!("Ch{}", r.rx_channel)),
                source: Some(source_link(r)),
                destinations: Vec::new(),
            })
            .collect();
        out.push(DanteFlowEntry {
            key: format!("{device}:rx-from:{peer}"),
            device: device.to_string(),
            device_segment: segment.to_string(),
            direction: "rx".to_string(),
            id: None,
            origin: ORIGIN_INFERRED.to_string(),
            multicast: None,
            address: None,
            port: None,
            sample_rate: None,
            encoding: None,
            latency_us: None,
            peer: Some(peer.to_string()),
            channel_count: channels.len(),
            channels,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dante::tests::desk_json;
    use crate::dante::DanteDeviceEntry;
    use serde_json::json;

    #[test]
    fn flows_parse_with_names_slots_and_sources() {
        let e = DanteDeviceEntry::from_snapshot("Desk", &desk_json(), 1);
        let keys: Vec<&str> = e.flows.iter().map(|f| f.key.as_str()).collect();
        // The id-less and sideways flows could not be filed and are skipped;
        // the Laptop subscription is on no reported flow's channels, so it is
        // inferred — alongside the reported (empty) RX flow 2, not instead of it.
        assert_eq!(keys, vec!["Desk:tx:3", "Desk:rx:1", "Desk:rx:2", "Desk:rx-from:Laptop"]);

        let tx = &e.flows[0];
        assert_eq!(tx.origin, ORIGIN_REPORTED);
        assert_eq!((tx.multicast, tx.address.as_deref(), tx.port), (Some(true), Some("239.255.1.3"), Some(4321)));
        assert_eq!((tx.sample_rate, tx.encoding, tx.latency_us), (Some(48000), Some(24), Some(1000)));
        // Slot order is the flow's, names come from the tx map, `Ch{n}` when blank.
        let chans: Vec<(u16, u16, &str)> = tx.channels.iter().map(|c| (c.slot, c.number, c.name.as_str())).collect();
        assert_eq!(chans, vec![(1, 2, "Main R"), (2, 1, "Main L"), (3, 3, "Ch3")]);
        assert_eq!(tx.channel_count, 3);
        assert_eq!(tx.topic(), "APK.audio/Discovery/dante/_flow/Desk/tx-3");

        let rx = &e.flows[1];
        assert_eq!(rx.peer.as_deref(), Some("Stagebox"));
        assert_eq!(rx.channels[0].name, "Talkback");
        let src = rx.channels[0].source.as_ref().expect("rx channel 1 has a source");
        assert_eq!(src.endpoint, "Mic 1@Stagebox");
        assert_eq!(src.category, "connected");
        assert_eq!(rx.topic(), "APK.audio/Discovery/dante/_flow/Desk/rx-1");

        assert!(e.flows[2].channels.is_empty(), "a reported empty RX flow is kept as the device said it");

        let inf = &e.flows[3];
        assert_eq!(inf.origin, ORIGIN_INFERRED);
        assert_eq!((inf.id, inf.multicast, inf.peer.as_deref()), (None, None, Some("Laptop")));
        assert_eq!(inf.channels.len(), 1, "the empty (`none`) rx channel 5 is not a subscription");
        assert_eq!(inf.channels[0].name, "Return");
        assert_eq!(inf.channels[0].source.as_ref().map(|l| l.status.as_str()), Some("unresolved"));
        assert_eq!(inf.topic(), "APK.audio/Discovery/dante/_flow/Desk/rx-from-Laptop");
    }

    #[test]
    fn empty_channel_rx_flows_are_inferred_per_transmitter() {
        // Modern: RX flows listed, channels empty; subscriptions to two peers.
        let v = json!({
            "name": "Amp Rack",
            "rx": {"1": {"number": 1, "name": "In A"}},
            "subscriptions": [
                {"rx_device": "Amp Rack", "rx_channel": 2, "rx_channel_name": "In B",
                 "tx_device": "Desk", "tx_channel_name": "Main R", "status": "connected_multicast"},
                {"rx_device": "Amp Rack", "rx_channel": 1, "rx_channel_name": "In A",
                 "tx_device": "Desk", "tx_channel_name": "Main L", "status": "connected_multicast"},
                {"rx_device": "Amp Rack", "rx_channel": 3, "rx_channel_name": "",
                 "tx_device": "Stagebox", "tx_channel_name": "Mic 1", "status": {"failed": 12}}
            ],
            "flows": [{"id": 1, "direction": "rx", "channels": []}]
        });
        let e = DanteDeviceEntry::from_snapshot("Amp_Rack", &v, 1);
        let inferred: Vec<&DanteFlowEntry> = e.flows.iter().filter(|f| f.origin == ORIGIN_INFERRED).collect();
        assert_eq!(inferred.len(), 2, "one per transmitter");
        let desk = inferred.iter().find(|f| f.peer.as_deref() == Some("Desk")).unwrap();
        let slots: Vec<(u16, u16, &str)> = desk.channels.iter().map(|c| (c.slot, c.number, c.name.as_str())).collect();
        assert_eq!(slots, vec![(1, 1, "In A"), (2, 2, "In B")], "sorted by rx channel; name from map, else route");
        let sb = inferred.iter().find(|f| f.peer.as_deref() == Some("Stagebox")).unwrap();
        assert_eq!(sb.channels[0].name, "Ch3", "no name anywhere");
        assert_eq!(sb.channels[0].source.as_ref().unwrap().status, "failed(12)");
        assert_eq!(sb.topic(), "APK.audio/Discovery/dante/_flow/Amp_Rack/rx-from-Stagebox");
        // No flows key at all, and no subscriptions: nothing, and no panic.
        assert!(DanteDeviceEntry::from_snapshot("X", &json!({"flows": "garbage"}), 1).flows.is_empty());
    }
}
