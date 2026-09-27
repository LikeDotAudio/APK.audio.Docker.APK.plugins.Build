// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The Dante routing view, the flow view and the flow-topic diff.

use std::collections::BTreeMap;

use crate::dante::{self, DanteRoute};
use crate::state::DiscoveryState;

impl DiscoveryState {
    /// The routing matrix: the controller's `Routing` topic when it has been
    /// heard, else every device snapshot's own receive routes.
    pub fn dante_routing_view(&self) -> Vec<DanteRoute> {
        if self.dante_routing_at.is_some() {
            return self.dante_routing.clone();
        }
        let mut routes: Vec<DanteRoute> =
            self.dante_devices.values().flat_map(|d| d.routes.iter().cloned()).collect();
        routes.sort_by(|a, b| a.rx_device.cmp(&b.rx_device).then(a.rx_channel.cmp(&b.rx_channel)));
        routes
    }

    /// Every Dante flow, reported and inferred, with the TX side's receivers
    /// joined from the routing matrix. Derived on demand from the device
    /// entries — never stored, so it cannot drift from them.
    pub fn dante_flows_view(&self) -> Vec<dante::DanteFlowEntry> {
        let routing = self.dante_routing_view();
        let mut flows: Vec<dante::DanteFlowEntry> =
            self.dante_devices.values().flat_map(|d| d.flows.iter().cloned()).collect();
        dante::join_destinations(&mut flows, &routing);
        flows.sort_by(|a, b| {
            a.device
                .to_lowercase()
                .cmp(&b.device.to_lowercase())
                .then(a.direction.cmp(&b.direction))
                .then(a.origin.cmp(&b.origin))
                .then(a.id.cmp(&b.id))
                .then(a.peer.cmp(&b.peer))
        });
        flows
    }

    /// The flow topics to publish now: `(topic, payload)`, an EMPTY payload
    /// being the retained erase. Diffs the current view against what was last
    /// published and records the new state, so calling it after every Dante
    /// message and every reap publishes only what changed. A flow whose
    /// device died was already erased by the death (it is in `owned_topics`)
    /// and was forgotten there, so it is not erased twice.
    pub fn dante_flow_publications(&mut self) -> Vec<(String, Vec<u8>)> {
        let flows = self.dante_flows_view();
        let mut out: Vec<(String, Vec<u8>)> = Vec::new();
        let mut want: BTreeMap<String, String> = BTreeMap::new();
        for f in &flows {
            want.insert(f.topic(), serde_json::to_string(f).unwrap_or_default());
        }
        for topic in self.dante_published_flows.keys() {
            if !want.contains_key(topic) {
                out.push((topic.clone(), Vec::new()));
            }
        }
        for (topic, payload) in &want {
            if self.dante_published_flows.get(topic) != Some(payload) {
                out.push((topic.clone(), payload.clone().into_bytes()));
            }
        }
        self.dante_published_flows = want;

        let summary = serde_json::Value::Array(flows.iter().map(|f| f.summary_json()).collect()).to_string();
        if self.dante_published_flow_summary.as_deref() != Some(summary.as_str()) {
            out.push((dante::FLOWS_SUMMARY_TOPIC.to_string(), summary.clone().into_bytes()));
            self.dante_published_flow_summary = Some(summary);
        }
        out
    }
}
