// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! GPIB device names, and the VISA resource strings that carry them.

/// The VXI-11 device name an instrument on a GPIB gateway's bus answers to.
/// `gpib0,22` is primary address 22 on the gateway's first GPIB interface —
/// the form `TCPIP0::<gateway>::gpib0,22::INSTR` names in VISA.
pub fn gpib_device_name(primary_address: u8) -> String {
    format!("gpib0,{}", primary_address)
}

/// The interface names a LAN/GPIB gateway may serve its bus under, tried in
/// order — see enumerate_gpib_bus for why the name is never assumed.
pub const GPIB_INTERFACE_NAMES: [&str; 3] = ["gpib7", "gpib0", "hpib7"];

/// GPIB primary addresses an instrument may sit at. 0 is conventionally the
/// controller and 31 is the untalk/unlisten address, so neither is swept.
pub const GPIB_ADDRESSES: std::ops::RangeInclusive<u8> = 1..=30;

/// `gpib7,4`, `hpib7,22`, `gpib0,5` — an interface and a primary address —
/// or `gpib7,30,1`: a SECONDARY address, one module in a frame (an HP 66000A
/// power-supply mainframe answers at 30 and each slot at 30,0 … 30,7).
pub(in crate::scanner) fn is_gpib_device_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let mut parts = lower.split(',');
    let iface = parts.next().unwrap_or("");
    let addrs: Vec<&str> = parts.collect();
    (iface.starts_with("gpib") || iface.starts_with("hpib"))
        && iface[4..].chars().all(|c| c.is_ascii_digit())
        && (1..=2).contains(&addrs.len())
        && addrs.iter().all(|a| !a.is_empty() && a.chars().all(|c| c.is_ascii_digit()))
}

/// The VXI-11 device name inside a gateway resource:
/// `TCPIP0::44.44.44.222::gpib7,4::INSTR` → `gpib7,4`.
pub fn gateway_device_name(resource: &str) -> Option<&str> {
    resource.split("::").find(|part| is_gpib_device_name(part))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scanner::gpib::gateway::parse_listeners;

    #[test]
    fn test_a_frame_s_secondary_addresses_are_device_names() {
        assert_eq!(gateway_device_name("TCPIP0::44.44.44.222::gpib7,30,1::INSTR"), Some("gpib7,30,1"));
        let html = "<select name=\"devices\"><option>COM1,488\n<option>gpib7,4\n<option>gpib7,30,0\n<option>gpib7,30,7\n</select>";
        assert_eq!(parse_listeners(html).unwrap(), vec!["gpib7,4", "gpib7,30,0", "gpib7,30,7"]);
        assert!(!is_gpib_device_name("gpib7,30,1,2"));
        assert!(!is_gpib_device_name("gpib7,,1"));
    }

    #[test]
    fn test_gateway_device_name() {
        assert_eq!(gateway_device_name("TCPIP0::44.44.44.222::gpib7,4::INSTR"), Some("gpib7,4"));
        assert_eq!(gateway_device_name("TCPIP::44.44.44.222::gpib7,16::INSTR"), Some("gpib7,16"));
        assert_eq!(gateway_device_name("TCPIP0::44.44.44.33::5025::SOCKET"), None);
        assert_eq!(gateway_device_name("TCPIP0::44.44.44.66::inst0::INSTR"), None);
    }

    /// The device name a GPIB address is addressed by, and the resource string
    /// it becomes. These two strings are what VISA and bench.json both use, so
    /// they are worth pinning.
    #[test]
    fn test_gpib_device_and_resource_naming() {
        assert_eq!(gpib_device_name(22), "gpib0,22");
        // The interface name is not assumed — this bench's E5810 serves gpib7,
        // and the list is tried in order with the first that links winning.
        assert_eq!(GPIB_INTERFACE_NAMES[0], "gpib7");
        assert!(GPIB_INTERFACE_NAMES.contains(&"gpib0"));
        // 0 is the controller and 31 is untalk/unlisten; neither is an instrument.
        assert_eq!(*GPIB_ADDRESSES.start(), 1);
        assert_eq!(*GPIB_ADDRESSES.end(), 30);
    }
}
