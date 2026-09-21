// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! MQTT Reporter for discovered network devices and dynamic plugin lifecycles.

use rumqttc::{Client, Connection, LastWill, MqttOptions, QoS};
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Reporter {
    client: Client,
}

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
        (Self { client }, conn)
    }

    /// Report presence for a discovered device (PLAN-3318.01 standard with IP enrichment).
    pub fn report_presence(&self, protocol: &str, device_id: &str, ip: Option<&str>) {
        let topic = format!("APK.audio/Discovery/{protocol}/{device_id}");
        let now = iso_now();
        let mut payload = json!({
            "lastOnline": now,
            "lastOffline": null,
            "lastDiscovered": now,
        });
        if let Some(addr) = ip {
            if !addr.is_empty() {
                payload["ip"] = json!(addr);
                payload["resource"] = json!(addr);
                payload["addresses"] = json!(addr);
            }
        }

        let _ = self
            .client
            .try_publish(topic, QoS::AtLeastOnce, true, payload.to_string());
    }

    /// Publish detailed live discovery event
    pub fn publish_event(&self, protocol: &str, details: serde_json::Value) {
        let topic = format!("APK.audio/Discovery/{protocol}/_event");
        let _ = self
            .client
            .try_publish(topic, QoS::AtMostOnce, false, details.to_string());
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

    pub fn report_device(&self, device: &crate::scanner::DiscoveredDevice) {
        let topic = format!("APK.audio/Discovery/{}/{}", device.protocol, device.id);
        let now = iso_now();
        let status_str = if device.is_online { "identified" } else { "unresponsive" };
        let payload = json!({
            "id": device.id,
            "deviceId": format!("{}:{}", device.protocol, device.id),
            "protocol": device.protocol,
            "family": device.family,
            "make": device.make,
            "model": device.model,
            "serial": device.serial,
            "firmware": device.firmware,
            "rawIdn": device.raw_idn,
            "resource": device.resource,
            "address": device.ip,
            "addresses": [device.ip],
            "ip": device.ip,
            "port": device.port,
            "status": status_str,
            "lastOnline": if device.is_online { Some(now.clone()) } else { None },
            "lastOffline": if !device.is_online { Some(now.clone()) } else { None },
            "lastDiscovered": now.clone(),
        });

        // 1. Primary discovery presence topic
        let _ = self
            .client
            .try_publish(&topic, QoS::AtLeastOnce, true, payload.to_string());

        // 2. Canonical topic with {proto}:{id} prefix
        let canon_topic = format!(
            "APK.audio/Discovery/{}/{}:{}",
            device.protocol, device.protocol, device.id
        );
        let _ = self
            .client
            .try_publish(&canon_topic, QoS::AtLeastOnce, true, payload.to_string());

        // 3. VISA System Protocols topic tree (for orchestrator & legacy consumers)
        if device.protocol == "visa" && !device.model.is_empty() && !device.serial.is_empty() {
            let base = format!(
                "APK.audio/System/Protocols/visa/Device/{}/{}/{}",
                device.family, device.model, device.serial
            );
            let _ = self.client.try_publish(
                format!("{base}/resource"),
                QoS::AtLeastOnce,
                true,
                device.resource.clone(),
            );
            let _ = self.client.try_publish(
                format!("{base}/raw_idn"),
                QoS::AtLeastOnce,
                true,
                device.raw_idn.clone(),
            );
            let _ = self.client.try_publish(
                format!("{base}/connected"),
                QoS::AtLeastOnce,
                true,
                if device.is_online { "1" } else { "0" },
            );
            let _ = self.client.try_publish(
                format!("{base}/status"),
                QoS::AtLeastOnce,
                true,
                status_str,
            );
        }

        // 4. Live discovery event log
        self.publish_event(
            &device.protocol,
            json!({
                "action": if device.is_online { "device_online" } else { "device_offline" },
                "deviceId": device.id,
                "model": device.model,
                "make": device.make,
                "serial": device.serial,
                "ip": device.ip,
                "port": device.port,
                "timestamp": now,
            }),
        );
    }

    /// Announce a death and erase every retained topic the corpse owned.
    ///
    /// Merciless on purpose: the retained tree is the answer to "what is on this
    /// network *now*", so a thing that stopped answering leaves nothing behind
    /// there. The death itself goes out as an ephemeral event on the protocol's
    /// `_event` stream and on `APK.audio/Discovery/_death`, for anyone who wants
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
        self.publish_event(&rec.protocol, payload);

        // Zero-length retained publish is the MQTT erase.
        for topic in &rec.topics {
            let _ = self
                .client
                .try_publish(topic.as_str(), QoS::AtLeastOnce, true, Vec::<u8>::new());
        }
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

    /// Publish counters to APK.audio/Discovery/_engine/_Counter and leaf sub-topics.
    pub fn publish_counters(&self, counters: &crate::state::DiscoveryCounters) {
        let base_topic = "APK.audio/Discovery/_engine/_Counter";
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
            "timestamp": now,
        });

        // 1. Publish retained JSON summary to APK.audio/Discovery/_engine/_Counter
        let _ = self
            .client
            .try_publish(base_topic, QoS::AtLeastOnce, true, payload.to_string());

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
            ("timestamp", now),
        ];

        for (sub, val) in fields {
            let topic = format!("{base_topic}/{sub}");
            let _ = self
                .client
                .try_publish(&topic, QoS::AtLeastOnce, true, val);
        }
    }
}


