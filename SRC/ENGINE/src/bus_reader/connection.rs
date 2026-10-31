// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The `mqtt-connection` thread: drains the broker connection, resubscribes
//! on every ConnAck, routes every Publish.

use super::{route::route, subscribe::subscribe_all, uptime};
use crate::reporter::Reporter;
use crate::{state, DiscoveryMsg};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Duration;

/// THE CONNECTION IS NO LONGER ONLY DRAINED. The engine used to subscribe to
/// nothing; it now reads the Dante controller's branch back (see dante.rs).
/// Subscribing on EVERY ConnAck, not once: the session is clean, so a
/// reconnect forgets every subscription and would otherwise leave the
/// engine silently deaf to Dante until it restarted.
pub(crate) fn spawn(
    mut connection: rumqttc::Connection,
    subscriber: rumqttc::Client,
    bus_tx: Sender<DiscoveryMsg>,
    bus_reporter: Arc<Reporter>,
) {
    std::thread::Builder::new()
        .name("mqtt-connection".to_string())
        .spawn(move || {
            for notification in connection.iter() {
                match notification {
                    Ok(rumqttc::Event::Incoming(rumqttc::Packet::ConnAck(_))) => {
                        uptime::mark_up(state::now_secs());
                        // A broker that lost its retained store hears every
                        // status again on the next sighting, stamps unchanged.
                        bus_reporter.presence_reconnected();
                        subscribe_all(subscriber.clone());
                        println!("📡 [MQTT] connected; reading the Dante controller's branch back");
                    }
                    Ok(rumqttc::Event::Incoming(rumqttc::Packet::Publish(p))) => {
                        // Which tokens a hunter says presence for — the
                        // reporter's own business, read here so no sighting
                        // queued behind it on the coordinator can race it.
                        if let Some(token) = crate::reporter::protocol_config_token(&p.topic) {
                            bus_reporter.note_protocol_config(token, &p.payload);
                            // …and the tick its agent declares, for the
                            // liveness of what it reports (agent_bus.rs).
                            let _ = bus_tx.send(DiscoveryMsg::Agent(crate::agent_bus::tick_of(token, &p.payload)));
                            // …and how often it proves what it reports, the
                            // window a reported thing's proof is held to.
                            let _ = bus_tx.send(DiscoveryMsg::Agent(crate::agent_bus::verify_period_of(token, &p.payload)));
                            // …and how it is raised and what it serves, which
                            // overrides its compose label (launcher/declared.rs).
                            if let Some(word) = crate::agent_bus::declares_of(token, &p.payload) {
                                let _ = bus_tx.send(DiscoveryMsg::Agent(word));
                            }
                            continue;
                        }
                        route(&p, &bus_tx);
                    }
                    Ok(_) => {}
                    // rumqttc reconnects on the next poll; without a pause a
                    // broker that is down turns this loop into a spin.
                    Err(_) => {
                        uptime::mark_down();
                        std::thread::sleep(Duration::from_secs(1))
                    }
                }
            }
        })
        .expect("spawn mqtt conn thread");
}
