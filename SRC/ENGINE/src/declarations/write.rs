// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Writing the hard-written file: Declare…, OK got it, Withdraw.
//!
//! Every edit is validated before a byte is written, and refused with a
//! problem card (contracts/problems) naming what is wrong — never a guess:
//! a model must be a key of `knownDevices.json`, a tag a usable serial, a
//! person must say who they are. The file is rewritten whole (temp file +
//! rename in its own directory, so a reader never sees half of it), and the
//! reply says plainly that the change is a working-tree edit to commit.

use std::path::Path;

use serde_json::{json, Map, Value};

use super::same_resource;

/// One edit a person asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    /// Say what is at `locator` (a model, a tag, or both).
    Declare { locator: String, model: String, tag: String, note: String, by: String },
    /// "OK, got it": a person looked and agrees with the declaration there.
    Confirm { locator: String, by: String },
    /// Take a declaration back.
    Withdraw { locator: String, by: String },
}

/// Why an edit was refused: a problems-catalogue code and the detail.
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    pub code: &'static str,
    pub detail: String,
}

impl Refusal {
    fn bad(detail: impl Into<String>) -> Self {
        Refusal { code: "bad_input", detail: detail.into() }
    }
    pub fn card(&self) -> Value {
        serde_json::to_value(apkaudio_contracts::problems::problem(self.code).detail(self.detail.clone()))
            .unwrap_or(Value::Null)
    }
}

/// A tag that is no identity at all ("0", "n/a") is refused, as VISA does.
fn usable_tag(tag: &str) -> bool {
    let t = tag.trim();
    !t.is_empty()
        && !t.contains(char::is_whitespace)
        && !t.chars().all(|c| c == '0')
        && !["n/a", "na", "none", "unknown", "null", "-"].contains(&t.to_ascii_lowercase().as_str())
}

fn check_locator(locator: &str) -> Result<(), Refusal> {
    let l = locator.trim();
    if l.is_empty() {
        return Err(Refusal::bad("No locator: say where the instrument is (its VISA resource, tty or USB port)."));
    }
    if l.len() > 200 || l.chars().any(char::is_control) || l.contains('"') {
        return Err(Refusal::bad(format!("`{l}` is not a locator.")));
    }
    if l.contains("::") {
        let upper = l.to_ascii_uppercase();
        if !["TCPIP", "GPIB", "USB", "ASRL", "VXI"].iter().any(|p| upper.starts_with(p)) {
            return Err(Refusal::bad(format!("`{l}` is not a VISA resource (TCPIP…, GPIB…, USB…, ASRL…).")));
        }
    }
    Ok(())
}

fn check_by(by: &str) -> Result<String, Refusal> {
    let b = by.trim();
    if b.is_empty() {
        return Err(Refusal::bad("Say who you are: a declaration is a person's word, and it carries their name."));
    }
    if b.len() > 80 || b.chars().any(char::is_control) {
        return Err(Refusal::bad("That name is not one a person writes."));
    }
    Ok(b.to_string())
}

/// The key already holding this place, in either board spelling.
fn existing_key(decls: &Map<String, Value>, locator: &str) -> Option<String> {
    decls.keys().find(|k| *k == locator || (locator.contains("::") && same_resource(k, locator))).cloned()
}

/// Apply one edit to a file's text; the new text, or why not. `now` is the
/// ISO 8601 time stamped on it.
pub fn apply(text: &str, edit: &Edit, now: &str) -> Result<(String, Value), Refusal> {
    let mut file: Value = serde_json::from_str(text).map_err(|e| Refusal {
        code: "config_invalid", detail: format!("declared.json is not JSON ({e}) — fix it by hand first"),
    })?;
    let Some(decls) = file.get_mut("declarations").and_then(Value::as_object_mut) else {
        return Err(Refusal { code: "config_invalid", detail: "declared.json has no `declarations` object".into() });
    };
    let written = match edit {
        Edit::Declare { locator, model, tag, note, by } => {
            check_locator(locator)?;
            let by = check_by(by)?;
            let (model, tag) = (model.trim(), tag.trim());
            if model.is_empty() && tag.is_empty() {
                return Err(Refusal::bad("Name a model (from knownDevices.json), a tag, or both."));
            }
            if !model.is_empty() && super::catalogue(model).is_none() {
                return Err(Refusal::bad(format!(
                    "`{model}` is not a model in knownDevices.json. Pick one from the list, or add the model to the catalogue first.")));
            }
            if !tag.is_empty() && !usable_tag(tag) {
                return Err(Refusal::bad(format!("`{tag}` cannot be an asset tag: one word, not a placeholder like 0 or n/a.")));
            }
            let key = existing_key(decls, locator.trim()).unwrap_or_else(|| locator.trim().to_string());
            let mut entry = Map::new();
            if !model.is_empty() {
                entry.insert("model".into(), json!(model));
            }
            if !tag.is_empty() {
                entry.insert("tag".into(), json!(tag));
            }
            entry.insert("declared_by".into(), json!(by));
            entry.insert("declared_at".into(), json!(now));
            if !note.trim().is_empty() {
                entry.insert("note".into(), json!(note.trim()));
            }
            // A new word replaces the old one, and any confirmation of the old.
            decls.insert(key.clone(), Value::Object(entry.clone()));
            json!({ "locator": key, "declaration": entry })
        }
        Edit::Confirm { locator, by } => {
            let by = check_by(by)?;
            let Some(key) = existing_key(decls, locator.trim()) else {
                return Err(Refusal::bad(format!("Nothing is declared at `{}` to confirm — declare it first.", locator.trim())));
            };
            let entry = decls.get_mut(&key).and_then(Value::as_object_mut)
                .ok_or_else(|| Refusal { code: "config_invalid", detail: format!("`{key}` is not an object") })?;
            entry.insert("confirmed_by".into(), json!(by));
            entry.insert("confirmed_at".into(), json!(now));
            json!({ "locator": key, "declaration": entry.clone() })
        }
        Edit::Withdraw { locator, by } => {
            check_by(by)?;
            let Some(key) = existing_key(decls, locator.trim()) else {
                return Err(Refusal::bad(format!("Nothing is declared at `{}`.", locator.trim())));
            };
            let old = decls.remove(&key);
            json!({ "locator": key, "withdrawn": old })
        }
    };
    let mut out = serde_json::to_string_pretty(&file).map_err(|e| Refusal { code: "save_failed", detail: e.to_string() })?;
    out.push('\n');
    Ok((out, written))
}

/// Write `text` over `path`, whole: a temp file beside it, then a rename.
pub fn write_whole(path: &Path, text: &str) -> Result<(), Refusal> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)
        .and_then(|_| std::fs::rename(&tmp, path))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            Refusal { code: "save_failed", detail: format!("{}: {e}", path.display()) }
        })
}
