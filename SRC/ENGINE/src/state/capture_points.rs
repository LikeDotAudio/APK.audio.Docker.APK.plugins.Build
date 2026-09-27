// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The capture-point view and the sweep panel's JSON.

use crate::ping::PING_TTL_SECS;
use crate::state::{now_secs, DiscoveryState};

impl DiscoveryState {
    /// The capture-point view: devices and points derived from the bus copy,
    /// Plugin-PING's reachability, and any check a person asked for since.
    pub fn capture_view(&self) -> crate::capture::View {
        let now = now_secs();
        let pinged = |ip: &str| {
            self.ping_hosts.get(ip).map(|e| now.saturating_sub(e.last_seen) <= PING_TTL_SECS)
        };
        let mut v = crate::capture::derive(&self.capture_tree, now, &pinged);
        for p in v.points.iter_mut() {
            if let Some((alive, at, how)) = self.capture_checks.get(&p.id) {
                // A check newer than anything the bus said wins.
                if p.last_live.is_none_or(|l| *at >= l) {
                    p.status = if *alive { "online" } else { "offline" }.to_string();
                    p.verdict = how.clone();
                }
            }
        }
        v
    }

    /// The discovery sweep, as the capture-point panel draws it — the ENGINE's
    /// sweep: its count, when it last finished and next runs, and what the
    /// derived points add up to. The shape `SweepStatus.jsx` reads.
    pub fn sweep_status_json(&self) -> serde_json::Value {
        let now = now_secs();
        let v = self.capture_view();
        let count = |s: &str| v.points.iter().filter(|p| p.status == s).count();
        let boxes: std::collections::BTreeSet<&str> =
            v.devices.iter().filter_map(|d| d.address.as_deref()).collect();
        // Of those addresses, the ones Plugin-PING has heard answer inside its TTL.
        let checked = boxes
            .iter()
            .filter(|ip| self.ping_hosts.get(**ip).is_some_and(|e| now.saturating_sub(e.last_seen) <= PING_TTL_SECS))
            .count();
        let next_at = self.last_sweep_at.map(|t| t + self.circling_interval_secs);
        serde_json::json!({
            "by": "apk-discovery-engine",
            "state": if self.sweep_in_progress { "validating" } else if self.sweep_count == 0 { "starting" } else { "idle" },
            "sweep": self.sweep_count,
            "interval_s": self.circling_interval_secs,
            "finished_at": self.last_sweep_at,
            "next_at": next_at,
            "devices": v.devices.len(),
            "points": v.points.len(),
            "online": count("online"),
            "offline": count("offline"),
            "unasked": count("unknown") + count("stale"),
            "boxes": boxes.len(),
            "checked": checked,
            "categories": v.categories.len(),
            "topics": v.topics,
            "changed": [],
            "note": "",
            "now": now,
        })
    }
}
