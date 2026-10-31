// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The three handles every handler shares, and the two moves the traffic
//! arms all make.

use crate::launcher::Launcher;
use crate::reporter::Reporter;
use crate::state::DiscoveryState;
use serde_json::json;
use std::sync::{Arc, Mutex};

pub(crate) struct Ctx {
    pub state: Arc<Mutex<DiscoveryState>>,
    pub launcher: Arc<Mutex<Launcher>>,
    pub reporter: Arc<Reporter>,
}

impl Ctx {
    /// Read the counters and publish them.
    pub(crate) fn publish_counters(&self) {
        let counters = self.state.lock().unwrap().get_counters();
        self.reporter.publish_counters(&counters);
    }

    /// ── EXCITEMENT (rule book, stage 2): a thing of `service` was seen, or
    /// something that raises it holds (an always-on listener, a kernel MIDI
    /// device). Raise its plugin if it is not up, and if that launched
    /// anything, publish the lifecycle, refresh the plugin snapshot and log it
    /// under `service`. The one hook: no arm launches a plugin any other way.
    pub(crate) fn excite(&self, service: &str, reason: &str) {
        let ev_opt = self.launcher.lock().unwrap().on_traffic_seen(service, reason);
        if let Some(ev) = ev_opt {
            self.reporter.publish_lifecycle(&ev.service_name, &ev.container_name, ev.action, &ev.reason);
            let plugins = self.launcher.lock().unwrap().status_snapshot();
            let mut st = self.state.lock().unwrap();
            st.plugins = plugins;
            st.add_event("launcher", service, &format!("Auto-launched container {} triggered by {}", ev.container_name, ev.reason), json!({"service": ev.service_name, "action": ev.action}));
        }
    }
}
