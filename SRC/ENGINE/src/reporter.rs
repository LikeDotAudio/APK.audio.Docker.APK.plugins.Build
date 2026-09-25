// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! MQTT Reporter for discovered network devices and dynamic plugin lifecycles.

use rumqttc::{Client, Connection, LastWill, MqttOptions, QoS};
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Reporter {
    client: Client,
    /// The last counter document sent (without its timestamp) and when —
    /// see `publish_counters`.
    last_counters: std::sync::Mutex<Option<(String, std::time::Instant)>>,
    /// Every presence topic this engine has said, as it said it — the memory
    /// that makes presence a STATUS and not a stream. See `set_presence`.
    presence: std::sync::Mutex<std::collections::HashMap<String, Presence>>,
}

/// One device's status as last put on the bus. `online` is never published;
/// a reader derives it from the stamps.
#[derive(Clone)]
struct Presence {
    online: bool,
    last_online: Option<String>,
    last_offline: Option<String>,
    last_discovered: String,
    /// The broker may no longer hold this (a reconnect): say it again, as is.
    stale: bool,
}

impl Presence {
    fn document(&self) -> String {
        json!({
            "lastOnline": self.last_online,
            "lastOffline": self.last_offline,
            "lastDiscovered": self.last_discovered,
        })
        .to_string()
    }
}

/// Where the counters live on the bus.
const COUNTER_TOPIC: &str = "APK.audio/Discovery/_engine/_Counter";

/// The leaf names under [`COUNTER_TOPIC`], in publish order.
const COUNTER_FIELDS: [&str; 17] = [
    "total_devices", "online_devices", "offline_devices", "mdns_services", "ptp_clocks",
    "sap_sessions", "visa_instruments", "active_plugins", "total_plugins", "sweep_count",
    "arp_hosts", "events_count", "dante_devices", "dante_subscriptions", "dante_flows",
    "dante_flow_channels", "timestamp",
];

/// Unchanged counters are still re-sent this often, so a subscriber that
/// joins late hears them without waiting for the network to change.
const COUNTER_HEARTBEAT: std::time::Duration = std::time::Duration::from_secs(30);

fn iso_now() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    // RFC 3339 UTC representation
    let secs_per_day = 86400;
    let days = now / secs_per_day;
    let rem_secs = now % secs_per_day;
    let hours = rem_secs / 3600;
    let minutes = (rem_secs % 3600) / 60;
    let seconds = rem_secs % 60;

    // Approximate date calculation for standard timestamps
    let mut year = 1970;
    let mut d = days;
    loop {
        let leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
        let days_in_year = if leap { 366 } else { 365 };
        if d < days_in_year {
            break;
        }
        d -= days_in_year;
        year += 1;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
    let days_in_month = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut month = 1;
    for &dim in &days_in_month {
        if d < dim {
            break;
        }
        d -= dim;
        month += 1;
    }
    let day = d + 1;

    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.000Z",
        year, month, day, hours, minutes, seconds
    )
}

/// The VISA hunter's rescan trigger. Published (payload `1`, not retained)
/// when "Sweep Network Now" revokes all trust.
pub const VISA_RESCAN_TOPIC: &str = "APK.audio/System/Protocols/visa/Device/Rescan";

/// The D2 device id for a scanned instrument — `apkaudio_contracts::identity`,
/// never a local spelling of it.
///
/// THIS ENGINE USED TO DERIVE ITS OWN (`{model}-{serial}`, lowercased) and so
/// filed the same instrument the VISA hunter had already published under a
/// second name; the contract exists to stop exactly that, and says so: "Two
/// agents deriving different IDs for one instrument recreates the
/// duplicate-34401A bug — so this is a contract."
pub fn presence_device_id(device: &crate::scanner::DiscoveredDevice) -> String {
    apkaudio_contracts::identity::device_id_for(
        &device.protocol,
        Some(device.serial.as_str()),
        Some(device.resource.as_str()),
        Some(device.make.as_str()),
        Some(device.model.as_str()),
    )
}

