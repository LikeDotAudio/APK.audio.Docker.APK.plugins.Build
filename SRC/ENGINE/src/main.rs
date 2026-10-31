// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `apk-discovery-engine` — Network device search, reporting, and dynamic plugin supervisor.

mod agent_bus;
mod boot;
mod bus_reader;
mod bus_topics;
mod coordinator;
mod dante;
mod http_server;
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
mod hardware_bus;
mod ravenna_bus;
mod ptp_bus;
mod capture;
pub mod scanner;
pub mod state;

pub use boot::update_health_stamp;
pub use coordinator::DiscoveryMsg;
pub use killer::Killer;
use reporter::Reporter;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// The boot sequence. Each step lives in `boot/`; the bus reader in
/// `bus_reader/`; the event loop in `coordinator/`.
fn main() {
    boot::banner();
    let cfg = boot::EngineConfig::load();
    println!("🐳 Docker: {}", launcher::docker_route());

    let (reporter, connection) = Reporter::new(&cfg.host, cfg.port);
    let subscriber = reporter.client_handle();
    let reporter = Arc::new(reporter);

    let (tx, rx): (Sender<DiscoveryMsg>, Receiver<DiscoveryMsg>) = channel();

    bus_reader::spawn(connection, subscriber, tx.clone(), Arc::clone(&reporter));

    let (launcher, state) = boot::stores(&cfg);

    let (trigger_tx, trigger_rx): (Sender<()>, Receiver<()>) = channel();

    // 1. Start HTTP status page server
    boot::http(&reporter, &state, &launcher, trigger_tx, cfg.http_port);
    // 2–4. PTP, SAP and mDNS sniffers
    boot::sniffers(&tx);
    // 4b–6. Serial watch, circling scanner, ticker
    boot::watchers(&tx, cfg.circling_interval, &state, trigger_rx);
    // 7. Merciless Killer Sentinel
    boot::sentinel(&state, &reporter, &launcher);

    boot::first_words(&reporter, &state);

    // Main event coordinator loop
    coordinator::run(rx, coordinator::Ctx { state, launcher, reporter });
}
