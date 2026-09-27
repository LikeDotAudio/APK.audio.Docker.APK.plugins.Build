// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Fixtures the scanner's test files share.

use std::collections::HashMap;
use std::path::PathBuf;

use super::idn::{infer_family, ScpiInfo};
use super::Scanner;

// ── IT SHOULD NOT TRUST ANYTHING ─────────────────────────────────────────

pub(in crate::scanner) fn scanner_at(path: &str) -> Scanner {
    Scanner { known_devices: HashMap::new(), storage_path: PathBuf::from(path) }
}

pub(in crate::scanner) fn idn_of(make: &str, model: &str, serial: &str) -> ScpiInfo {
    ScpiInfo {
        make: make.to_string(),
        model: model.to_string(),
        serial: serial.to_string(),
        firmware: "1.0".to_string(),
        raw_idn: format!("{make},{model},{serial},1.0"),
        family: infer_family(model, make),
    }
}

pub(in crate::scanner) fn agilent_33210a() -> ScpiInfo {
    idn_of("Agilent Technologies", "33210A", "MY48000299")
}

pub(in crate::scanner) fn no_listers(_: &str) -> Option<Vec<String>> {
    None
}
