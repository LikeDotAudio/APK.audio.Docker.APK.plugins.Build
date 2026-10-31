// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The main event coordinator loop: one message at a time, to its handler.

use super::context::Ctx;
use super::{bus_records, dante, mdns, ptp, sap, scanner, serial, tick};
use crate::DiscoveryMsg;
use std::sync::mpsc::Receiver;

pub(crate) fn run(rx: Receiver<DiscoveryMsg>, ctx: Ctx) {
    while let Ok(msg) = rx.recv() {
        match msg {
            DiscoveryMsg::Scanner(scanner_event) => scanner::on_scanner(&ctx, scanner_event),
            DiscoveryMsg::Ptp(msg) => ptp::on_ptp(&ctx, msg),
            DiscoveryMsg::Sap(msg) => sap::on_sap(&ctx, msg),
            DiscoveryMsg::Mdns(msg) => mdns::on_mdns(&ctx, msg),
            DiscoveryMsg::Serial(scan) => serial::on_serial(&ctx, scan),
            DiscoveryMsg::Ping(host) => bus_records::on_ping(&ctx, host),
            DiscoveryMsg::VisaBus(msg) => bus_records::on_visa_bus(&ctx, msg),
            DiscoveryMsg::MidiBus(msg) => bus_records::on_midi_bus(&ctx, msg),
            DiscoveryMsg::HardwareBus(leaf) => bus_records::on_hardware_bus(&ctx, leaf),
            DiscoveryMsg::RavennaBus(msg) => bus_records::on_ravenna_bus(&ctx, msg),
            DiscoveryMsg::PtpBus(leaf) => bus_records::on_ptp_bus(&ctx, leaf),
            DiscoveryMsg::Capture(topic, payload, retained) => bus_records::on_capture(&ctx, topic, payload, retained),
            DiscoveryMsg::Dante(msg) => dante::on_dante(&ctx, msg),
            DiscoveryMsg::TrustRevoked(_) => bus_records::on_trust_revoked(&ctx),
            DiscoveryMsg::Agent(word) => bus_records::on_agent(&ctx, word),
            DiscoveryMsg::Tick => tick::on_tick(&ctx),
        }
    }
}
