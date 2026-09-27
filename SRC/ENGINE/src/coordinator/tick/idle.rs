// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! 4. Check for idle plugins to reap — quiet is not dead, so
//!    these are stopped politely and kept on disk.
//!    NOT WHILE THE BUS IS DOWN OR JUST BACK: quiet then is the
//!    broker's, not the plugin's.

use super::super::context::Ctx;
use crate::{bus_reader, state};
use serde_json::json;

pub(super) fn reap_idle(ctx: &Ctx) {
    let bus_steady = bus_reader::is_steady(state::now_secs());
    let stopped = if bus_steady { ctx.launcher.lock().unwrap().reap_idle() } else { Vec::new() };
    for ev in stopped {
        ctx.reporter.publish_lifecycle(&ev.service_name, &ev.container_name, ev.action, &ev.reason);
        let mut st = ctx.state.lock().unwrap();
        st.add_event("launcher", &ev.service_name, &format!("Idle container {} stopped ({})", ev.container_name, ev.reason), json!({"service": ev.service_name, "action": ev.action}));
    }
}
