// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Serial arm: one sysfs reading of this machine's serial ports and USB bus.

use super::context::Ctx;
use crate::serial::{self, SerialScan};
use crate::state;
use serde_json::json;

pub(crate) fn on_serial(ctx: &Ctx, scan: SerialScan) {
    let (reporter, state, launcher) = (&ctx.reporter, &ctx.state, &ctx.launcher);
    let port_names: Vec<String> = scan.ports.iter().map(|p| p.name.clone()).collect();
    let changes = state.lock().unwrap().record_serial(scan);

    for p in &changes.plugged_ports {
        println!("🔌 [SERIAL] port present: {}", state::serial_label(p));
        reporter.report_presence(serial::SERVICE, &state::topic_segment(&state::serial_port_key(p)), None);
    }
    for d in &changes.plugged_usb {
        reporter.report_presence("usb", &state::topic_segment(&d.key), None);
    }
    for rec in &changes.deaths {
        println!("🔌 [SERIAL] unplugged: {}", rec.label);
        reporter.report_death(rec);
        if let Some(service) = &rec.orphaned_service {
            if let Some(ev) = launcher.lock().unwrap().on_source_death(service, &format!("last serial port unplugged: {}", rec.label)) {
                reporter.publish_lifecycle(&ev.service_name, &ev.container_name, ev.action, &ev.reason);
                state.lock().unwrap().add_event(
                    "launcher",
                    &ev.service_name,
                    &format!("Executed container {} ({})", ev.container_name, ev.reason),
                    json!({"service": ev.service_name, "action": ev.action}),
                );
            }
        }
    }

    // A PORT PRESENT IS THE TRAFFIC. Every scan that finds one keeps
    // Plugin-SERIAL_COM up (and raises it if it is not); a machine
    // with no ports never starts it.
    if !port_names.is_empty() {
        ctx.auto_launch(serial::SERVICE, &format!("serial port(s) present: {}", port_names.join(", ")));
    }

    if !changes.is_empty() {
        ctx.publish_counters();
    }
}
