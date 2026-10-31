// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Shared state store and data models for APK Discovery Engine.
//!
//! Only `mod` and `pub use` lines: the `crate::state::…` surface importers
//! use. Each file below carries its own `impl DiscoveryState` block.

mod store;
mod clock;
mod trust;
mod events;
mod arp;
mod capture_points;
mod wires;
mod roster;
mod graveyard;
pub(crate) mod lifecycle;
mod looking_for;
mod report;
#[cfg(test)]
mod test_support;

pub use clock::{now_secs, iso_now};
pub use graveyard::model::{DeathRecord, ResurrectOutcome};
pub use roster::model::{DeviceService, BenchDevice};
pub use looking_for::model::{PortProbeTarget, ActiveCirclerTarget, PassiveSnifferTarget, MdnsTargetService, SupervisedPluginTarget, BusSubscriptionTarget, WhatLookingFor};
pub use wires::ptp::model::{PtpClockEntry, PtpClockDetail, PtpTime, ptp_profile, PtpUpdate, PTP_PRESENCE_REFRESH_SECS, ptp_role};
pub use events::DiscoveryEventEntry;
pub use wires::passive::{MdnsServiceEntry, PingHostEntry, SapSessionEntry};
pub use wires::serial::{SerialPortEntry, UsbDeviceEntry, SerialChanges, serial_label, usb_label, topic_segment, serial_port_key};
pub use wires::midi::MidiPortEntry;
pub use wires::hardware::HardwareEntry;
pub use wires::ravenna::RavennaStreamEntry;
pub use wires::dante::record::DanteOutcome;
pub use roster::place::is_gateway_bus_resource;
pub use report::counters::DiscoveryCounters;
pub use store::DiscoveryState;
pub use lifecycle::{Death, Discovered, KnownBy, LiveTable, Seen, SerialInstrument, PluginPtpClock};
