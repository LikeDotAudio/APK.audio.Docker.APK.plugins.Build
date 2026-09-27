// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! 3. Read back what Docker really thinks of every plugin we
//!    believe is running, and execute the dead ones.

use super::super::context::Ctx;
use serde_json::json;

pub(super) fn read_back(ctx: &Ctx) {
    let watchdog_events = ctx.launcher.lock().unwrap().watchdog();
    for ev in watchdog_events {
        ctx.reporter.publish_lifecycle(
            &ev.service_name,
            &ev.container_name,
            ev.action,
            &ev.reason,
        );
        let mut st = ctx.state.lock().unwrap();
        st.add_event(
            if ev.action == "died" { "death" } else { "launcher" },
            &ev.service_name,
            &format!("Container {} {} ({})", ev.container_name, ev.action, ev.reason),
            json!({"service": ev.service_name, "action": ev.action, "container": ev.container_name}),
        );
    }
}
