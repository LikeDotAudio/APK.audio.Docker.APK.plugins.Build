// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Plugin-RAVENNA's streams, presence documents and SDP sessions, and the RAVENNA tab.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::state::{now_secs, DiscoveryState};

/// One RAVENNA / AES67 stream as Plugin-RAVENNA describes it (`ravenna_bus.rs`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RavennaStreamEntry {
    /// The sanitized topic segments, as the plugin files them.
    pub host: String,
    pub stream: String,
    /// `format`, `destination`, `rtp_port`, `refclk`, … as last restated.
    pub fields: BTreeMap<String, String>,
    pub first_seen: u64,
    pub last_seen: u64,
}

impl DiscoveryState {
    pub fn record_ravenna_bus(&mut self, msg: crate::ravenna_bus::RavennaBusMsg) {
        use crate::ravenna_bus::RavennaBusMsg;
        let now = now_secs();
        match msg {
            RavennaBusMsg::Field { host, stream, key, value } => {
                let id = format!("{host}/{stream}");
                if !self.ravenna_streams.contains_key(&id) {
                    self.add_event("ravenna", "ravenna", &format!("RAVENNA stream: {stream} on {host}"),
                        serde_json::json!({"action": "ravenna_stream_seen", "host": host, "stream": stream}));
                }
                let entry = self.ravenna_streams.entry(id).or_insert_with(|| RavennaStreamEntry {
                    host,
                    stream,
                    fields: BTreeMap::new(),
                    first_seen: now,
                    last_seen: now,
                });
                entry.last_seen = now;
                entry.fields.insert(key, value);
            }
            RavennaBusMsg::HostPresence { host, topic } if topic.is_empty() => {
                self.ravenna_host_presence.remove(&host);
            }
            RavennaBusMsg::HostPresence { host, topic } => {
                self.ravenna_host_presence.insert(host, topic);
            }
            RavennaBusMsg::Presence { topic, doc: Some(doc) } => {
                self.ravenna_presence.insert(topic, doc);
            }
            RavennaBusMsg::Presence { topic, doc: None } => {
                self.ravenna_presence.remove(&topic);
            }
        }
        // A stream unsaid for ten TTLs is not coming back as the same row.
        self.ravenna_streams
            .retain(|_, s| now.saturating_sub(s.last_seen) <= crate::ravenna_bus::STREAM_TTL_SECS * 10);
    }

    /// Streams restated inside the TTL — what the tab and the badge call live,
    /// and what keeps Plugin-RAVENNA's idle timer honest.
    pub fn ravenna_live_streams(&self, now: u64) -> usize {
        self.ravenna_streams
            .values()
            .filter(|s| now.saturating_sub(s.last_seen) <= crate::ravenna_bus::STREAM_TTL_SECS)
            .count()
    }

    /// AES67 sessions known from their SDP, fetched over RTSP by Plugin-RAVENNA
    /// — what SAP would have announced. Shown on the SAP tab apart from the
    /// announcements actually heard on 239.255.255.255:9875.
    pub fn sdp_sessions_json(&self, now: u64) -> Vec<serde_json::Value> {
        let ttl = crate::ravenna_bus::STREAM_TTL_SECS;
        self.ravenna_streams
            .values()
            .map(|s| {
                serde_json::json!({
                    "session": s.fields.get("stream").cloned().unwrap_or_else(|| s.stream.clone()),
                    "host": s.host.replace("_local", ".local"),
                    "format": s.fields.get("format"),
                    "destination": s.fields.get("destination"),
                    "rtp_port": s.fields.get("rtp_port"),
                    "clock": s.fields.get("clock_domain"),
                    "via": "RTSP (RAVENNA)",
                    "last_seen": s.last_seen,
                    "live": now.saturating_sub(s.last_seen) <= ttl,
                })
            })
            .collect()
    }

    /// The RAVENNA tab: every stream, live first, each with its host's presence.
    pub fn ravenna_json(&self, now: u64) -> serde_json::Value {
        let ttl = crate::ravenna_bus::STREAM_TTL_SECS;
        let mut streams: Vec<&RavennaStreamEntry> = self.ravenna_streams.values().collect();
        streams.sort_by_key(|s| (now.saturating_sub(s.last_seen) > ttl, s.host.clone(), s.stream.clone()));
        let rows: Vec<serde_json::Value> = streams
            .iter()
            .map(|s| {
                let presence = self
                    .ravenna_host_presence
                    .get(&s.host)
                    .and_then(|t| self.ravenna_presence.get(t));
                serde_json::json!({
                    "host": s.host,
                    "stream": s.stream,
                    "fields": s.fields,
                    "live": now.saturating_sub(s.last_seen) <= ttl,
                    "first_seen": s.first_seen,
                    "last_seen": s.last_seen,
                    "presence": presence,
                })
            })
            .collect();
        let devices: Vec<serde_json::Value> = self
            .ravenna_presence
            .iter()
            .map(|(t, doc)| serde_json::json!({"topic": t, "presence": doc}))
            .collect();
        serde_json::json!({ "streams": rows, "devices": devices, "ttl_secs": ttl })
    }
}
