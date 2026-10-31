// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Dante arm: the Dante controller's snapshots, routing and events, read
//! back off the bus.

use super::context::Ctx;
use crate::dante::DanteMsg;

pub(crate) fn on_dante(ctx: &Ctx, msg: DanteMsg) {
    let outcome = {
        let mut st = ctx.state.lock().unwrap();
        st.record_dante(msg)
    };
    if let Some(rec) = &outcome.death {
        ctx.reporter.report_death(rec);
    }
    if let Some(details) = outcome.announce {
        println!("🎛️  [DANTE] {}", details);
    }
    // A LIVE word from the controller about a device that is here
    // keeps Plugin-DANTE's idle timer honest — it is serving. It is
    // a TOUCH, never a launch: the words come from the plugin
    // itself, and a message that could start its own author would
    // let a stale publish resurrect a container the supervisor has
    // just buried. Launching stays with the wire (mDNS).
    if outcome.evidence {
        ctx.launcher.lock().unwrap().touch("dante");
    }
    // The flow tree follows every snapshot and routing change;
    // the diff publishes only what changed and erases what went.
    let flow_pubs = ctx.state.lock().unwrap().dante_flow_publications();
    ctx.reporter.publish_dante_flows(&flow_pubs);
    ctx.publish_counters();
}
