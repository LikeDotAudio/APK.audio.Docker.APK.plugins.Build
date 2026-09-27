// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Ptp arm: one PTP packet the sniffer heard.

use super::context::Ctx;
use crate::ptp::PtpDiscovered;
use serde_json::json;

pub(crate) fn on_ptp(ctx: &Ctx, ptp: PtpDiscovered) {
    let (reporter, state) = (&ctx.reporter, &ctx.state);
    let device_id = format!("ptp:{}", ptp.clock_identity);

    // ── 1. RECORD ALWAYS. The tally, the role and last_seen are
    // what the PTP tab and the liveness reaper read, and they must
    // see every packet.
    let update = {
        let mut st = state.lock().unwrap();
        st.record_ptp(&ptp)
    };

    // ── 2. ANNOUNCE ALMOST NEVER. A grandmaster sends eight Syncs a
    // second; two of them put 238 identical lines into a 100-entry
    // activity log between one sweep and the next, so the log of
    // what the engine was DOING held nothing but PTP and everything
    // else had already scrolled out of it. The packets are
    // ephemeral and their value is the aggregate — that the clock is
    // there, what role it plays, how many of each message it has
    // sent — all of which is on the clock entry and on the tab.
    // So: a new clock is news, a clock that changes role is news
    // (a follower that starts syncing has taken over a domain), and
    // the four hundred packets in between are a counter moving.
    if update.is_news() {
        println!(
            "🎯 [DISCOVERY] PTP clock {}: domain={}, clock={}, src={}:{} (first {})",
            if update.is_new { "found" } else { "changed role" },
            ptp.domain, ptp.clock_identity, ptp.source_ip, ptp.port, ptp.message_type
        );
        let mut st = state.lock().unwrap();
        let role = st
            .ptp_clocks
            .get(&format!("{}:{}", ptp.clock_identity, ptp.domain))
            .map(|c| c.role.clone())
            .unwrap_or_else(|| "unknown".to_string());
        st.add_event(
            "ptp",
            "ptp",
            &format!(
                "PTP clock {} on domain {} is the {} — {} from {}",
                ptp.clock_identity, ptp.domain, role, ptp.message_type, ptp.source_ip
            ),
            json!({"clock": ptp.clock_identity, "domain": ptp.domain,
                   "role": role, "source": ptp.source_ip,
                   "event": if update.is_new { "found" } else { "role_changed" }}),
        );
    }

    // ── 3. THE RETAINED DOC, ON A CLOCK OF ITS OWN. It says "this
    // exists" and rewriting it eight times a second says nothing a
    // rewrite every 30s does not — but it must keep being written,
    // because a retained topic is how anything not watching this
    // process knows the clock is still there.
    if update.presence_due {
        reporter.report_presence("ptp", &device_id, Some(&ptp.source_ip));
    }

    // 4. Auto-launch PTP plugin container if not running!
    ctx.auto_launch("ptp", &format!("PTP packet from {}", ptp.source_ip));

    ctx.publish_counters();
}
