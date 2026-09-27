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

    pub(in crate::scanner) fn is_unidentified(&self) -> bool {
        self.raw_idn.trim().is_empty() && self.make == UNIDENTIFIED
    }
}

/// ── WHAT KIND OF INSTRUMENT IT IS: THE SHARED KNOWLEDGE BASE FIRST.
///
/// `knownDevices.json` (via `apkaudio_visa::known_devices`) is the table the
/// VISA hunter reads, so the engine and the hunter agree: the 4263A is `LCR`
/// and the 54641D `Oscilloscope`, where the heuristic below called both
/// "Instrument". The heuristic answers only for a model the table lacks.
pub fn device_family(model: &str, make: &str) -> String {
    let model = model.trim();
    for key in [model.to_string(), model.to_ascii_uppercase()] {
        let (kind, _) = apkaudio_visa::known_devices::get_device_info(&key);
        if kind != "Unknown Instrument" && !kind.trim().is_empty() {
            return kind;
        }
    }
    infer_family(model, make)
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
}
