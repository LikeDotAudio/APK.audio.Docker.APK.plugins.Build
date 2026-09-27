// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `apk-discovery-engine` — Network device search, reporting, and dynamic plugin supervisor.

mod boot;
mod bus_reader;
mod coordinator;
mod dante;
mod http_server;
#[path = "Killer.rs"]
pub mod killer;
mod launcher;
mod mdns;
mod net_utils;
mod ping;
mod ptp;
mod reporter;
mod sap;
mod serial;
mod visa_bus;
mod midi_bus;
mod ravenna_bus;
mod ptp_bus;
mod capture;
pub mod scanner;
pub mod state;

pub use boot::update_health_stamp;
pub use coordinator::DiscoveryMsg;
pub use killer::Killer;
use launcher::Launcher;
use reporter::Reporter;
use state::DiscoveryState;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn main() {
    boot::banner();
    let cfg = boot::EngineConfig::load();
    let boot::EngineConfig {
        host,
        port,
        compose_file,
        inactivity_secs,
        presence_ttl_secs,
        grave_secs,
        http_port,
        circling_interval,
    } = cfg;

    let (reporter, connection) = Reporter::new(&host, port);
    let subscriber = reporter.client_handle();
    let reporter = Arc::new(reporter);

    let (tx, rx): (Sender<DiscoveryMsg>, Receiver<DiscoveryMsg>) = channel();

    bus_reader::spawn(connection, subscriber, tx.clone(), Arc::clone(&reporter));

    let launcher = Arc::new(Mutex::new(Launcher::with_grave(
        compose_file.clone(),
        inactivity_secs,
        grave_secs,
    )));

    // Initialize shared state store
    let state = Arc::new(Mutex::new(DiscoveryState::new(
        http_port,
        host,
        port,
        circling_interval,
        inactivity_secs,
        presence_ttl_secs,
        compose_file.to_string_lossy().to_string(),
    )));

    // Populate initial plugin states
    {
        let mut st = state.lock().unwrap();
        st.plugins = launcher.lock().unwrap().status_snapshot();
    }

    let (trigger_tx, trigger_rx): (Sender<()>, Receiver<()>) = channel();

    // 1. Start HTTP status page server
    http_server::set_bus(reporter.client_handle());
    http_server::start_http_server(
        Arc::clone(&state),
        Arc::clone(&launcher),
        trigger_tx,
        http_port,
    );

    // 2. Start PTP sniffer
    let ptp_tx = tx.clone();
    let (ptp_sub_tx, ptp_sub_rx) = channel();
    ptp::start_sniffing(ptp_sub_tx);
    std::thread::Builder::new()
        .name("ptp-bridge".to_string())
        .spawn(move || {
            while let Ok(msg) = ptp_sub_rx.recv() {
                let _ = ptp_tx.send(DiscoveryMsg::Ptp(msg));
            }
        })
        .expect("spawn ptp bridge");

    // 3. Start SAP sniffer
    let sap_tx = tx.clone();
    let (sap_sub_tx, sap_sub_rx) = channel();
    sap::start_sniffing(sap_sub_tx);
    std::thread::Builder::new()
        .name("sap-bridge".to_string())
        .spawn(move || {
            while let Ok(msg) = sap_sub_rx.recv() {
                let _ = sap_tx.send(DiscoveryMsg::Sap(msg));
            }
        })
        .expect("spawn sap bridge");

    // 4. Start mDNS sniffer
    let mdns_tx = tx.clone();
    let (mdns_sub_tx, mdns_sub_rx) = channel();
    mdns::start_sniffing(mdns_sub_tx);
    std::thread::Builder::new()
        .name("mdns-bridge".to_string())
        .spawn(move || {
            while let Ok(msg) = mdns_sub_rx.recv() {
                let _ = mdns_tx.send(DiscoveryMsg::Mdns(msg));
            }
        })
        .expect("spawn mdns bridge");

    // 4b. Watch this machine's own serial ports and USB bus (sysfs, no /dev).
    let serial_interval = std::env::var("APK_SERIAL_SCAN_SECS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(2)
        .max(1);
    serial::start_watching(tx.clone(), DiscoveryMsg::Serial, Duration::from_secs(serial_interval));

    // 5. Start continuous 30-second circling loop for known and unknown devices
    scanner::start_circling_loop(tx.clone(), circling_interval, Arc::clone(&state), trigger_rx);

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

    // 7. Start Merciless Killer Sentinel (active device liveness watchdog & container executioner)
    let killer_interval = std::env::var("APK_KILLER_INTERVAL_SECS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(2);
    let docker = launcher.lock().unwrap().docker();
    let killer = Arc::new(Killer::new(
        Arc::clone(&state),
        Arc::clone(&reporter),
        Arc::clone(&launcher),
        docker,
        killer_interval,
    ));
    killer.start_sentinel();

    reporter.publish_heartbeat();
    let initial_counters = state.lock().unwrap().get_counters();
    reporter.publish_counters(&initial_counters);
    update_health_stamp();

    // Main event coordinator loop
    coordinator::run(rx, coordinator::Ctx { state, launcher, reporter });
}
