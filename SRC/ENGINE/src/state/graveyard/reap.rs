// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Declaring every silent entry dead and recording it.

use crate::state::{iso_now, now_secs, DeathRecord, DiscoveryState};

impl DiscoveryState {
    /// Sweep every live map and execute whatever has stopped answering.
    ///
    /// Returns one [`DeathRecord`] per entry removed. Each carries the retained
    /// topics the caller must erase and, where it was the last of its kind, the
    /// supervised plugin that has just been orphaned.
    pub fn reap_dead(&mut self) -> Vec<DeathRecord> {
        let now = now_secs();
        let ttl = self.presence_ttl();
        let device_ttl = self.device_ttl();
        let mut records: Vec<DeathRecord> = Vec::new();

        // ── mDNS services ───────────────────────────────────────────────────
        let dead_mdns: Vec<String> = self
            .mdns_services
            .iter()
            .filter(|(_, e)| now.saturating_sub(e.last_seen) > ttl)
            .map(|(k, _)| k.clone())
            .collect();
        for key in dead_mdns {
            if let Some(e) = self.mdns_services.remove(&key) {
                let silent = now.saturating_sub(e.last_seen);
                records.push(DeathRecord {
                    id: key,
                    kind: "mdns".to_string(),
                    protocol: e.plugin_token.clone(),
                    label: format!("{} ({})", e.device_name, e.service_type),
                    ip: e.source_ip.clone(),
                    first_seen: e.first_seen,
                    last_seen: e.last_seen,
                    died_at: now,
                    iso_died: iso_now(),
                    silent_secs: silent,
                    reason: format!("no mDNS announcement for {silent}s (TTL {ttl}s)"),
                    topics: vec![format!(
                        "APK.audio/Discovery/{}/{}",
                        e.plugin_token, e.device_name
                    )],
                    orphaned_service: None,
                });
            }
        }

        // ── PTP clocks ──────────────────────────────────────────────────────
        let dead_ptp: Vec<String> = self
            .ptp_clocks
            .iter()
            .filter(|(_, e)| now.saturating_sub(e.last_seen) > ttl)
            .map(|(k, _)| k.clone())
            .collect();
        for key in dead_ptp {
            if let Some(e) = self.ptp_clocks.remove(&key) {
                let silent = now.saturating_sub(e.last_seen);
                records.push(DeathRecord {
                    id: key,
                    kind: "ptp".to_string(),
                    protocol: "ptp".to_string(),
                    label: format!("clock {} (domain {})", e.clock_identity, e.domain),
                    ip: e.source_ip.clone(),
                    first_seen: e.first_seen,
                    last_seen: e.last_seen,
                    died_at: now,
                    iso_died: iso_now(),
                    silent_secs: silent,
                    reason: format!("no PTP packet for {silent}s (TTL {ttl}s)"),
                    topics: vec![format!(
                        "APK.audio/Discovery/ptp/ptp:{}",
                        e.clock_identity
                    )],
                    orphaned_service: None,
                });
            }
        }

        // ── SAP sessions ────────────────────────────────────────────────────
        let dead_sap: Vec<String> = self
            .sap_sessions
            .iter()
            .filter(|(_, e)| now.saturating_sub(e.last_seen) > ttl)
            .map(|(k, _)| k.clone())
            .collect();
        for key in dead_sap {
            if let Some(e) = self.sap_sessions.remove(&key) {
                let silent = now.saturating_sub(e.last_seen);
                records.push(DeathRecord {
                    id: key,
                    kind: "sap".to_string(),
                    protocol: "sap".to_string(),
                    label: format!("session '{}'", e.session_name),
                    ip: e.source_ip.clone(),
                    first_seen: e.first_seen,
                    last_seen: e.last_seen,
                    died_at: now,
                    iso_died: iso_now(),
                    silent_secs: silent,
                    reason: format!("no SAP announcement for {silent}s (TTL {ttl}s)"),
                    topics: vec![format!("APK.audio/Discovery/sap/sap:{}", e.source_ip)],
                    orphaned_service: None,
                });
            }
        }

        // ── Actively probed devices ─────────────────────────────────────────
        let dead_devices: Vec<String> = self
            .devices
            .iter()
            .filter(|(_, d)| now.saturating_sub(d.last_seen) > device_ttl)
            .map(|(k, _)| k.clone())
            .collect();
        for key in dead_devices {
            if let Some(d) = self.devices.remove(&key) {
                let silent = now.saturating_sub(d.last_seen);
                // The one presence topic this device owns, named by the D2
                // contract — the same derivation `report_device` publishes
                // under, so a death erases exactly what a sighting wrote. It
                // used to list two guessed spellings, which is the same bug
                // seen from the other end.
                // Only the presence topic: the VISA device tree is the
                // hunter's, and this engine no longer writes into it.
                let topics = vec![format!(
                    "APK.audio/Discovery/{}/{}",
                    d.protocol,
                    crate::reporter::presence_device_id(&d)
                )];
                records.push(DeathRecord {
                    id: key,
                    kind: "device".to_string(),
                    protocol: d.protocol.clone(),
                    label: format!("{} {}", d.make, d.model).trim().to_string(),
                    ip: d.ip.clone(),
                    first_seen: d.first_seen,
                    last_seen: d.last_seen,
                    died_at: now,
                    iso_died: iso_now(),
                    silent_secs: silent,
                    reason: format!(
                        "unreachable at {}:{} for {silent}s (TTL {device_ttl}s)",
                        d.ip, d.port
                    ),
                    topics,
                    orphaned_service: None,
                });
            }
        }

        // ── Dante devices ───────────────────────────────────────────────────
        // Two ways to die: the controller SAID it left (`online:false`), or
        // nothing — bus, mDNS, PTP — has vouched for it inside `dante_ttl`.
        let dante_ttl = self.dante_ttl();
        let dead_dante: Vec<(String, u64, String)> = self
            .dante_devices
            .iter()
            .filter_map(|(k, e)| {
                let fresh = self.dante_freshness(e);
                let silent = now.saturating_sub(fresh);
                if !e.online {
                    let why = if e.left_reported_live {
                        "the Dante controller reported it left (online:false)".to_string()
                    } else {
                        "its retained snapshot says offline and no running controller confirmed it".to_string()
                    };
                    Some((k.clone(), fresh, why))
                } else if silent > dante_ttl {
                    Some((
                        k.clone(),
                        fresh,
                        format!("no Dante evidence (controller, mDNS or PTP) for {silent}s (TTL {dante_ttl}s)"),
                    ))
                } else {
                    None
                }
            })
            .collect();
        // Only a departure a RUNNING controller reported may orphan the plugin.
        let mut dante_departures: std::collections::HashSet<String> = std::collections::HashSet::new();
        for (key, fresh, reason) in dead_dante {
            if let Some(e) = self.dante_devices.remove(&key) {
                if e.left_reported_live {
                    dante_departures.insert(key.clone());
                }
                // The death erases its flow topics with the rest; forget them
                // here so the next flow diff does not erase them a second time.
                for t in e.flow_topics() {
                    self.dante_published_flows.remove(&t);
                }
                records.push(DeathRecord {
                    id: key,
                    kind: "dante".to_string(),
                    protocol: "dante".to_string(),
                    label: {
                        let what = format!("{} {}", e.manufacturer, e.model).trim().to_string();
                        if what.is_empty() {
                            format!("Dante device '{}'", e.name)
                        } else {
                            format!("Dante device '{}' ({what})", e.name)
                        }
                    },
                    ip: e.primary_address().unwrap_or("").to_string(),
                    first_seen: e.first_seen,
                    last_seen: fresh,
                    died_at: now,
                    iso_died: iso_now(),
                    silent_secs: now.saturating_sub(fresh),
                    reason,
                    topics: e.owned_topics(),
                    orphaned_service: None,
                });
            }
        }

        // ── Who is now serving nothing? See `mark_orphans`.
        self.mark_orphans(&mut records, &dante_departures);

        // ── Record them ─────────────────────────────────────────────────────
        for rec in &records {
            self.deaths_total += 1;
            self.add_event(
                "death",
                &rec.protocol,
                &format!("DIED: {} [{}] — {}", rec.label, rec.ip, rec.reason),
                serde_json::json!({
                    "action": "death",
                    "kind": rec.kind,
                    "id": rec.id,
                    "ip": rec.ip,
                    "silent_secs": rec.silent_secs,
                    "topics_erased": rec.topics,
                    "orphaned_service": rec.orphaned_service,
                }),
            );
        }
        for rec in records.iter().cloned() {
            self.deaths.insert(0, rec);
        }
        if self.deaths.len() > 50 {
            self.deaths.truncate(50);
        }

        records
    }
}
