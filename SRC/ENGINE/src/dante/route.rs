// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! One RX ← TX route, its status word → category, and the count of a route set.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::dante::json::{opt_u64, s};

/// How a device's receive side is doing, counted.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DanteSubscriptionSummary {
    pub total: usize,
    pub connected: usize,
    pub unresolved: usize,
    pub in_progress: usize,
    pub failed: usize,
}

/// One RX ← TX route, the unit of the matrix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DanteRoute {
    pub rx_device: String,
    pub rx_channel: u16,
    pub rx_channel_name: String,
    pub tx_device: String,
    pub tx_channel_name: String,
    /// The controller's status word (`connected_unicast`, `unresolved`,
    /// `failed(12)`, …) — kept verbatim, never guessed at.
    pub status: String,
    /// `connected` | `unresolved` | `in_progress` | `failed` | `none`.
    pub category: String,
}

/// A `SubscriptionStatus` as serde writes it: a bare word for the unit
/// variants, `{"failed": n}` / `{"unknown": n}` for the two that carry a code.
pub fn status_label(v: Option<&Value>) -> (String, &'static str) {
    let label = match v {
        None | Some(Value::Null) => "none".to_string(),
        Some(Value::String(word)) => word.clone(),
        Some(Value::Object(map)) => match map.iter().next() {
            Some((k, code)) => format!("{k}({code})"),
            None => "unknown".to_string(),
        },
        Some(other) => other.to_string(),
    };
    let category = if label.starts_with("connected") || label == "self_loop" {
        "connected"
    } else if label == "unresolved" {
        "unresolved"
    } else if label == "in_progress" {
        "in_progress"
    } else if label.starts_with("failed") {
        "failed"
    } else if label == "none" {
        "none"
    } else {
        // An unknown code is not a working route; saying "failed" would be a
        // guess, so it is counted with the routes that are not connected.
        "unresolved"
    };
    (label, category)
}

/// One `model::Subscription`. `None` when it names no receiver.
pub fn parse_route(v: &Value) -> Option<DanteRoute> {
    let rx_device = s(v, "rx_device");
    let rx_channel = u16::try_from(opt_u64(v, "rx_channel")?).ok()?;
    if rx_device.is_empty() {
        return None;
    }
    let (status, category) = status_label(v.get("status"));
    Some(DanteRoute {
        rx_device,
        rx_channel,
        rx_channel_name: s(v, "rx_channel_name"),
        tx_device: s(v, "tx_device"),
        tx_channel_name: s(v, "tx_channel_name"),
        status,
        category: category.to_string(),
    })
}

/// The `Routing` payload: a JSON array of subscriptions. Anything else is not
/// a matrix and is refused whole rather than read as an empty one.
pub fn parse_routes(v: &Value) -> Option<Vec<DanteRoute>> {
    let arr = v.as_array()?;
    let mut routes: Vec<DanteRoute> = arr.iter().filter_map(parse_route).collect();
    routes.sort_by(|a, b| a.rx_device.cmp(&b.rx_device).then(a.rx_channel.cmp(&b.rx_channel)));
    Some(routes)
}

/// Count a set of routes. A route whose status is `none` is an empty receive
/// channel, not a subscription, and is not counted.
pub fn summarise(routes: &[DanteRoute]) -> DanteSubscriptionSummary {
    let mut sum = DanteSubscriptionSummary::default();
    for r in routes {
        match r.category.as_str() {
            "none" => continue,
            "connected" => sum.connected += 1,
            "in_progress" => sum.in_progress += 1,
            "failed" => sum.failed += 1,
            _ => sum.unresolved += 1,
        }
        sum.total += 1;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn status_words_map_to_categories() {
        assert_eq!(status_label(Some(&json!("connected_multicast"))).1, "connected");
        assert_eq!(status_label(Some(&json!("self_loop"))).1, "connected");
        assert_eq!(status_label(Some(&json!({"unknown": 99}))), ("unknown(99)".to_string(), "unresolved"));
        assert_eq!(status_label(None).1, "none");
        assert_eq!(summarise(&[]).total, 0);
    }
}