impl Reporter {
    pub fn new(host: &str, port: u16) -> (Self, Connection) {
        let mut opts = MqttOptions::new("apk-discovery-engine", host, port);
        opts.set_keep_alive(std::time::Duration::from_secs(15));
        opts.set_clean_session(true);

        // Nobody was watching the watcher: the retained engine status said
        // "online" forever, including after the engine died. The broker now
        // says it for us the moment our keepalive lapses.
        opts.set_last_will(LastWill::new(
            "APK.audio/Discovery/_engine/status",
            json!({
                "status": "dead",
                "reason": "broker lost the discovery engine (last will)",
            })
            .to_string(),
            QoS::AtLeastOnce,
            true,
        ));

        let (client, conn) = Client::new(opts, 100);
        let reporter = Self {
            client,
            last_counters: std::sync::Mutex::new(None),
            presence: std::sync::Mutex::new(std::collections::HashMap::new()),
        };
        reporter.clear_retained_counters();
        (reporter, conn)
    }

    /// A second handle on the same session, for the connection thread to
    /// subscribe with. Subscriptions ride the one connection the engine
    /// already keeps — the Dante read-back is not worth a second client id.
    pub fn client_handle(&self) -> Client {
        self.client.clone()
    }

    /// Report presence for a discovered device (PLAN-3318.01).
    ///
    /// EXACTLY THREE KEYS, and that is the contract rather than a style. A
    /// `DiscoveryPresence` document is a device's STATUS and nothing else;
    /// `parse_presence` returns None for "a body carrying any key beyond the
    /// three", so the `ip`/`resource`/`addresses` this used to add did not
    /// enrich the document — they made every conforming reader discard it and
    /// then be unable to say whether the device was up. Identity is the topic
    /// path, and the address belongs on the `System/Protocols/…` mirror.
    pub fn report_presence(&self, protocol: &str, device_id: &str, _ip: Option<&str>) {
        self.set_presence(&format!("APK.audio/Discovery/{protocol}/{device_id}"), true);
    }

    /// Say a device's status — ONLY WHEN IT CHANGES.
    ///
    /// The owner's rule (2026-09-24): the bus carries status, not sightings.
    /// Is it online? Since when? When did it go? So the retained document is
    /// written on a transition and on nothing else:
    ///
    /// ```text
    ///   first seen, or back       → lastOnline = now (online since),  lastDiscovered = now
    ///   seen again while online   → nothing
    ///   went unresponsive         → lastOffline = now (offline since), lastOnline kept
    ///   died                      → the topic is erased (report_death)
    /// ```
    ///
    /// There used to be an `_event` topic beside every protocol that repeated
    /// each sighting — every SAP announcement, every mDNS resolve, every PTP
    /// role — and it is gone: a sighting that changes nothing is not news.
    fn set_presence(&self, topic: &str, online: bool) {
        let now = iso_now();
        let doc = {
            let mut memo = self.presence.lock().unwrap();
            match memo.get_mut(topic) {
                Some(p) if p.online == online && !p.stale => return,
                Some(p) if p.online == online => {
                    p.stale = false;
                    p.document()
                }
                Some(p) => {
                    p.online = online;
                    p.stale = false;
                    if online {
                        p.last_online = Some(now.clone());
                        p.last_discovered = now;
                    } else {
                        p.last_offline = Some(now);
                    }
                    p.document()
                }
                None => {
                    let p = Presence {
                        online,
                        last_online: online.then(|| now.clone()),
                        last_offline: (!online).then(|| now.clone()),
                        last_discovered: now,
                        stale: false,
                    };
                    let d = p.document();
                    memo.insert(topic.to_string(), p);
                    d
                }
            }
        };
        let _ = self.client.try_publish(topic, QoS::AtLeastOnce, true, doc);
    }

    /// After a reconnect the broker may have lost its retained store; every
    /// status is said again on its next sighting, with its ORIGINAL stamps.
    pub fn presence_reconnected(&self) {
        for p in self.presence.lock().unwrap().values_mut() {
            p.stale = true;
        }
    }

    /// Publish plugin launch/stop lifecycle notification
    pub fn publish_lifecycle(&self, service: &str, container: &str, action: &str, reason: &str) {
        let topic = "APK.audio/Discovery/_lifecycle";
        let payload = json!({
            "service": service,
            "container": container,
            "action": action,
            "reason": reason,
            "timestamp": iso_now(),
        });
        let _ = self
            .client
            .try_publish(topic, QoS::AtLeastOnce, false, payload.to_string());
    }

