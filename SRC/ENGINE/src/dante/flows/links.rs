// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! A route seen from either end as a flow link, and the channel-name fallback.

use super::model::DanteFlowLink;
use crate::dante::{DanteChannelEntry, DanteRoute};

pub(super) fn channel_name(map: &[DanteChannelEntry], number: u16) -> String {
    map.iter()
        .find(|c| c.number == number && !c.name.is_empty())
        .map(|c| c.name.clone())
        .unwrap_or_else(|| format!("Ch{number}"))
}

/// A route seen from its receiving end: the tx channel it listens to.
pub(super) fn source_link(r: &DanteRoute) -> DanteFlowLink {
    DanteFlowLink {
        endpoint: format!("{}@{}", r.tx_channel_name, r.tx_device),
        device: r.tx_device.clone(),
        channel: r.tx_channel_name.clone(),
        status: r.status.clone(),
        category: r.category.clone(),
    }
}

/// A route seen from its transmitting end: the rx channel listening.
pub(super) fn destination_link(r: &DanteRoute) -> DanteFlowLink {
    let channel = if r.rx_channel_name.is_empty() {
        format!("Ch{}", r.rx_channel)
    } else {
        r.rx_channel_name.clone()
    };
    DanteFlowLink {
        endpoint: format!("{channel}@{}", r.rx_device),
        device: r.rx_device.clone(),
        channel,
        status: r.status.clone(),
        category: r.category.clone(),
    }
}

/// A route that is a subscription (not an empty rx channel) to a named device.
pub(super) fn is_live_route(r: &DanteRoute) -> bool {
    r.category != "none" && !r.tx_device.is_empty()
}
