// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The flow types, where each flow is filed, and its `_flows` summary row.

use apkaudio_contracts::topics::sanitize_segment;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::dante::topics::FLOW_TOPIC_ROOT;

/// `origin` of a flow the device listed itself.
pub const ORIGIN_REPORTED: &str = "reported";
/// `origin` of a flow the engine grouped out of subscriptions. Never shown as
/// if the device had said it.
pub const ORIGIN_INFERRED: &str = "inferred";

/// One end of a route, seen from a flow channel: `endpoint` is the
/// `channel@device` spelling people read; the parts are kept for filtering.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DanteFlowLink {
    pub endpoint: String,
    pub device: String,
    pub channel: String,
    /// The controller's status word, verbatim (`connected_unicast`, …).
    pub status: String,
    /// `connected` | `unresolved` | `in_progress` | `failed`.
    pub category: String,
}

/// One slot of one flow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DanteFlowChannel {
    /// 1-based position in the flow.
    pub slot: u16,
    /// The device's channel number in that slot.
    pub number: u16,
    /// Resolved from the device's tx/rx map; `Ch{n}` when it has none.
    pub name: String,
    /// RX flows: the tx channel this rx channel subscribes to.
    pub source: Option<DanteFlowLink>,
    /// TX flows: every rx channel subscribed to this tx channel.
    pub destinations: Vec<DanteFlowLink>,
}

/// One flow on one device. See the section comment for `origin`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DanteFlowEntry {
    /// `{device}:{tx|rx}:{id}`, or `{device}:rx-from:{peer}` when inferred.
    pub key: String,
    pub device: String,
    /// The device's topic segment, for the retained topic.
    pub device_segment: String,
    /// `tx` | `rx`.
    pub direction: String,
    /// The device's flow id; `None` on an inferred flow, which has none.
    pub id: Option<u16>,
    /// `reported` | `inferred`.
    pub origin: String,
    /// `None` when unknown — always so on an inferred flow.
    pub multicast: Option<bool>,
    pub address: Option<String>,
    pub port: Option<u16>,
    pub sample_rate: Option<u32>,
    pub encoding: Option<u8>,
    pub latency_us: Option<u32>,
    /// The device at the other end, when the flow (or the inference) names one.
    pub peer: Option<String>,
    pub channel_count: usize,
    pub channels: Vec<DanteFlowChannel>,
}

impl DanteFlowEntry {
    /// The last topic level: `tx-3`, `rx-1`, or `rx-from-Desk`.
    pub fn topic_leaf(&self) -> String {
        match (self.origin.as_str(), self.id) {
            (ORIGIN_REPORTED, Some(id)) => format!("{}-{id}", self.direction),
            _ => format!("rx-from-{}", sanitize_segment(self.peer.as_deref().unwrap_or("unknown"))),
        }
    }

    /// Where the engine files this flow, retained.
    pub fn topic(&self) -> String {
        format!("{}/{}/{}", *FLOW_TOPIC_ROOT, self.device_segment, self.topic_leaf())
    }

    /// The row in `_flows`: everything but the nested channels.
    pub fn summary_json(&self) -> Value {
        serde_json::json!({
            "key": self.key,
            "topic": self.topic(),
            "device": self.device,
            "direction": self.direction,
            "id": self.id,
            "origin": self.origin,
            "multicast": self.multicast,
            "address": self.address,
            "port": self.port,
            "sample_rate": self.sample_rate,
            "encoding": self.encoding,
            "latency_us": self.latency_us,
            "peer": self.peer,
            "channel_count": self.channel_count,
        })
    }
}
