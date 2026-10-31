// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `DiscoveryMsg`: the one enum every producer thread sends the coordinator.

use crate::mdns::MdnsDiscovered;
use crate::ptp::PtpDiscovered;
use crate::sap::SapDiscovered;
use crate::scanner::ScannerEvent;
use crate::{dante, hardware_bus, midi_bus, ping, ptp_bus, ravenna_bus, serial, visa_bus};

#[derive(Debug)]
pub enum DiscoveryMsg {
    Ptp(PtpDiscovered),
    Sap(SapDiscovered),
    Mdns(MdnsDiscovered),
    Scanner(ScannerEvent),
    /// Read back off the bus: the Dante controller's snapshots, routing and events.
    Dante(dante::DanteMsg),
    /// Read back off the bus: a host that answered Plugin-PING's echo.
    Ping(ping::PingSeen),
    /// Read back off the bus: a serial instrument the VISA agent identified.
    VisaBus(visa_bus::VisaBusMsg),
    /// Read back off the bus: a MIDI port attribute or presence document.
    MidiBus(midi_bus::MidiBusMsg),
    /// Read back off the bus: one field of a NIC, Wi-Fi or Bluetooth thing.
    HardwareBus(hardware_bus::HardwareLeaf),
    /// Read back off the bus: a RAVENNA stream field or presence document.
    RavennaBus(ravenna_bus::RavennaBusMsg),
    /// Read back off the bus: one attribute of a clock Plugin-PTP heard.
    PtpBus(ptp_bus::PtpLeaf),
    /// Read back off the bus: any plugin device-tree topic or presence doc,
    /// for the capture points (`capture.rs`). (topic, payload, retained)
    Capture(String, Vec<u8>, bool),
    /// One sysfs reading of this machine's USB bus and serial ports.
    Serial(serial::SerialScan),
    /// "Sweep Network Now" revoked all trust; the scanner has reset this many
    /// records. The VISA hunter is asked to do the same.
    TrustRevoked(usize),
    /// Read back off the bus: a plugin's telemetry pulse, or the tick its
    /// api document declares — who is alive to vouch for what it reported.
    Agent(crate::agent_bus::AgentWord),
    Tick,
}
