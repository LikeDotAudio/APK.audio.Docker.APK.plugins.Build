// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! PTP clock types, and the role and profile rules read off their packets.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PtpClockEntry {
    pub clock_identity: String,
    pub domain: u8,
    /// The message type seen MOST RECENTLY. Kept because it is what the log
    /// line prints, and deliberately NOT what the role is decided from — see
    /// `messages` below.
    pub message_type: String,
    /// ⚠️ EVERY MESSAGE TYPE THIS CLOCK HAS SENT, AND HOW MANY OF EACH.
    ///
    /// The single `message_type` above is the last packet that happened to
    /// arrive, and a role cannot be read off it: a grandmaster that has just
    /// answered a Delay_Req reads `Delay_Resp` for that instant, and a follower
    /// that has never sent a Sync in its life reads `Delay_Req` forever. The
    /// table drew both as "a PTP clock" and drew the message beside them as
    /// though it were a property of the clock rather than of one packet.
    /// WHAT THE STANDARD SAYS, which is what `role` below is derived from:
    ///   · Sync (+ Follow_Up when two-step) is sent ONLY by the clock that is
    ///     currently master on that path. It is the distribution of time, and
    ///     it is the one unambiguous piece of evidence for "this is the leader".
    ///   · Announce is sent by a master-CAPABLE clock, advertising itself into
    ///     the Best Master Clock Algorithm. Announcing is standing for
    ///     election; syncing is holding office.
    ///   · Delay_Req / Pdelay_Req come from FOLLOWERS measuring path delay. A
    ///     clock that only ever sends these is a slave, and calling it a
    ///     grandmaster — as a flat list of "PTP Clocks Detected" does — is
    ///     backwards.
    pub messages: BTreeMap<String, u64>,
    /// `leader` | `announcer` | `follower` | `responder` | `unknown`.
    /// Derived from `messages` on every packet; see `ptp_role`.
    pub role: String,
    /// Follow_Up seen, so this domain is running TWO-STEP: the Sync carries no
    /// usable timestamp and the Follow_Up that chases it does.
    pub two_step: bool,
    /// When this clock's retained presence doc was last republished. PTP is a
    /// firehose — see `record_ptp` — and a retained topic rewritten eight times
    /// a second says nothing a topic rewritten twice a minute does not.
    #[serde(default)]
    pub last_announced: u64,
    pub version: u8,
    pub source_ip: String,
    pub port: u16,
    pub sequence_id: u16,
    pub first_seen: u64,
    pub last_seen: u64,
    /// WHAT KIND OF PTP, AND WHAT TIME IT SAYS — read off the packet on the
    /// first of each message type and every 100th after (`record_ptp`). A
    /// profile does not change packet to packet; checking now and then is
    /// enough, and parsing all of every Sync at eight a second is not.
    #[serde(default)]
    pub detail: PtpClockDetail,
}

/// The accumulated reading of one clock's packets. See `PtpClockEntry::detail`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PtpClockDetail {
    /// The profile this adds up to, e.g. "IEEE 1588 Default E2E profile".
    pub profile: String,
    /// "PTPv2 · IEEE 1588-2008", "PTPv1 · IEEE 1588-2002", …
    pub version_label: String,
    pub transport: String,
    pub transport_specific: u8,
    pub minor_version: u8,
    pub subdomain: Option<String>,
    /// "E2E" (Delay_Req/Resp) | "P2P" (Pdelay) | "".
    pub delay_mechanism: String,
    pub two_step: bool,
    pub ptp_timescale: bool,
    pub utc_offset_valid: bool,
    pub sync_log_interval: Option<i8>,
    pub announce_log_interval: Option<i8>,
    /// Inside AES67's permitted ranges (UDP, Sync 2^-4..2^1, Announce 2^0..2^4).
    pub aes67_compatible: Option<bool>,
    pub announce: Option<crate::ptp::AnnounceDataset>,
    pub v1_grandmaster: Option<crate::ptp::V1Grandmaster>,
    /// The time the clock last said, and when (host ms) it said it — the page
    /// ticks it forward from there.
    pub time: Option<PtpTime>,
    /// How many packets have been read in full, and when the last was.
    pub checks: u64,
    pub checked_at: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PtpTime {
    pub seconds: u64,
    pub nanoseconds: u32,
    pub received_at_ms: u64,
    /// Which message it came from (Follow_Up, Sync, Announce).
    pub from: String,
}

