// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Active network scanner and continuous circling discovery loop.
//!
//! Circling architecture:
//! Every 30 seconds (or configured interval):
//! 1. Verify previously discovered / known devices first (quick targeted probe).
//! 2. Every [`unknown_every`]-th pass only (and on "Sweep Network Now"): a full
//!    scan / sweep on unknown devices (ARP cache + raw ARP + subnet port probe).
//! 3. Broadcast discovery presence & protocol topics onto MQTT.

//!
//! This module is the façade: the files below each own one job, and the
//! `crate::scanner::…` names importers use are re-exported here unchanged.

mod arp;
mod circling;
mod device;
mod gpib;
mod idn;
mod learn;
mod probe;
mod reconcile;
mod store;
mod subnets;
mod sweep;
#[cfg(test)]
mod test_support;
mod verify;
mod vxi11;

pub use arp::parse_arp_table;
pub use circling::{start_circling_loop, unknown_every, unknown_sweep_due};
pub use device::{identity_matches, serial_is_usable, DiscoveredDevice, ScannerEvent, REIDENTIFY_SECS, VERIFIED_TTL_SECS};
pub use gpib::gateway::{gateway_listeners, gateway_model_for_mac, parse_listeners, GATEWAY_FIND_PATH};
#[cfg(test)]
pub use gpib::gateway::remember_gateway_identity;
pub use gpib::names::{gateway_device_name, gpib_device_name, GPIB_ADDRESSES, GPIB_INTERFACE_NAMES};
pub use gpib::walk::{enumerate_gpib_bus, GPIB_BUS_RESCAN_SECS};
pub use idn::{device_family, ScpiInfo, UNIDENTIFIED};
pub use probe::session::{probe_device_liveness, probe_resource_identity};
pub use probe::tcp_idn::{probe_http_lxi, probe_scpi};
pub use store::Scanner;
pub use vxi11::link::{probe_vxi11, probe_vxi11_device, probe_vxi11_device_outcome, LinkOutcome};
pub use vxi11::rpc::{check_vxi11_tcp, check_vxi11_udp};