    /// Publish one scanned instrument.
    ///
    /// ONE PRESENCE TOPIC, DERIVED BY THE CONTRACT. This used to publish the
    /// same fat document twice — once at `Discovery/{proto}/{id}` and again at
    /// `Discovery/{proto}/{proto}:{id}` — under an id this engine made up
    /// (`{model}-{serial}`, lowercased). The VISA hunter had already published
    /// the same instrument at the D2 id, so one 33220A appeared three times on
    /// the bus: twice from here under a name nothing else used, once from the
    /// hunter under the right one.
    ///
    /// The detail that used to ride on the presence topic never belonged
    /// there; it is the VISA hunter's to publish.
    pub fn report_device(&self, device: &crate::scanner::DiscoveredDevice) {
        let device_id = presence_device_id(device);
        self.set_presence(
            &format!("APK.audio/Discovery/{}/{}", device.protocol, device_id),
            device.is_online,
        );
        // NOTHING under `System/Protocols/visa/Device/…`. That tree belongs to
        // the VISA hunter — ONE JSON document per instrument, see
        // apkaudio_visa::device_doc — and make/model/serial are its to say.
    }

    /// Announce a death and erase every retained topic the corpse owned.
    ///
    /// Merciless on purpose: the retained tree is the answer to "what is on this
    /// network *now*", so a thing that stopped answering leaves nothing behind
    /// there. The death itself goes out, once, on `APK.audio/Discovery/_death`,
    /// for anyone who wants
    /// to react to it rather than poll for its absence.
    pub fn report_death(&self, rec: &crate::state::DeathRecord) {
        let payload = json!({
            "action": "death",
            "kind": rec.kind,
            "id": rec.id,
            "protocol": rec.protocol,
            "label": rec.label,
            "ip": rec.ip,
            "firstSeen": rec.first_seen,
            "lastSeen": rec.last_seen,
            "silentSecs": rec.silent_secs,
            "reason": rec.reason,
            "topicsErased": rec.topics,
            "orphanedService": rec.orphaned_service,
            "timestamp": rec.iso_died,
        });

        let _ = self.client.try_publish(
            "APK.audio/Discovery/_death",
            QoS::AtLeastOnce,
            false,
            payload.to_string(),
        );

        // Zero-length retained publish is the MQTT erase. Forgotten here too,
        // so a device that comes back is said online again.
        let mut memo = self.presence.lock().unwrap();
        for topic in &rec.topics {
            memo.remove(topic);
            let _ = self
                .client
                .try_publish(topic.as_str(), QoS::AtLeastOnce, true, Vec::<u8>::new());
        }
    }

    /// Publish the Dante flow tree's changes (`DiscoveryState::dante_flow_publications`):
    /// each `(topic, payload)` retained, an empty payload being the erase.
    pub fn publish_dante_flows(&self, publications: &[(String, Vec<u8>)]) {
        for (topic, payload) in publications {
            let _ = self
                .client
                .try_publish(topic.as_str(), QoS::AtLeastOnce, true, payload.clone());
        }
    }

    /// Ask the VISA hunter to rescan — and so revoke its own trust — NOT
    /// retained: a rescan is an instruction for now, and a retained one would
    /// fire again on every hunter restart.
    pub fn publish_visa_rescan(&self) {
        let _ = self.client.try_publish(VISA_RESCAN_TOPIC, QoS::AtLeastOnce, false, "1");
    }

    /// Publish heartbeat of discovery engine
    pub fn publish_heartbeat(&self) {
        let topic = "APK.audio/Discovery/_engine/status";
        let payload = json!({
            "status": "online",
            "timestamp": iso_now(),
            "monitored_protocols": [
                "ptp", "sap", "dante", "ravenna", "nmos", "aes70",
                "appletv", "chromecast", "printers", "midi", "osc",
                "playstation", "milan", "visa"
            ]
        });
        let _ = self
            .client
            .try_publish(topic, QoS::AtLeastOnce, true, payload.to_string());
    }

