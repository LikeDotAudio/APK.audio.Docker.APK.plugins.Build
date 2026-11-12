// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Scanner arm: a device the circling scanner discovered, verified or lost.

use super::context::Ctx;
use crate::scanner::ScannerEvent;
use serde_json::json;

pub(crate) fn on_scanner(ctx: &Ctx, scanner_event: ScannerEvent) {
    let (reporter, state) = (&ctx.reporter, &ctx.state);
    match scanner_event {
        ScannerEvent::DeviceDiscovered(dev) => {
            reporter.report_device(&dev);
            let mut st = state.lock().unwrap();
            st.record_device(dev.clone());
            st.add_event(
                "scanner",
                &dev.protocol,
                &format!("Device Discovered ({}): {} {} [Serial: {} at {}:{}]", dev.family, dev.make, dev.model, dev.serial, dev.ip, dev.port),
                json!({"action": "discovered", "deviceId": dev.id, "ip": dev.ip, "port": dev.port}),
            );
        }
        ScannerEvent::DeviceVerified(dev) => {
            reporter.report_device(&dev);
            let mut st = state.lock().unwrap();
            st.record_device(dev.clone());
            st.add_event(
                "scanner",
                &dev.protocol,
                &format!("Device Verified Online: {} {} [{}:{}]", dev.make, dev.model, dev.ip, dev.port),
                json!({"action": "verified", "deviceId": dev.id, "ip": dev.ip, "port": dev.port}),
            );
        }
        ScannerEvent::DeviceLearned(dev) => {
            let mut st = state.lock().unwrap();
            st.record_device(dev.clone());
            let said = if dev.learn_status == "learned" {
                format!("*LRN? learned ({} bytes)", dev.learn.len())
            } else {
                format!("*LRN? refused ({})", dev.learn_refused_because)
            };
            st.add_event(
                "scanner",
                &dev.protocol,
                &format!("Device Self-Described: {} {} [{}] — {said}", dev.make, dev.model, dev.resource),
                json!({"action": "learned", "deviceId": dev.id, "status": dev.learn_status, "bytes": dev.learn.len()}),
            );
        }
        ScannerEvent::DeviceOffline(dev) => {
            reporter.report_device(&dev);
            let mut st = state.lock().unwrap();
            st.record_device(dev.clone());
            st.add_event(
                "scanner",
                &dev.protocol,
                &format!("Device went Offline: {} {} [{}:{}]", dev.make, dev.model, dev.ip, dev.port),
                json!({"action": "offline", "deviceId": dev.id, "ip": dev.ip, "port": dev.port}),
            );
        }
    }
    ctx.publish_counters();
}