/// Name the profile from what the packets said. Inference, and the page says
/// so; the evidence (version, SDO, domain, rates, delay mechanism) is beside it.
pub fn ptp_profile(version: u8, domain: u8, d: &PtpClockDetail) -> String {
    if version == 1 {
        return "IEEE 1588-2002 (PTPv1)".to_string();
    }
    let base = if d.transport_specific == 1 {
        "gPTP · IEEE 802.1AS".to_string()
    } else if domain == 127 {
        "SMPTE ST 2059-2 (domain 127)".to_string()
    } else if domain == 0 && d.sync_log_interval == Some(-3) {
        "AES67 media profile".to_string()
    } else {
        match d.delay_mechanism.as_str() {
            "E2E" => "IEEE 1588 Default E2E profile".to_string(),
            "P2P" => "IEEE 1588 Default P2P profile".to_string(),
            _ => "IEEE 1588 Default profile".to_string(),
        }
    };
    if d.minor_version == 1 { format!("{base} · v2.1 (1588-2019)") } else { base }
}

/// What changed when a PTP packet arrived — and therefore what, if anything,
/// is worth SAYING about it.
///
/// ⚠️ PTP IS A FIREHOSE AND MOST OF IT IS NOT NEWS. A grandmaster on this bench
/// sends a Sync roughly eight times a second; two of them were producing 238
/// Syncs between one sweep and the next. Every single packet used to print a
/// line, publish an MQTT event, append to the Live Activity Log and rewrite a
/// retained presence document — so the log a person opens to see what the
/// engine is DOING was several hundred identical lines of "PTP Sync packet",
/// and anything else that happened was pushed off the end of a 100-entry ring.
/// The traffic is ephemeral and its value is entirely in the AGGREGATE: that
/// the clock is there, what role it is playing, and how many of each message
/// it has sent. All three live in the clock entry and are on the PTP tab.
/// So a packet is recorded ALWAYS and announced only when it is news.
#[derive(Debug, Clone, Copy)]
pub struct PtpUpdate {
    /// First time this clock has been heard on this domain.
    pub is_new: bool,
    /// Its role changed — a follower that started syncing, most usefully.
    pub role_changed: bool,
    /// Its retained presence doc is older than the refresh interval.
    pub presence_due: bool,
}

impl PtpUpdate {
    /// Worth a log line and an event. Everything else is a counter moving.
    pub fn is_news(&self) -> bool {
        self.is_new || self.role_changed
    }
}

/// How often a clock's retained presence document is rewritten, however many
/// packets arrive in between.
pub const PTP_PRESENCE_REFRESH_SECS: u64 = 30;

/// What a clock IS, from every message type it has been heard sending.
///
/// Ordered by strength of evidence, strongest first — a clock that both
/// announces and syncs is a leader, not an announcer.
pub fn ptp_role(messages: &BTreeMap<String, u64>) -> &'static str {
    let seen = |name: &str| messages.get(name).copied().unwrap_or(0) > 0;
    if seen("Sync") {
        // Holding office: it is distributing time on this domain right now.
        "leader"
    } else if seen("Announce") {
        // Standing for election, or master on a path we cannot see the Sync of.
        "announcer"
    } else if seen("Delay_Resp") || seen("Pdelay_Resp") || seen("Pdelay_Resp_Follow_Up") {
        // Answering delay measurements is master-side behaviour, but a
        // responder we have never heard Sync from is not something to draw as
        // the grandmaster of a domain.
        "responder"
    } else if seen("Delay_Req") || seen("Pdelay_Req") {
        // Asking for path delay is what a SLAVE does.
        "follower"
    } else {
        "unknown"
    }
}