    /// Earlier builds published the counters RETAINED, and a retained copy
    /// outlives the engine that wrote it. A zero-length retained publish
    /// deletes each one, once, at start-up; from then on they are fleeting.
    fn clear_retained_counters(&self) {
        let _ = self.client.try_publish(COUNTER_TOPIC, QoS::AtLeastOnce, true, Vec::<u8>::new());
        for sub in COUNTER_FIELDS {
            let _ = self.client.try_publish(format!("{COUNTER_TOPIC}/{sub}"), QoS::AtLeastOnce, true, Vec::<u8>::new());
        }
    }

    /// Publish counters to APK.audio/Discovery/_engine/_Counter and leaf sub-topics.
    ///
    /// FLEETING, NOT RETAINED. A counter is a sample of this moment; retaining
    /// it made the broker keep eighteen topics rewritten on every tick and hand
    /// stale numbers to anyone who subscribed after the engine died. The
    /// numbers a late reader needs are in `/api/status`, or come round again
    /// within [`COUNTER_HEARTBEAT`].
    ///
    /// AND ONLY WHEN THEY MOVE. Seven call sites ask for this, several on every
    /// tick; an unchanged document (timestamp aside) is skipped until the
    /// heartbeat is due.
    pub fn publish_counters(&self, counters: &crate::state::DiscoveryCounters) {
        let base_topic = COUNTER_TOPIC;
        let now = iso_now();
        let payload = json!({
            "total_devices": counters.total_devices,
            "online_devices": counters.online_devices,
            "offline_devices": counters.offline_devices,
            "mdns_services": counters.mdns_services,
            "ptp_clocks": counters.ptp_clocks,
            "sap_sessions": counters.sap_sessions,
            "visa_instruments": counters.visa_instruments,
            "active_plugins": counters.active_plugins,
            "total_plugins": counters.total_plugins,
            "sweep_count": counters.sweep_count,
            "arp_hosts": counters.arp_hosts,
            "events_count": counters.events_count,
            "dante_devices": counters.dante_devices,
            "dante_subscriptions": counters.dante_subscriptions,
            "dante_flows": counters.dante_flows,
            "dante_flow_channels": counters.dante_flow_channels,
            "timestamp": now,
        });

        {
            let mut without_time = payload.clone();
            if let Some(o) = without_time.as_object_mut() {
                o.remove("timestamp");
            }
            let key = without_time.to_string();
            let mut last = self.last_counters.lock().unwrap_or_else(|e| e.into_inner());
            let due = match last.as_ref() {
                Some((prev, at)) => *prev != key || at.elapsed() >= COUNTER_HEARTBEAT,
                None => true,
            };
            if !due {
                return;
            }
            *last = Some((key, std::time::Instant::now()));
        }

        // 1. The JSON summary at APK.audio/Discovery/_engine/_Counter
        let _ = self
            .client
            .try_publish(base_topic, QoS::AtMostOnce, false, payload.to_string());

        // 2. Publish individual scalar values to APK.audio/Discovery/_engine/_Counter/<field>
        let fields = [
            ("total_devices", counters.total_devices.to_string()),
            ("online_devices", counters.online_devices.to_string()),
            ("offline_devices", counters.offline_devices.to_string()),
            ("mdns_services", counters.mdns_services.to_string()),
            ("ptp_clocks", counters.ptp_clocks.to_string()),
            ("sap_sessions", counters.sap_sessions.to_string()),
            ("visa_instruments", counters.visa_instruments.to_string()),
            ("active_plugins", counters.active_plugins.to_string()),
            ("total_plugins", counters.total_plugins.to_string()),
            ("sweep_count", counters.sweep_count.to_string()),
            ("arp_hosts", counters.arp_hosts.to_string()),
            ("events_count", counters.events_count.to_string()),
            ("dante_devices", counters.dante_devices.to_string()),
            ("dante_subscriptions", counters.dante_subscriptions.to_string()),
            ("dante_flows", counters.dante_flows.to_string()),
            ("dante_flow_channels", counters.dante_flow_channels.to_string()),
            ("timestamp", now),
        ];

        for (sub, val) in fields {
            let topic = format!("{base_topic}/{sub}");
            let _ = self
                .client
                .try_publish(&topic, QoS::AtMostOnce, false, val);
        }
    }
}



