// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! PTP rows the UDP sniffer did not hear: Plugin-PTP's, and the clocks stream SDPs name.

use std::collections::BTreeMap;

use crate::state::{now_secs, ptp_role, DiscoveryState};

/// "Pdelay_Req ×81, Sync ×3" → {Pdelay_Req: 81, Sync: 3}.
pub fn parse_messages(text: &str) -> BTreeMap<String, u64> {
    text.split(',')
        .filter_map(|part| {
            let (name, n) = part.trim().split_once('×')?;
            Some((name.trim().to_string(), n.trim().parse().ok()?))
        })
        .collect()
}

/// A clock identity with the separators taken out and upper-cased, so
/// `00:0A:92:FF:FE:01:56:A3`, `00-0A-92-…` and `000a92…` compare equal.
pub fn norm_identity(id: &str) -> String {
    id.chars().filter(|c| c.is_ascii_hexdigit()).collect::<String>().to_ascii_uppercase()
}

impl DiscoveryState {
    /// Plugin-PTP's clocks in the shape the PTP table draws, minus any the
    /// engine's own UDP sniffer already has. A row is on the table only while
    /// its record's proof is inside Plugin-PTP's window (`reported.rs`), which
    /// writes `last_online = -1` (heard now, per `apkaudio_contracts::presence`).
    pub fn ptp_plugin_rows(&self) -> Vec<serde_json::Value> {
        let own: std::collections::HashSet<String> =
            self.ptp_clocks.values().map(|c| norm_identity(&c.clock_identity)).collect();
        self.ptp_plugin_clocks
            .values()
            .filter_map(|c| {
                let (l, last_seen) = (&c.leaves, &c.last_seen);
                let id = l.get("clock_id")?;
                if own.contains(&norm_identity(id)) {
                    return None;
                }
                let messages = parse_messages(l.get("messages").map(String::as_str).unwrap_or(""));
                let alive = l.get("last_online").map(|v| v == "-1").unwrap_or(false);
                Some(serde_json::json!({
                    "clock_identity": id,
                    "domain": l.get("domain").and_then(|d| d.parse::<u8>().ok()).unwrap_or(0),
                    "role": ptp_role(&messages),
                    "messages": messages,
                    "source_ip": "L2 · Plugin-PTP",
                    "port": l.get("port").and_then(|p| p.parse::<u16>().ok()),
                    "last_seen": last_seen,
                    "alive": alive, "dying": false, "untrusted": false,
                    "expires_in_secs": self.agents.reported_ttl("ptp").saturating_sub(now_secs().saturating_sub(*last_seen)),
                    "via": "Plugin-PTP (Layer 2 / gPTP)",
                    // Layer 2 with peer delay is gPTP's shape; the plugin does
                    // not publish the SDO byte, so this is read from transport.
                    "detail": {
                        "profile": "gPTP · IEEE 802.1AS",
                        "version_label": "PTPv2 · IEEE 1588-2008",
                        "transport": "Ethernet L2 · 0x88F7 (01:80:C2:00:00:0E)",
                        "delay_mechanism": if messages.contains_key("Pdelay_Req") || messages.contains_key("Pdelay_Resp") { "P2P" } else { "" },
                        "two_step": messages.contains_key("Follow_Up"),
                        "inferred_from": "Layer-2 transport (Plugin-PTP)",
                    },
                }))
            })
            .collect()
    }

    /// PTP clocks the streams NAME, read from each SDP's `a=ts-refclk`
    /// (`ptp=IEEE1588-2008:00-07-F5-FF-FE-42-06-A2:44`): a grandmaster and a
    /// domain per distinct pair, with the streams that follow it. Not heard —
    /// described. The PTP tab shows them apart from the clocks the sniffer
    /// heard, so a wire that carries no PTP to this host still says which
    /// clock the audio on it is locked to.
    pub fn sdp_clocks_json(&self, now: u64) -> Vec<serde_json::Value> {
        let ttl = crate::state::wires::ravenna::STREAM_TTL_SECS;
        let mut by: BTreeMap<(String, String, String), (Vec<String>, u64, bool)> = BTreeMap::new();
        for s in self.ravenna_streams.values() {
            let Some(refclk) = s.fields.get("refclk") else { continue };
            let Some(rest) = refclk.strip_prefix("ptp=") else { continue };
            let mut parts = rest.split(':');
            let version = parts.next().unwrap_or("").to_string();
            let identity = parts.next().unwrap_or("").to_string();
            let domain = parts.next().unwrap_or("").to_string();
            if identity.is_empty() {
                continue;
            }
            let e = by.entry((identity, domain, version)).or_insert((Vec::new(), 0, false));
            e.0.push(format!("{} / {}", s.host.replace("_local", ".local"), s.stream));
            e.1 = e.1.max(s.last_seen);
            e.2 |= now.saturating_sub(s.last_seen) <= ttl;
        }
        by.into_iter()
            .map(|((identity, domain, version), (streams, last_seen, live))| {
                serde_json::json!({
                    "clock_identity": identity, "domain": domain, "version": version,
                    "streams": streams, "last_seen": last_seen, "live": live,
                    "heard": self.ptp_clocks.values().map(|c| c.clock_identity.clone())
                        .chain(self.ptp_plugin_clocks.values().filter_map(|c| c.leaves.get("clock_id").cloned()))
                        .any(|c| norm_identity(&c) == norm_identity(&identity)),
                })
            })
            .collect()
    }
}
