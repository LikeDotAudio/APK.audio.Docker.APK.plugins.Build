// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The dead: erase what stopped answering, and execute the plugins it
//! orphaned.

use super::super::context::Ctx;
use serde_json::json;

/// 1. Execute everything that has stopped answering. Each death
///    erases the corpse's retained topics from the broker, so the
///    tree only ever describes what is actually on the wire.
pub(super) fn reap_dead(ctx: &Ctx) -> Vec<crate::state::DeathRecord> {
    let (reporter, state) = (&ctx.reporter, &ctx.state);
    let deaths = {
        let mut st = state.lock().unwrap();
        st.reap_dead()
    };
    for rec in &deaths {
        println!(
            "💀 [REAPER] {} {} [{}] silent {}s — dead, erasing {} retained topic(s)",
            rec.kind,
            rec.label,
            rec.ip,
            rec.silent_secs,
            rec.topics.len()
        );
        reporter.report_death(rec);
    }
    // A Dante death erased its flow topics above; the summary
    // (and any flow the death did not own) still has to follow.
    if deaths.iter().any(|d| d.kind == "dante") {
        let flow_pubs = state.lock().unwrap().dante_flow_publications();
        reporter.publish_dante_flows(&flow_pubs);
    }
    deaths
}

/// 2. A plugin whose last source just died has nothing left to
///    serve: blow the container up now rather than waiting out
///    the idle timer.
pub(super) fn execute_orphans(ctx: &Ctx, deaths: &[crate::state::DeathRecord]) {
    for rec in deaths {
        if let Some(service) = &rec.orphaned_service {
            let ev_opt = ctx.launcher.lock().unwrap().on_source_death(
                service,
                &format!("last {} source died: {}", rec.kind, rec.label),
            );
            if let Some(ev) = ev_opt {
                ctx.reporter.publish_lifecycle(
                    &ev.service_name,
                    &ev.container_name,
                    ev.action,
                    &ev.reason,
                );
                let mut st = ctx.state.lock().unwrap();
                st.add_event(
                    "launcher",
                    &ev.service_name,
                    &format!("Executed container {} ({})", ev.container_name, ev.reason),
                    json!({"service": ev.service_name, "action": ev.action}),
                );
            }
        }
    }
}
