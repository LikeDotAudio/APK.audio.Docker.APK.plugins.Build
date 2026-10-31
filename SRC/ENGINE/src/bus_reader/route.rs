// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! One incoming Publish → the `DiscoveryMsg` arm(s) that claim it.
//!
//! Capture sees every device-tree topic and never claims it; then the first
//! of ping, VISA, MIDI, RAVENNA and PTP that reads it takes it; Dante last.

use crate::DiscoveryMsg;
use crate::{capture, dante, hardware_bus, midi_bus, ping, ptp_bus, ravenna_bus, visa_bus};
use std::sync::mpsc::Sender;

pub(crate) fn route(p: &rumqttc::Publish, bus_tx: &Sender<DiscoveryMsg>) {
    // EVERY device-tree topic goes to the capture copy as
    // well as to whichever reader below claims it.
    if capture::wants(&p.topic) {
        let _ = bus_tx.send(DiscoveryMsg::Capture(p.topic.to_string(), p.payload.to_vec(), p.retain));
    }
    if let Some(word) = crate::agent_bus::classify(&p.topic) {
        let _ = bus_tx.send(DiscoveryMsg::Agent(word));
        return;
    }
    if let Some(host) = ping::classify(&p.topic, &p.payload) {
        let _ = bus_tx.send(DiscoveryMsg::Ping(host));
        return;
    }
    if let Some(msg) = visa_bus::classify(&p.topic, &p.payload) {
        let _ = bus_tx.send(DiscoveryMsg::VisaBus(msg));
        return;
    }
    if let Some(leaf) = hardware_bus::classify(&p.topic, &p.payload) {
        let _ = bus_tx.send(DiscoveryMsg::HardwareBus(leaf));
        return;
    }
    if let Some(msg) = midi_bus::classify(&p.topic, &p.payload) {
        let _ = bus_tx.send(DiscoveryMsg::MidiBus(msg));
        return;
    }
    if let Some(msg) = ravenna_bus::classify(&p.topic, &p.payload) {
        let _ = bus_tx.send(DiscoveryMsg::RavennaBus(msg));
        return;
    }
    if let Some(leaf) = ptp_bus::classify(&p.topic, &p.payload) {
        let _ = bus_tx.send(DiscoveryMsg::PtpBus(leaf));
        return;
    }
    match dante::classify(&p.topic, &p.payload, p.retain) {
        Some(msg) => {
            let _ = bus_tx.send(DiscoveryMsg::Dante(msg));
        }
        // ONLY WHAT THE DANTE READER CLAIMS CAN BE UNREADABLE. The capture
        // subscription (`System/Protocols/+/Device/#`) also delivers every
        // per-device leaf the Dante plugin keeps beside its snapshot — model,
        // mac, channels, presence_topic… — and capture has already taken those.
        // Warning on each of them was ~420 lines in 30 minutes for messages
        // that were read, just not by this arm.
        None if dante::reads(&p.topic) => {
            eprintln!("⚠️ [DANTE] unreadable message on {} ({} bytes) — dropped", p.topic, p.payload.len());
        }
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn routed(topic: &str, payload: &[u8]) -> Vec<DiscoveryMsg> {
        let (tx, rx) = channel();
        route(&rumqttc::Publish::new(topic, rumqttc::QoS::AtLeastOnce, payload.to_vec()), &tx);
        drop(tx);
        rx.into_iter().collect()
    }

    #[test]
    fn a_ping_host_goes_to_capture_and_then_to_ping() {
        let got = routed(ping::SUBSCRIPTION.replace('+', "10.0.0.9").as_str(), br#"{"ip":"10.0.0.9"}"#);
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(matches!(got[0], DiscoveryMsg::Capture(..)));
        assert!(matches!(&got[1], DiscoveryMsg::Ping(h) if h.ip == "10.0.0.9"));
    }

    #[test]
    fn a_dante_leaf_is_captured_and_not_called_unreadable() {
        let t = "APK.audio/System/Protocols/dante/Device/Stagebox/model";
        assert!(!dante::reads(t));
        assert!(dante::reads("APK.audio/System/Protocols/dante/Device/Stagebox/snapshot"));
        assert!(dante::reads(*dante::ROUTING_TOPIC) && dante::reads(*dante::EVENT_TOPIC));
        let got = routed(t, b"DCM-Metro16");
        assert!(got.iter().all(|m| matches!(m, DiscoveryMsg::Capture(..))), "{got:?}");
    }

    #[test]
    fn a_topic_nobody_reads_routes_nowhere() {
        assert!(routed("elsewhere/entirely", b"{}").is_empty());
    }
}
