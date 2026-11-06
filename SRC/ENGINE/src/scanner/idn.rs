// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! An `*IDN?` answer: who the instrument says it is, and its family.

#[derive(Debug, Clone)]
pub struct ScpiInfo {
    pub make: String,
    pub model: String,
    pub serial: String,
    pub firmware: String,
    pub raw_idn: String,
    pub family: String,
}

/// The make, model and family of a device found on a bus that has not said
/// what it is.
pub const UNIDENTIFIED: &str = "Unknown";

impl ScpiInfo {
    /// ── FOUND IS NOT THE SAME AS IDENTIFIED. The gateway's Find says
    /// something is listening at this bus address; `*IDN?` got no answer (a
    /// listen-only unit like the HP 3235, a frame's slot whose module speaks
    /// no 488.2, an instrument busy on its one bus). It was dropped with a log
    /// line, so a box the gateway could SEE was missing from every list. It is
    /// a device now, named Unknown, present while the gateway lists it, and
    /// asked again every GPIB_BUS_RESCAN_SECS; the first real answer replaces
    /// it (see reconcile_or_insert_device).
    pub fn unidentified() -> Self {
        ScpiInfo {
            make: UNIDENTIFIED.to_string(),
            model: UNIDENTIFIED.to_string(),
            serial: String::new(),
            firmware: String::new(),
            raw_idn: String::new(),
            family: UNIDENTIFIED.to_string(),
        }
    }

    /// An `*IDN?` reply (already trimmed, not empty) as a ScpiInfo:
    /// `make,model,serial,firmware`, or — a reply with no comma — the whole
    /// string as the model of an Unknown make. The one parse both the raw
    /// socket and the VXI-11 link use.
    /// Is this reply an answer to some other question — an error-queue entry
    /// (`+0,"No error"`, `-113,"Undefined header"`) or a bare number left over from
    /// another exchange? Such a reply is never an identity (ROAD-3539).
    pub(in crate::scanner) fn is_not_an_identity(raw: &str) -> bool {
        raw.trim().split(',').next().map(|f| f.trim().parse::<i64>().is_ok()).unwrap_or(false)
    }

    pub(in crate::scanner) fn from_idn(raw: String) -> ScpiInfo {
        let parts: Vec<&str> = raw.split(',').map(|s| s.trim()).collect();
        if parts.len() >= 2 {
            let make = parts[0].to_string();
            let model = parts[1].to_string();
            let serial = parts.get(2).unwrap_or(&"").to_string();
            let firmware = parts.get(3).unwrap_or(&"").to_string();
            let family = device_family(&model, &make);
            ScpiInfo {
                make,
                model,
                serial,
                firmware,
                raw_idn: raw,
                family,
            }
        } else {
            ScpiInfo {
                make: "Unknown".to_string(),
                model: raw.clone(),
                serial: "".to_string(),
                firmware: "".to_string(),
                raw_idn: raw,
                family: "Instrument".to_string(),
            }
        }
    }

    pub(in crate::scanner) fn is_unidentified(&self) -> bool {
        self.raw_idn.trim().is_empty() && self.make == UNIDENTIFIED
    }
}

/// ── WHAT KIND OF INSTRUMENT IT IS: THE SHARED KNOWLEDGE BASE FIRST.
///
/// `knownDevices.json` (the `apkaudio-known-devices` crate, compiled in) is the
/// table the VISA hunter reads, so the engine and the hunter agree: the 4263A
/// is `LCR` and the 54641D `Oscilloscope`, where the heuristic below called both
/// "Instrument". The heuristic answers only for a model the table lacks.
///
/// THE CATALOGUE, NOT THE DRIVER (audit 2026-10-30). The engine used to link
/// the whole VISA plugin crate for this one lookup. Only the compiled-in copy
/// is read here: the VISA hunter's on-disk override is for a bench editing the
/// table live, and the engine reports a family, it does not drive the box.
pub fn device_family(model: &str, make: &str) -> String {
    let model = model.trim();
    for key in [model.to_string(), model.to_ascii_uppercase()] {
        if let Some(kind) = catalogue_kind(&key) {
            return kind.to_string();
        }
    }
    infer_family(model, make)
}

/// `type` of `model` in `knownDevices.json`, parsed once.
fn catalogue_kind(model: &str) -> Option<&'static str> {
    use std::collections::HashMap;
    use std::sync::OnceLock;
    static TABLE: OnceLock<HashMap<String, String>> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let raw: HashMap<String, serde_json::Value> =
            serde_json::from_str(apkaudio_known_devices::KNOWN_DEVICES_JSON).unwrap_or_default();
        raw.into_iter()
            .filter_map(|(model, entry)| {
                let kind = entry.get("type")?.as_str()?.trim().to_string();
                (!kind.is_empty() && kind != "Unknown Instrument").then_some((model, kind))
            })
            .collect()
    });
    table.get(model).map(String::as_str)
}

