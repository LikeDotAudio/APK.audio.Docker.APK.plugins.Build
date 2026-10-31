// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Folding a sniffed PTP packet or a Plugin-PTP leaf into the clock maps.

use std::collections::BTreeMap;

use crate::ptp::PtpDiscovered;
use crate::state::lifecycle::{say_field, PluginPtpClock};
use crate::state::{now_secs, ptp_profile, ptp_role, DiscoveryState, PtpClockDetail, PtpClockEntry, PtpTime, PtpUpdate, PTP_PRESENCE_REFRESH_SECS};

impl DiscoveryState {
    pub fn record_ptp(&mut self, ptp: &PtpDiscovered) -> PtpUpdate {
        let now = now_secs();
        let key = format!("{}:{}", ptp.clock_identity, ptp.domain);
        let (entry, seen) = self.ptp_clocks.see_with(key, || PtpClockEntry {
            clock_identity: ptp.clock_identity.clone(),
            domain: ptp.domain,
            message_type: ptp.message_type.clone(),
            messages: BTreeMap::new(),
            role: "unknown".to_string(),
            two_step: false,
            last_announced: 0,
            version: ptp.version,
            source_ip: ptp.source_ip.clone(),
            port: ptp.port,
            sequence_id: ptp.sequence_id,
            first_seen: now,
            last_seen: now,
            detail: PtpClockDetail::default(),
        });
        let is_new = seen.news;
        entry.last_seen = now;
        entry.message_type = ptp.message_type.clone();
        entry.sequence_id = ptp.sequence_id;
        // THE TALLY IS THE RECORD; the role is read back off it every time, so
        // a clock that starts syncing is promoted on the packet that proves it
        // rather than whenever something remembers to re-evaluate.
        *entry.messages.entry(ptp.message_type.clone()).or_insert(0) += 1;
        if ptp.message_type == "Follow_Up" {
            entry.two_step = true;
        }
        // ── THE FULL READ, on the 1st, 101st, 201st… packet of each type.
        let nth = entry.messages.get(&ptp.message_type).copied().unwrap_or(0);
        if nth % 100 == 1 && !ptp.raw.is_empty() {
            let pd = crate::ptp::parse_detail(&ptp.raw, ptp.version);
            let d = &mut entry.detail;
            d.checks += 1;
            d.checked_at = now;
            d.transport_specific = pd.transport_specific;
            d.minor_version = pd.minor_version;
            if pd.subdomain.is_some() {
                d.subdomain = pd.subdomain.clone();
            }
            if matches!(ptp.message_type.as_str(), "Sync" | "Follow_Up") {
                d.two_step |= pd.two_step || ptp.message_type == "Follow_Up";
            }
            if ptp.message_type == "Sync" && pd.log_interval.is_some() {
                d.sync_log_interval = pd.log_interval;
            }
            if let Some(a) = pd.announce {
                d.announce_log_interval = pd.log_interval;
                d.ptp_timescale = pd.ptp_timescale;
                d.utc_offset_valid = pd.utc_offset_valid;
                d.announce = Some(a);
            }
            if let Some(g) = pd.v1_grandmaster {
                d.sync_log_interval = Some(g.sync_interval);
                d.v1_grandmaster = Some(g);
            }
            if let Some((seconds, nanoseconds)) = pd.timestamp {
                // A Follow_Up is the precise one; a coarser source does not
                // replace it.
                let better = d.time.as_ref().map(|t| t.from != "Follow_Up" || ptp.message_type == "Follow_Up").unwrap_or(true);
                if better {
                    let ms = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|x| x.as_millis() as u64)
                        .unwrap_or(0);
                    d.time = Some(PtpTime { seconds, nanoseconds, received_at_ms: ms, from: ptp.message_type.clone() });
                }
            }
        }
        {
            let seen = |k: &str| entry.messages.get(k).copied().unwrap_or(0) > 0;
            let (e2e, p2p) = (seen("Delay_Req") || seen("Delay_Resp"), seen("Pdelay_Req") || seen("Pdelay_Resp"));
            let d = &mut entry.detail;
            d.version_label = match (ptp.version, d.minor_version) {
                (1, _) => "PTPv1 · IEEE 1588-2002".to_string(),
                (_, 1) => "PTPv2.1 · IEEE 1588-2019".to_string(),
                _ => "PTPv2 · IEEE 1588-2008".to_string(),
            };
            d.transport = "UDP/IPv4 · 319/320".to_string();
            d.delay_mechanism = if p2p { "P2P" } else if e2e { "E2E" } else { "" }.to_string();
            d.aes67_compatible = (ptp.version == 2 && d.transport_specific == 0).then(|| {
                d.sync_log_interval.is_none_or(|v| (-4..=1).contains(&v))
                    && d.announce_log_interval.is_none_or(|v| (0..=4).contains(&v))
            });
            d.profile = ptp_profile(ptp.version, ptp.domain, d);
        }
        let was = std::mem::replace(&mut entry.role, ptp_role(&entry.messages).to_string());
        let role_changed = !is_new && was != entry.role;
        let presence_due =
            now.saturating_sub(entry.last_announced) >= PTP_PRESENCE_REFRESH_SECS;
        if presence_due {
            entry.last_announced = now;
        }
        self.note_seen(&seen, "heard on PTP again");
        PtpUpdate { is_new, role_changed, presence_due }
    }

    /// One leaf of a clock Plugin-PTP heard. A REPORTED thing: it is on the
    /// table from its `clock_id`, leaves it when Plugin-PTP retracts that
    /// (`reason` names the agent), and otherwise dies when Plugin-PTP stops
    /// restating it (PTP_PLUGIN_TTL_SECS) or with Plugin-PTP itself
    /// (`reap_reported`). Returns the death it caused, already buried.
    pub fn record_ptp_bus(&mut self, leaf: crate::ptp_bus::PtpLeaf) -> Option<crate::state::DeathRecord> {
        let now = now_secs();
        if leaf.leaf == "clock_id" && leaf.value.is_empty() {
            let death = self.ptp_plugin_clocks.retract(&leaf.seg, now, "Plugin-PTP retracted the clock".to_string())?;
            return self.bury(vec![death]).pop();
        }
        if leaf.leaf != "clock_id" && !self.ptp_plugin_clocks.contains_key(&leaf.seg) {
            // A leaf of a clock not yet named: nothing to hold it on.
            return None;
        }
        let seg = leaf.seg.clone();
        let (entry, seen) = self.ptp_plugin_clocks.see_with(leaf.seg, || PluginPtpClock {
            seg,
            leaves: BTreeMap::new(),
            first_seen: now,
            last_seen: now,
        });
        entry.last_seen = now;
        say_field(&mut entry.leaves, leaf.leaf, leaf.value);
        self.note_seen(&seen, "Plugin-PTP restates it again");
        None
    }
}
