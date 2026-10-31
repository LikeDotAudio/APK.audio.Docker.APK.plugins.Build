// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The `/api/dante` JSON.

use crate::dante::{self, DanteDeviceEntry};
use crate::state::DiscoveryState;

impl DiscoveryState {
    /// `/api/dante` and the `dante` key of `/api/status`.
    pub fn dante_json(&self, now: u64) -> serde_json::Value {
        let ttl = self.dante_ttl();
        let mut list: Vec<&DanteDeviceEntry> = self.dante_devices.values().collect();
        list.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        let flows = self.dante_flows_view();
        let devices: Vec<serde_json::Value> = list
            .iter()
            .map(|e| {
                let fresh = self.dante_freshness(e);
                let mut v = self.trusted_liveness(*e, fresh, ttl, now);
                if let Some(obj) = v.as_object_mut() {
                    obj.insert("effective_last_seen".to_string(), serde_json::json!(fresh));
                    // The device's flows WITH the routing joined, in place of
                    // the entry's own (whose TX receivers are not filled in).
                    let own: Vec<&dante::DanteFlowEntry> =
                        flows.iter().filter(|f| f.device_segment == e.segment).collect();
                    obj.insert("flow_count".to_string(), serde_json::json!(own.len()));
                    obj.insert(
                        "inferred_flow_count".to_string(),
                        serde_json::json!(own.iter().filter(|f| f.origin == dante::ORIGIN_INFERRED).count()),
                    );
                    obj.insert("flows".to_string(), serde_json::json!(own));
                    // WHERE IT IS HEARD NOW, not the first remembered address.
                    let at = self.dante_current_address(e, now);
                    obj.insert("address".to_string(), serde_json::json!(at.as_ref().map(|(a, _)| a)));
                    obj.insert(
                        "address_current".to_string(),
                        serde_json::json!(at.as_ref().is_some_and(|(_, current)| *current)),
                    );
                    // Online on the controller's word AND inside the TTL.
                    obj.insert(
                        "alive".to_string(),
                        serde_json::json!(e.online && now.saturating_sub(fresh) <= ttl && self.trusted(fresh)),
                    );
                }
                v
            })
            .collect();
        let routing = self.dante_routing_view();
        let tx_devices: Vec<serde_json::Value> = list
            .iter()
            .filter(|e| e.tx_count > 0 || !e.tx_channels.is_empty())
            .map(|e| {
                serde_json::json!({
                    "device": e.name,
                    "tx_count": e.tx_count,
                    "channels": e.tx_channels.iter().map(|c| &c.name).collect::<Vec<_>>(),
                })
            })
            .collect();
        let controller = self.plugins.iter().find(|p| p.service_name == "dante");
        serde_json::json!({
            "controller": {
                "service": "dante",
                "container": "Plugin-DANTE",
                "package": "apkaudio-dante",
                "active": controller.map(|p| p.is_active).unwrap_or(false),
                "docker_status": controller.map(|p| p.docker_status.clone()),
            },
            "ttl_secs": ttl,
            "topics": *dante::SUBSCRIPTIONS,
            "devices": devices,
            "routing_source": if self.dante_routing_at.is_some() {
                "routing_topic"
            } else if routing.is_empty() {
                "none"
            } else {
                "device_snapshots"
            },
            "routing_at": self.dante_routing_at,
            "routing": routing,
            "summary": dante::summarise(&routing),
            "tx_devices": tx_devices,
            "flow_topics": *dante::FLOW_TOPIC_ROOT,
            "flows_summary_topic": *dante::FLOWS_SUMMARY_TOPIC,
            "flows": flows,
            "events": self.dante_events,
        })
    }
}
