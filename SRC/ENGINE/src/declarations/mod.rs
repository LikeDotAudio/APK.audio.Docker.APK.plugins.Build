// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! DECLARED — the Rosetta Stone override, as the Discovery page shows it.
//!
//! Owner, 2026-11-05, of the silent row at GPIB 10: "with 100% certainty this is
//! 10 … instead of discovery … this is a section that is DECLARED … it should
//! be in the rosetta stone or a rosetta stone overwrite — that is a hard written
//! thing … AND the user should be able to say OK it got it".
//!
//! The file is `INSTRUMENTS/_komand/declared.json` (schema in its `$comment`):
//! locator → `{model, tag, declared_by, declared_at, note, confirmed_by,
//! confirmed_at}`. PLUGIN.VISA files a silent instrument at a declared locator
//! as the declared model; this module
//!
//! * judges every declaration against what the scanner sees there NOW
//!   (`live`): `seen` (it answered, as that model), `mismatch` (it answered as
//!   another — the instrument is believed, `declaration_mismatch`), `silent`
//!   (something is listed there, or was, and it is not answering — declared,
//!   never verified), `absent` (nothing seen there at all);
//! * lays a declaration over the roster's Unknown at that place (`overlay`),
//!   so the row reads as the declared model, marked declared;
//! * writes the file (`write`) — Declare…, OK got it, Withdraw.
//!
//! Nothing here asks an instrument anything. Discovery is the scanner's; this is
//! a person's word, shown beside it and never mistaken for it.

pub mod write;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

const CONFIG_INI: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/config.ini"));

/// Two VISA resources name the same place: case-blind, `TCPIP0::` = `TCPIP::`.
pub fn same_resource(a: &str, b: &str) -> bool {
    fn norm(r: &str) -> String {
        let r = r.trim().to_ascii_lowercase();
        match r.strip_prefix("tcpip0::") {
            Some(rest) => format!("tcpip::{rest}"),
            None => r,
        }
    }
    !a.trim().is_empty() && norm(a) == norm(b)
}

/// Where the declarations come from: the on-disk file (writable) when one is
/// found, else the compiled-in copy (shown, never written).
#[derive(Debug, Clone)]
pub struct Source {
    pub path: Option<PathBuf>,
    pub text: String,
}

impl Source {
    pub fn label(&self) -> String {
        self.path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "compiled-in".into())
    }
}

/// The on-disk file, if any: `APK_DECLARATIONS`, else `[declarations] paths`
/// at every ancestor of the working directory.
pub fn file_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var("APK_DECLARATIONS").ok().filter(|s| !s.trim().is_empty()) {
        return Some(PathBuf::from(p));
    }
    let config = std::env::var("APK_ENGINE_CONFIG").ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_else(|| CONFIG_INI.to_string());
    let config = apk_plugin_runner::ini_to_json(&config);
    let paths = config.pointer("/declarations/paths").and_then(Value::as_str).unwrap_or("").to_string();
    let mut dir = std::env::current_dir().ok()?;
    loop {
        for p in paths.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let candidate = dir.join(p);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        if !dir.pop() {
            return None;
        }
    }
}

/// Read the declarations now: the file when there is one (re-read on every
/// call — a person may have just written it), else the compiled-in copy.
pub fn source() -> Source {
    match file_path() {
        Some(path) => match std::fs::read_to_string(&path) {
            Ok(text) => Source { path: Some(path), text },
            Err(e) => {
                eprintln!("🛑 [DECLARED] {} did not read ({e}); showing the compiled-in copy", path.display());
                Source { path: None, text: apkaudio_known_devices::DECLARED_JSON.to_string() }
            }
        },
        None => Source { path: None, text: apkaudio_known_devices::DECLARED_JSON.to_string() },
    }
}

/// `declarations` out of a file's text, as `(locator, entry)` in key order.
pub fn entries(text: &str) -> Result<Vec<(String, Map<String, Value>)>, String> {
    let file: Value = serde_json::from_str(text).map_err(|e| format!("declared.json is not JSON: {e}"))?;
    let decls = file.get("declarations").and_then(Value::as_object)
        .ok_or_else(|| "declared.json has no `declarations` object".to_string())?;
    Ok(decls.iter()
        .filter_map(|(k, v)| v.as_object().map(|o| (k.clone(), o.clone())))
        .collect())
}

/// The catalogue the page picks a model from: `knownDevices.json`, compiled in.
pub fn models() -> Vec<Value> {
    let raw: Map<String, Value> = serde_json::from_str(apkaudio_known_devices::KNOWN_DEVICES_JSON).unwrap_or_default();
    let mut out: Vec<Value> = raw.into_iter().map(|(model, e)| json!({
        "model": model,
        "manufacturer": e.get("manufacturer").cloned().unwrap_or(Value::Null),
        "type": e.get("type").cloned().unwrap_or(Value::Null),
        "notes": e.get("notes").cloned().unwrap_or(Value::Null),
    })).collect();
    out.sort_by(|a, b| a["model"].as_str().cmp(&b["model"].as_str()));
    out
}

/// A model's catalogue entry.
pub fn catalogue(model: &str) -> Option<Map<String, Value>> {
    let raw: Map<String, Value> = serde_json::from_str(apkaudio_known_devices::KNOWN_DEVICES_JSON).ok()?;
    raw.get(model).and_then(Value::as_object).cloned()
}

