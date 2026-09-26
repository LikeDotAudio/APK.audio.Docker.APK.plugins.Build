// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Serial VISA instruments, as the engine hears them FROM THE BUS — the VISA
//! agent's `serial_hunter` says one retained document per port it negotiated.
//!
//! Owns: the one topic the engine reads for them and the tolerant parse of it.
//! Must not: open a serial port. Two processes walking the same port is two
//! sets of bytes on one instrument's line — and the bench's 34401As beep an
//! error for every line they cannot parse. The hunter asks; the engine reads.
//!
//! ONLY `ASRL` RESOURCES. The engine probes the LAN itself, so a TCPIP document
//! here would be a second row for an instrument it already has. Serial is the
//! one transport it cannot reach, and the reason this file exists: four meters
//! answered `*IDN?` on the bus and the Discovered VISA tab still showed two
//! generators.
//!
//! THE TOPIC: `APK.audio/System/Protocols/visa/Device/{type}/{model}/Dev{n}` —
//! retained JSON, restated every pass. An empty retained payload is the
//! retraction. `…/Dev{n}/Write` and `…/Read` are command pairs, not devices.

use crate::scanner::DiscoveredDevice;

pub const SUBSCRIPTION: &str = "APK.audio/System/Protocols/visa/Device/#";
const PREFIX: &str = "APK.audio/System/Protocols/visa/Device/";

#[derive(Debug, Clone)]
pub enum VisaBusMsg {
    /// A serial instrument's document, keyed by its topic.
    Seen(String, DiscoveredDevice),
    /// The document at this topic was retracted.
    Gone(String),
}

/// `Some` for a serial instrument document (or its retraction), `None` for
/// everything else on the branch.
pub fn classify(topic: &str, payload: &[u8]) -> Option<VisaBusMsg> {
    let rest = topic.strip_prefix(PREFIX)?;
    if rest.split('/').count() != 3 {
        return None;
    }
    if payload.is_empty() {
        return Some(VisaBusMsg::Gone(topic.to_string()));
    }
    let doc: serde_json::Value = serde_json::from_slice(payload).ok()?;
    let text = |k: &str| {
        doc.get(k)
            .map(|v| match v {
                serde_json::Value::String(s) => s.trim().to_string(),
                serde_json::Value::Number(n) => n.to_string(),
                _ => String::new(),
            })
            .unwrap_or_default()
    };
    let resource = text("resource");
    if !resource.starts_with("ASRL") {
        return None;
    }
    // Only an identity is an instrument. A mute port is the Serial tab's to
    // show, as a port — this tab is "everything that answered *IDN?".
    if text("raw_idn").is_empty() {
        return None;
    }
    let port = match text("port") {
        p if !p.is_empty() => p,
        _ => resource.trim_start_matches("ASRL").trim_end_matches("::INSTR").to_string(),
    };
    let verified_at = doc.get("verified_at").and_then(|v| v.as_u64()).unwrap_or(0);
    let connected = text("connected") == "1";
    let (make, model) = (text("manufacturer"), text("model"));
    let usb_serial = text("usb_serial");
    Some(VisaBusMsg::Seen(
        topic.to_string(),
        DiscoveredDevice {
            // The adapter serial, not the instrument's: every 34401A on this
            // bench says serial `0`, and the cable is what tells them apart.
            id: if usb_serial.is_empty() { resource.clone() } else { format!("usb:{usb_serial}") },
            ip: port,
            port: 0,
            protocol: "visa".to_string(),
            family: crate::scanner::device_family(&model, &make),
            make,
            model,
            serial: text("serial"),
            firmware: text("firmware"),
            raw_idn: text("raw_idn"),
            resource,
            status: text("status"),
            is_online: connected,
            first_seen: verified_at,
            last_seen: verified_at,
            mac: String::new(),
            identified_at: verified_at,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: &str = "APK.audio/System/Protocols/visa/Device/DMM/34401A/Dev0";
    const DOC: &[u8] = br#"{"resource":"ASRL/dev/ttyUSB0::INSTR","port":"/dev/ttyUSB0","status":"identified",
        "model":"34401A","manufacturer":"HEWLETT-PACKARD","serial":"0","firmware":"11-5-3",
        "raw_idn":"HEWLETT-PACKARD,34401A,0,11-5-3","connected":1,"verified_at":1790397900,
        "usb_serial":"EGCQb2A8J14"}"#;

    #[test]
    fn a_serial_instrument_is_read_with_its_port_as_its_address() {
        let Some(VisaBusMsg::Seen(topic, d)) = classify(T, DOC) else { panic!() };
        assert_eq!(topic, T);
        assert_eq!(d.ip, "/dev/ttyUSB0");
        assert_eq!(d.id, "usb:EGCQb2A8J14");
        assert_eq!((d.make.as_str(), d.model.as_str()), ("HEWLETT-PACKARD", "34401A"));
        assert!(d.is_online);
        assert_eq!(d.last_seen, 1790397900);
    }

    #[test]
    fn lan_documents_command_pairs_and_mute_ports_are_not_instruments_here() {
        let lan = br#"{"resource":"TCPIP0::44.44.44.152::INSTR","raw_idn":"Agilent,33220A,MY1,2"}"#;
        assert!(classify(T, lan).is_none());
        assert!(classify(&format!("{T}/Write"), b"").is_none());
        let mute = br#"{"resource":"ASRL/dev/ttyS0::INSTR","status":"unidentified","raw_idn":""}"#;
        assert!(classify(T, mute).is_none());
        assert!(classify("APK.audio/System/Protocols/ping/Device/x", DOC).is_none());
    }

    #[test]
    fn an_empty_retained_payload_retracts_the_row() {
        assert!(matches!(classify(T, b""), Some(VisaBusMsg::Gone(t)) if t == T));
    }
}
