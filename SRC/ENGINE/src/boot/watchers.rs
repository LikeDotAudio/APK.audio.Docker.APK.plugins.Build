// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! 4b–6. The periodic producers: the sysfs serial watch, the circling
//! scanner and the 10 s ticker.

use crate::state::DiscoveryState;
use crate::{scanner, serial, DiscoveryMsg};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(crate) fn start(
    tx: &Sender<DiscoveryMsg>,
    circling_interval: u64,
    state: &Arc<Mutex<DiscoveryState>>,
    trigger_rx: Receiver<()>,
) {
    // 4b. Watch this machine's own serial ports and USB bus (sysfs, no /dev).
    let serial_interval = std::env::var("APK_SERIAL_SCAN_SECS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(2)
        .max(1);
    serial::start_watching(tx.clone(), DiscoveryMsg::Serial, Duration::from_secs(serial_interval));

    // 5. Start continuous 30-second circling loop for known and unknown devices
    scanner::start_circling_loop(tx.clone(), circling_interval, Arc::clone(state), trigger_rx);

    // 6. Start periodic ticker for lifecycle supervision & heartbeats
    let tick_tx = tx.clone();
    std::thread::Builder::new()
        .name("discovery-ticker".to_string())
        .spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(10));
                let _ = tick_tx.send(DiscoveryMsg::Tick);
            }
        })
        .expect("spawn ticker");
}
