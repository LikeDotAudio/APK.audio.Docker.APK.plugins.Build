// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Every topic family the engine reads back, subscribed on its own thread.

use crate::{capture, dante, hardware_bus, midi_bus, ping, ptp_bus, ravenna_bus, visa_bus};

/// BLOCKING, ON ITS OWN THREAD. `try_subscribe` fails outright
/// when the request queue is full — and right after a
/// reconnect it is, with everything queued while the broker
/// was down — which left the engine deaf to Dante and Ping
/// until its next restart. `subscribe` waits for room; it
/// cannot wait on the connection thread, because that thread
/// is the one that drains the queue.
pub(crate) fn subscribe_all(client: rumqttc::Client) {
    std::thread::spawn(move || {
        for topic in dante::SUBSCRIPTIONS.iter().copied().chain([*ping::SUBSCRIPTION, *visa_bus::SUBSCRIPTION]).chain(*midi_bus::SUBSCRIPTIONS).chain(hardware_bus::SUBSCRIPTIONS.iter().copied()).chain(*ravenna_bus::SUBSCRIPTIONS).chain([*ptp_bus::SUBSCRIPTION, crate::reporter::PROTOCOL_CONFIGS.as_str(), *crate::agent_bus::TELEMETRY]).chain(*capture::SUBSCRIPTIONS) {
            if let Err(e) = client.subscribe(topic, rumqttc::QoS::AtLeastOnce) {
                eprintln!("⚠️ [MQTT] could not subscribe to {topic}: {e}");
            }
        }
    });
}
