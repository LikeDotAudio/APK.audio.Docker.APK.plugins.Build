// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The candidate /24s the unknown-device sweep probes beyond the host's own:
//! `[sweep] candidate_subnets` in the engine's config.ini.
//!
//! THEY WERE A LIST IN SOURCE (eleven prefixes in sweep/mod.rs). The project
//! rule is tunables in config.ini and no lists in code; the host's own /24s
//! need no listing at all — sweep/mod.rs derives them from its interfaces.

use std::sync::OnceLock;

/// The engine's config.ini, compiled in.
const COMPILED_IN: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/config.ini"));

/// `a.b.c.` for `a.b.c` / `a.b.c.` / `a.b.c.0/24`; None for anything else
/// (said once, by `configured`).
fn prefix_of(entry: &str) -> Option<String> {
    let (net, mask) = match entry.split_once('/') {
        Some((n, m)) => (n.trim(), Some(m.trim())),
        None => (entry.trim(), None),
    };
    if mask.is_some_and(|m| m != "24") {
        return None;
    }
    let octets: Vec<&str> = net.trim_end_matches('.').split('.').collect();
    let first3 = match (octets.len(), mask) {
        (3, _) => &octets[..3],
        (4, Some(_)) if octets[3] == "0" => &octets[..3],
        _ => return None,
    };
    first3.iter().all(|o| o.parse::<u8>().is_ok()).then(|| format!("{}.", first3.join(".")))
}

/// The prefixes a config.ini text names under `[sweep] candidate_subnets`.
pub(super) fn parse(text: &str) -> (Vec<String>, Vec<String>) {
    let config = apk_plugin_runner::ini_to_json(text);
    let raw = config.pointer("/sweep/candidate_subnets").and_then(|v| v.as_str()).unwrap_or("");
    let (mut good, mut bad) = (Vec::new(), Vec::new());
    for entry in raw.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        match prefix_of(entry) {
            Some(p) if !good.contains(&p) => good.push(p),
            Some(_) => {}
            None => bad.push(entry.to_string()),
        }
    }
    (good, bad)
}

/// The configured candidate prefixes, read once: `APK_ENGINE_CONFIG`'s file
/// if it names one that reads, else the compiled-in config.ini.
pub(super) fn configured() -> &'static [String] {
    static PREFIXES: OnceLock<Vec<String>> = OnceLock::new();
    PREFIXES.get_or_init(|| {
        let (text, source) = match std::env::var("APK_ENGINE_CONFIG") {
            Ok(path) => match std::fs::read_to_string(&path) {
                Ok(text) => (text, path),
                Err(e) => {
                    eprintln!("🛑 [DISCOVERY-SWEEP] APK_ENGINE_CONFIG={path} did not read ({e}); using the compiled-in config.ini");
                    (COMPILED_IN.to_string(), "compiled-in".to_string())
                }
            },
            Err(_) => (COMPILED_IN.to_string(), "compiled-in".to_string()),
        };
        let (good, bad) = parse(&text);
        for entry in bad {
            eprintln!("⚠️ [DISCOVERY-SWEEP] candidate_subnets entry '{entry}' is not a /24 (a.b.c or a.b.c.0/24) — skipped");
        }
        println!("🗺️  [DISCOVERY-SWEEP] {} configured candidate /24(s) beyond the host's own ({source})", good.len());
        good
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_compiled_in_list_is_the_ten_off_interface_prefixes() {
        let (good, bad) = parse(COMPILED_IN);
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!(good.len(), 10);
        assert!(good.contains(&"192.168.32.".to_string()));
        assert!(good.iter().all(|p| p.ends_with('.') && p.matches('.').count() == 3));
    }

    #[test]
    fn spellings_of_a_24_agree_and_other_masks_are_refused() {
        let (good, bad) = parse("[sweep]\ncandidate_subnets = 10.1.2, 10.1.2.0/24, 10.1.3., 10.2.0.0/16, 10.1.4.7/24, nonsense\n");
        assert_eq!(good, vec!["10.1.2.".to_string(), "10.1.3.".to_string()]);
        assert_eq!(bad, vec!["10.2.0.0/16", "10.1.4.7/24", "nonsense"]);
    }

    #[test]
    fn no_section_means_only_the_host_s_own() {
        assert_eq!(parse("[sweep]\n").0, Vec::<String>::new());
        assert_eq!(parse("").0, Vec::<String>::new());
    }
}
