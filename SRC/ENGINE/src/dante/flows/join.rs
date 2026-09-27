// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Filling TX destinations from the whole routing matrix.

use super::links::{destination_link, is_live_route};
use super::model::DanteFlowEntry;
use crate::dante::DanteRoute;

/// Fill every TX flow channel's `destinations` from the routing matrix:
/// each live route whose tx side is this device and this channel's name
/// (Dante subscribes by NAME, compared as Dante does, ignoring ASCII case).
pub fn join_destinations(flows: &mut [DanteFlowEntry], routing: &[DanteRoute]) {
    for f in flows.iter_mut().filter(|f| f.direction == "tx") {
        for ch in &mut f.channels {
            ch.destinations = routing
                .iter()
                .filter(|r| {
                    is_live_route(r)
                        && r.tx_device.eq_ignore_ascii_case(&f.device)
                        && r.tx_channel_name.eq_ignore_ascii_case(&ch.name)
                })
                .map(destination_link)
                .collect();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dante::tests::desk_json;
    use crate::dante::{parse_routes, DanteDeviceEntry};
    use serde_json::json;

    #[test]
    fn tx_destinations_join_from_the_matrix() {
        let mut e = DanteDeviceEntry::from_snapshot("Desk", &desk_json(), 1);
        let routing = parse_routes(&json!([
            {"rx_device": "Amp Rack", "rx_channel": 1, "rx_channel_name": "In A",
             "tx_device": "Desk", "tx_channel_name": "main l", "status": "connected_multicast"},
            {"rx_device": "Amp Rack", "rx_channel": 2, "rx_channel_name": "",
             "tx_device": "Desk", "tx_channel_name": "Main R", "status": "in_progress"},
            {"rx_device": "Monitor", "rx_channel": 4, "rx_channel_name": "L",
             "tx_device": "Desk", "tx_channel_name": "Main L", "status": "connected_unicast"},
            {"rx_device": "Other", "rx_channel": 1, "rx_channel_name": "x",
             "tx_device": "Laptop", "tx_channel_name": "Main L", "status": "connected_unicast"}
        ]))
        .unwrap();
        join_destinations(&mut e.flows, &routing);
        let tx = &e.flows[0];
        let dests = |slot: usize| -> Vec<String> { tx.channels[slot].destinations.iter().map(|d| d.endpoint.clone()).collect() };
        assert_eq!(dests(0), vec!["Ch2@Amp Rack"], "Main R: an unnamed rx channel reads as Ch{{n}}");
        assert_eq!(dests(1), vec!["In A@Amp Rack", "L@Monitor"], "Main L, matched ignoring case; not Laptop's");
        assert!(dests(2).is_empty());
        assert_eq!(tx.channels[0].destinations[0].category, "in_progress");
        // RX flows are not touched by the join.
        assert!(e.flows[1].channels[0].destinations.is_empty());
    }
}