#[cfg(test)]
mod tests {
    use super::*;
    use crate::scanner::DiscoveredDevice;

    fn agilent_33220a() -> DiscoveredDevice {
        DiscoveredDevice {
            id: "33220a-my44044028".to_string(),
            ip: "44.44.44.33".to_string(),
            port: 5025,
            protocol: "visa".to_string(),
            family: "Generator".to_string(),
            make: "Agilent Technologies".to_string(),
            model: "33220A".to_string(),
            serial: "MY44044028".to_string(),
            firmware: "2.07-2.06-22-2".to_string(),
            raw_idn: "Agilent Technologies,33220A,MY44044028,2.07-2.06-22-2".to_string(),
            resource: "TCPIP0::44.44.44.33::5025::SOCKET".to_string(),
            status: "identified".to_string(),
            is_online: true,
            first_seen: 100,
            last_seen: 200,
            ..Default::default()
        }
    }

    /// The whole duplicate bug in one assertion.
    ///
    /// This engine used to file the instrument under `{model}-{serial}`
    /// lowercased, while the VISA hunter published the same box at the D2 id.
    /// One 33220A, two names, and the Discovered tab showed it twice. The id
    /// here must be the serial the instrument reports, character for character,
    /// because that is what the hunter derives and what the contract pins.
    #[test]
    fn the_device_id_is_the_contract_id_not_a_local_spelling() {
        let id = presence_device_id(&agilent_33220a());
        assert_eq!(id, "visa:MY44044028");
        assert_ne!(id, "visa:33220a-my44044028", "the id this engine used to invent");
        assert!(!id.contains("33220a"), "the model has no place in the identity");
    }

    /// Serial is what makes the instrument one of one. Without one, the
    /// contract falls to the resource string rather than inventing a name.
    #[test]
    fn a_device_with_no_serial_falls_back_to_its_resource() {
        let mut dev = agilent_33220a();
        dev.serial = "  ".to_string();
        assert_eq!(
            presence_device_id(&dev),
            // Board 0 is VISA's default: `TCPIP0::` and `TCPIP::` are one
            // resource, so the contract spells it one way for every agent.
            "visa:TCPIP::44.44.44.33::5025::SOCKET"
        );
    }

    /// A presence document is a STATUS and nothing else — `parse_presence`
    /// discards a body carrying any key beyond the three, so the ip/resource
    /// this used to add made the document unreadable rather than richer.
    #[test]
    fn a_presence_document_carries_exactly_three_keys() {
        for online in [true, false] {
            let now = iso_now();
            let p = Presence {
                online,
                last_online: online.then(|| now.clone()),
                last_offline: (!online).then(|| now.clone()),
                last_discovered: now,
                stale: false,
            };
            let doc: serde_json::Value = serde_json::from_str(&p.document()).expect("valid JSON");
            let keys: std::collections::BTreeSet<&str> =
                doc.as_object().unwrap().keys().map(String::as_str).collect();
            assert_eq!(
                keys,
                ["lastDiscovered", "lastOffline", "lastOnline"]
                    .into_iter()
                    .collect::<std::collections::BTreeSet<_>>()
            );
            assert!(apkaudio_contracts::discovery_presence::parse(p.document().as_bytes()).is_some());
        }
    }

    /// Status, not a stream: a sighting while online changes nothing, and
    /// going offline keeps "online since" beside "offline since".
    #[test]
    fn presence_changes_only_on_a_transition() {
        let (r, _conn) = Reporter::new("127.0.0.1", 1);
        let t = "APK.audio/Discovery/sap/sap:44.44.44.178";
        let snap = |r: &Reporter| r.presence.lock().unwrap().get(t).cloned().unwrap();
        r.set_presence(t, true);
        let first = snap(&r);
        std::thread::sleep(std::time::Duration::from_millis(1100));
        r.set_presence(t, true);
        assert_eq!(snap(&r).last_online, first.last_online, "a sighting is not news");
        r.set_presence(t, false);
        let off = snap(&r);
        assert!(!off.online && off.last_offline.is_some());
        assert_eq!(off.last_online, first.last_online, "online-since survives going offline");
    }
}
