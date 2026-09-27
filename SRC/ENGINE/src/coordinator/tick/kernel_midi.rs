// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! 3b. A MIDI device in the kernel is MIDI traffic: raise the
//!     bridge (or keep it up). A launch through the grave like
//!     any other wire; the plugin never raises itself.

use super::super::context::Ctx;
use serde_json::json;

/// Every ALSA raw-MIDI device the kernel has, from sysfs — `midiC4D0` is card
/// 4, device 0. What raises Plugin-MIDI for a USB keyboard, which never says
/// anything on mDNS. Read, never opened.
fn midi_devices_present() -> Vec<String> {
    let root = std::env::var("APK_SYS_SOUND").unwrap_or_else(|_| "/sys/class/sound".to_string());
    let mut found: Vec<String> = std::fs::read_dir(root)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| n.starts_with("midiC"))
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
}

pub(super) fn raise_if_present(ctx: &Ctx) {
    let midi = midi_devices_present();
    if !midi.is_empty() {
        let ev_opt = ctx.launcher.lock().unwrap().on_traffic_seen("midi", &format!("ALSA MIDI device present: {}", midi.join(", ")));
        if let Some(ev) = ev_opt {
            ctx.reporter.publish_lifecycle(&ev.service_name, &ev.container_name, ev.action, &ev.reason);
            ctx.state.lock().unwrap().add_event("launcher", "midi", &format!("Auto-launched container {} triggered by {}", ev.container_name, ev.reason), json!({"service": ev.service_name, "action": ev.action}));
        }
    }
}