pub(in crate::scanner) fn infer_family(model: &str, _make: &str) -> String {
    let m = model.to_uppercase();
    if m.contains("33210")
        || m.contains("33220")
        || m.contains("33250")
        || m.contains("33500")
        || m.contains("AFG")
        || m.contains("DG")
        || m.contains("FGEN")
        || m.contains("AWG")
    {
        "Generator".to_string()
    } else if m.contains("DSO")
        || m.contains("MSO")
        || m.contains("SDS")
        || m.contains("TBS")
        || m.contains("TDS")
        || m.contains("SCOPE")
    {
        "Scope".to_string()
    } else if m.contains("34401")
        || m.contains("34461")
        || m.contains("DMM")
        || m.contains("2000")
        || m.contains("DM")
    {
        "Multimeter".to_string()
    } else if m.contains("E5810") || m.contains("GATEWAY") || m.contains("GPIB") {
        "Gateway".to_string()
    } else if m.contains("E3631")
        || m.contains("POWER")
        || m.contains("SPD")
        || m.contains("DP8")
        || m.contains("PSU")
    {
        "PowerSupply".to_string()
    } else if m.contains("N9340")
        || m.contains("SPECTRUM")
        || m.contains("RSA")
        || m.contains("FSH")
        || m.contains("N90")
    {
        "Spectrum".to_string()
    } else {
        "Instrument".to_string()
    }
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn an_error_queue_reply_is_not_an_identity() {
        assert!(ScpiInfo::is_not_an_identity("+0,\"No error\""));
        assert!(ScpiInfo::is_not_an_identity("-113,\"Undefined header\""));
        assert!(ScpiInfo::is_not_an_identity("+16"));
        assert!(!ScpiInfo::is_not_an_identity("HEWLETT-PACKARD,34401A,0,11-5-3"));
    }

    /// The engine's family is the knowledge base's, as the hunter's is.
    #[test]
    fn test_device_family_comes_from_the_knowledge_base() {
        assert_eq!(device_family("4263A", "HEWLETT-PACKARD"), "LCR");
        assert_eq!(device_family("54641D", "AGILENT TECHNOLOGIES"), "Oscilloscope");
        assert_eq!(device_family("34401A", "HEWLETT-PACKARD"), "DMM");
        assert_eq!(device_family("33220A", "Agilent Technologies"), "Generator");
        assert_eq!(device_family("33210A", "Agilent Technologies"), "Generator");
        // Not in the table: the heuristic still answers.
        assert_eq!(device_family("E5810", "Agilent"), "Gateway");
    }

    #[test]
    fn test_infer_family() {
        assert_eq!(infer_family("33220A", "Agilent"), "Generator");
        assert_eq!(infer_family("33250A", "Agilent"), "Generator");
        assert_eq!(infer_family("E5810", "Agilent"), "Gateway");
        assert_eq!(infer_family("34401A", "HP"), "Multimeter");
        assert_eq!(infer_family("DSO-X 2002A", "Keysight"), "Scope");
        assert_eq!(infer_family("E3631A", "Agilent"), "PowerSupply");
        assert_eq!(infer_family("N9340B", "Agilent"), "Spectrum");
        assert_eq!(infer_family("N9340B", "Keysight Technologies"), "Spectrum");
    }

    /// Both reply shapes: a full `make,model,serial,firmware` and a bare string.
    #[test]
    fn test_from_idn_reads_both_reply_shapes() {
        let full = ScpiInfo::from_idn("HEWLETT-PACKARD, 34401A ,0,11-5-3".to_string());
        assert_eq!(
            (full.make.as_str(), full.model.as_str(), full.serial.as_str(), full.firmware.as_str()),
            ("HEWLETT-PACKARD", "34401A", "0", "11-5-3")
        );
        assert_eq!(full.raw_idn, "HEWLETT-PACKARD, 34401A ,0,11-5-3");
        assert_eq!(full.family, device_family("34401A", "HEWLETT-PACKARD"));

        let short = ScpiInfo::from_idn("Agilent,33220A".to_string());
        assert_eq!((short.serial.as_str(), short.firmware.as_str()), ("", ""));

        let bare = ScpiInfo::from_idn("E5810 LAN/GPIB".to_string());
        assert_eq!(bare.make, "Unknown");
        assert_eq!(bare.model, "E5810 LAN/GPIB");
        assert_eq!(bare.raw_idn, "E5810 LAN/GPIB");
        assert_eq!((bare.serial.as_str(), bare.firmware.as_str()), ("", ""));
        assert_eq!(bare.family, "Instrument");
    }
}
