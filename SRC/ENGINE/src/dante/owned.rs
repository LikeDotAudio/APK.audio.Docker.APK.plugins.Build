// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The erasure set: every retained topic a Dante device's death wipes.

use apkaudio_contracts::topics::sanitize_segment;

use crate::dante::{DanteDeviceEntry, DanteFlowEntry, CHANNEL_LEAVES, DANTE_ROOT, DEVICE_LEAVES};

impl DanteDeviceEntry {
    /// Every retained topic this device owns on the controller's branch —
    /// what a death erases. The snapshot, the fourteen device leaves, and the
    /// channel leaves for every TRANSMIT channel: the plugin files channels
    /// by their `_netaudio-chan` instance name, which is the tx channel's name.
    ///
    /// NOT the presence document at `APK.audio/Discovery/dante/{id}`: that one
    /// belongs to the plugin's presence tracker, which records the departure
    /// as `lastOffline` (PLAN-3318.01) — a status that must outlive the device,
    /// where these mirrors must not.
    pub fn owned_topics(&self) -> Vec<String> {
        let base = format!("{}/Device/{}", *DANTE_ROOT, self.segment);
        let mut topics = vec![format!("{base}/snapshot")];
        topics.extend(DEVICE_LEAVES.iter().map(|leaf| format!("{base}/{leaf}")));
        for ch in &self.tx_channels {
            if ch.name.is_empty() {
                continue;
            }
            let cbase = format!("{base}/Channel/{}", sanitize_segment(&ch.name));
            topics.extend(CHANNEL_LEAVES.iter().map(|leaf| format!("{cbase}/{leaf}")));
        }
        topics.extend(self.flow_topics());
        topics
    }

    /// The engine's own retained flow topics for this device — part of what
    /// it owns, so a death erases them with the rest.
    pub fn flow_topics(&self) -> Vec<String> {
        self.flows.iter().map(DanteFlowEntry::topic).collect()
    }
}

#[cfg(test)]
mod tests {
    use crate::dante::tests::stagebox_json;
    use crate::dante::{DanteDeviceEntry, CHANNEL_LEAVES, DEVICE_LEAVES, FLOW_TOPIC_ROOT};

    #[test]
    fn a_device_owns_its_snapshot_leaves_and_channel_leaves() {
        let e = DanteDeviceEntry::from_snapshot("Stagebox", &stagebox_json(true), 1);
        let t = e.owned_topics();
        assert_eq!(t[0], "APK.audio/System/Protocols/dante/Device/Stagebox/snapshot");
        assert!(t.contains(&"APK.audio/System/Protocols/dante/Device/Stagebox/last_online".to_string()));
        // "Mic 1" is filed as `Mic_1`, exactly as the plugin sanitises it.
        assert!(t.contains(&"APK.audio/System/Protocols/dante/Device/Stagebox/Channel/Mic_1/sample_rate".to_string()));
        // Plus the engine's own flow topic: its two subscriptions to Desk,
        // grouped into one inferred flow (it reports no flows of its own).
        assert_eq!(t.len(), 1 + DEVICE_LEAVES.len() + 2 * CHANNEL_LEAVES.len() + 1);
        assert!(t.contains(&"APK.audio/Discovery/dante/_flow/Stagebox/rx-from-Desk".to_string()));
        assert!(
            !t.iter().any(|x| x.starts_with("APK.audio/Discovery/") && !x.starts_with(*FLOW_TOPIC_ROOT)),
            "presence is the plugin's"
        );
        assert_eq!(
            e.service_kinds(),
            vec!["_netaudio-arc._udp", "_netaudio-cmc._udp", "_netaudio-chan._udp"]
        );
    }
}
