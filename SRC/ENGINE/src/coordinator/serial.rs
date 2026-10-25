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

    // NO PRESENCE DOCUMENT for a port or a USB device. The engine used to
    // write `Discovery/serial_com/{port}` and `Discovery/usb/{key}`; nothing
    // links to them (no hunter publishes an identity naming them) and nothing
    // reads them by name, so they were fifteen standing orphans on this bench
    // and fodder for NODE.BareMetal's launcher (apk-usb-* containers for root
    // hubs). The engine's own Serial tab and /api/status still list both, and
    // a port present still raises Plugin-SERIAL_COM below.
    for p in &changes.plugged_ports {
        println!("🔌 [SERIAL] port present: {}", state::serial_label(p));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coordinator::test_support::{ctx, discovery_writes};
    use crate::serial::{SerialPort, UsbDevice};

    fn scan() -> SerialScan {
        SerialScan {
            ports: vec![SerialPort {
                name: "ttyUSB0".into(),
                dev_path: "/dev/ttyUSB0".into(),
                kind: "usb-serial".into(),
                usb_key: Some("0403:6001:A1".into()),
                ..Default::default()
            }],
            usb: vec![UsbDevice { key: "0403:6001:A1".into(), sysfs_id: "1-2".into(), vendor_id: "0403".into(), product_id: "6001".into(), ..Default::default() }],
        }
    }

    /// A port and a USB device, plugged and then unplugged: listed by the
    /// engine, never said under Discovery/ — neither written nor erased.
    #[test]
    fn serial_ports_and_usb_devices_publish_nothing_under_discovery() {
        let (ctx, _conn) = ctx();
        on_serial(&ctx, scan());
        {
            let st = ctx.state.lock().unwrap();
            assert_eq!((st.serial_ports.len(), st.usb_devices.len()), (1, 1), "still recorded");
        }
        on_serial(&ctx, SerialScan::default());
        assert_eq!(discovery_writes(&ctx), Vec::<String>::new());
        assert_eq!(ctx.state.lock().unwrap().deaths.len(), 2, "the unplugs are still deaths");
    }
}