fn text<'a>(o: &'a Map<String, Value>, k: &str) -> &'a str {
    o.get(k).and_then(Value::as_str).unwrap_or("")
}

/// What the roster says is at a declared place, judged against the
/// declaration. `identities` are the roster rows' `identity` objects.
pub fn live(locator: &str, entry: &Map<String, Value>, identities: &[&Map<String, Value>]) -> Value {
    let here: Vec<&&Map<String, Value>> = identities.iter()
        .filter(|id| same_resource(text(id, "resource"), locator))
        .collect();
    let declared = text(entry, "model");
    let unknown = |id: &Map<String, Value>| text(id, "make") == "Unknown" && text(id, "raw_idn").trim().is_empty();
    let online = |id: &Map<String, Value>| id.get("is_online").and_then(Value::as_bool).unwrap_or(false);
    let proof = |id: &Map<String, Value>| id.get("identified_at").and_then(Value::as_u64).filter(|t| *t > 0);
    // The instrument speaking now outranks everything; then a listing; then a memory.
    let speaking = here.iter().find(|id| !unknown(id) && online(id));
    let last_proof = here.iter().filter_map(|id| proof(id)).max();
    let (state, said) = match speaking {
        Some(id) => {
            let model = text(id, "model");
            if !declared.is_empty() && !model.trim().eq_ignore_ascii_case(declared.trim()) {
                ("mismatch", Some(model.to_string()))
            } else {
                ("seen", Some(model.to_string()))
            }
        }
        None if here.iter().any(|id| text(id, "status") == "listed") => ("silent", None),
        None if !here.is_empty() => ("silent", None),
        None => ("absent", None),
    };
    let mut v = json!({
        "state": state,
        "listed": here.iter().any(|id| text(id, "status") == "listed"),
        "last_proof": last_proof,
    });
    if let Some(model) = said {
        v["answered_as"] = json!(model);
    }
    if state == "mismatch" {
        let p = apkaudio_contracts::problems::problem("declaration_mismatch").detail(format!(
            "{locator} is declared a {declared}, and the instrument there answers *IDN? as {}. \
             The instrument is believed.", v["answered_as"].as_str().unwrap_or("?")));
        v["problem"] = serde_json::to_value(p).unwrap_or(Value::Null);
    }
    v
}

/// The DECLARED section: every declaration with its live state, the file it
/// came from, and whether this engine can write it.
pub fn view(src: &Source, roster: &Value) -> Value {
    let identities: Vec<&Map<String, Value>> = roster.as_array().into_iter().flatten()
        .filter_map(|row| row.get("identity").and_then(Value::as_object))
        .collect();
    let (list, error) = match entries(&src.text) {
        Ok(e) => (e, None),
        Err(e) => (Vec::new(), Some(e)),
    };
    let declarations: Vec<Value> = list.iter().map(|(locator, entry)| {
        let mut d = Value::Object(entry.clone());
        d["locator"] = json!(locator);
        if let Some(c) = catalogue(text(entry, "model")) {
            d["manufacturer"] = c.get("manufacturer").cloned().unwrap_or(Value::Null);
            d["type"] = c.get("type").cloned().unwrap_or(Value::Null);
        }
        d["live"] = live(locator, entry, &identities);
        d
    }).collect();
    let mut v = json!({
        "source": src.label(),
        "writable": src.path.is_some(),
        "declarations": declarations,
    });
    if let Some(e) = error {
        v["problem"] = serde_json::to_value(
            apkaudio_contracts::problems::problem("config_invalid").detail(format!("{}: {e}", src.label())))
            .unwrap_or(Value::Null);
    }
    v
}

/// Lay each declaration over the roster's Unknown at its place: the row reads
/// as the declared model (manufacturer and family from the catalogue), its
/// identity carrying `declared` (the declaration) and status `declared`. Its
/// liveness is untouched — a declaration is not an answer.
pub fn overlay(src: &Source, roster: &mut Value) {
    let Ok(list) = entries(&src.text) else { return };
    let Some(rows) = roster.as_array_mut() else { return };
    for row in rows {
        let Some(id) = row.get_mut("identity").and_then(Value::as_object_mut) else { continue };
        let resource = text(id, "resource").to_string();
        let Some((locator, entry)) = list.iter().find(|(l, _)| same_resource(l, &resource)) else { continue };
        let mut decl = entry.clone();
        decl.insert("locator".into(), json!(locator));
        let unknown = text(id, "make") == "Unknown" && text(id, "raw_idn").trim().is_empty();
        let model = text(entry, "model").to_string();
        if unknown && !model.is_empty() {
            if let Some(c) = catalogue(&model) {
                id.insert("make".into(), c.get("manufacturer").cloned().unwrap_or(json!("")));
                id.insert("family".into(), c.get("type").cloned().unwrap_or(json!("")));
            }
            id.insert("model".into(), json!(model));
            id.insert("status".into(), json!("declared"));
            if let Some(name) = row.get_mut("name") {
                *name = json!(format!("{} (declared)", model));
            }
        }
        if let Some(id) = row.get_mut("identity").and_then(Value::as_object_mut) {
            id.insert("declared".into(), Value::Object(decl));
        }
    }
}

/// The file's directory, for the note a write returns.
pub fn checkout_hint(path: &Path) -> String {
    format!("{} is a working-tree edit: commit it (git commit -- INSTRUMENTS/_komand/declared.json in \
             PODS/POD.THICK/INSTRUMENTS) to make it count — a declaration is hard-written, in git.",
            path.display())
}
