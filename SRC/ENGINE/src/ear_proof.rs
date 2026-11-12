// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! LISTEN-ONLY UNITS ARE PROVEN BY EAR (owner, 2026-11-12) — the engine's half.
//!
//! The VISA agent writes a declared listen-only unit's on-connect command (the
//! HP 3235's `OPEN 000-999`: every relay clicks) and, when it went without
//! error, its document carries `ear_check` — the question, and when it was
//! asked. Nothing the unit sends can prove it; a person's ear can. The Discovery
//! page's card asks, once per connect (a card, never a popup), and the answer
//! goes back LIVE on `<device>/EarProof` beside its `Write`. The agent owns the
//! verdict (`ear_proven_at`, status `proven by ear`); this module only finds the
//! document in the engine's copy of the device tree (`capture`), lays it on the
//! roster row for the page, and says the answer.

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

use crate::bus_topics::PROTOCOLS;
use crate::capture::Leaf;

/// The live leaf beside a unit's `Write` that carries the person's answer.
pub const LEAF: &str = "EarProof";

/// The VISA document at `<Protocols>visa/Device/<Type>/<Model>/<Dev>` whose
/// resource is `resource` and which carries an ear check: (its topic, the doc).
pub fn find(tree: &BTreeMap<String, Leaf>, resource: &str) -> Option<(String, Map<String, Value>)> {
    let root = format!("{}visa/Device/", *PROTOCOLS);
    tree.range(root.clone()..).take_while(|(t, _)| t.starts_with(&root)).find_map(|(topic, leaf)| {
        if topic[root.len()..].split('/').count() != 3 {
            return None;
        }
        let Ok(Value::Object(doc)) = serde_json::from_str::<Value>(&leaf.value) else { return None };
        let same = doc.get("resource").and_then(Value::as_str)
            .is_some_and(|r| crate::declarations::same_resource(r, resource));
        (same && doc.get("ear_check").is_some_and(Value::is_object)).then(|| (topic.clone(), doc))
    })
}

/// What the page needs to ask, or to say what was heard.
fn ear_of(topic: &str, doc: &Map<String, Value>) -> Value {
    json!({
        "topic": topic,
        "check": doc.get("ear_check").cloned().unwrap_or(Value::Null),
        "proven_at": doc.get("ear_proven_at").cloned().unwrap_or(Value::Null),
        "status": doc.get("status").cloned().unwrap_or(Value::Null),
    })
}

/// Every roster row whose VISA document carries an ear check gets `identity.ear`.
pub fn overlay(tree: &BTreeMap<String, Leaf>, roster: &mut Value) {
    let Some(rows) = roster.as_array_mut() else { return };
    for row in rows {
        let Some(id) = row.get_mut("identity").and_then(Value::as_object_mut) else { continue };
        let resource = id.get("resource").and_then(Value::as_str).unwrap_or("").to_string();
        if resource.is_empty() {
            continue;
        }
        if let Some((topic, doc)) = find(tree, &resource) {
            id.insert("ear".into(), ear_of(&topic, &doc));
        }
    }
}

/// Where the answer for the unit at `topic` goes.
pub fn answer_topic(topic: &str) -> String {
    format!("{topic}/{LEAF}")
}

/// Why this answer cannot be sent now, or None: the ask must be open (asked,
/// not yet answered) and the answer must be for THIS ask.
pub fn refuse(doc: &Map<String, Value>, asked_at: Option<u64>) -> Option<String> {
    let check = doc.get("ear_check")?;
    let open_at = check.get("asked_at").and_then(Value::as_u64);
    if check.get("answer").is_some() {
        return Some(format!("already answered ({}) for this connect — the card asks once",
                            check["answer"].as_str().unwrap_or("?")));
    }
    match (open_at, asked_at) {
        (None, _) => Some("nothing has been asked yet".into()),
        (Some(open), Some(a)) if a != open => Some(format!("stale: that card asked at {a}; the open ask is {open}")),
        _ => None,
    }
}

/// The answer as the agent reads it (never retained).
pub fn answer_payload(heard: bool, asked_at: Option<u64>, now: u64) -> String {
    let mut v = json!({"heard": heard, "answered_at": now});
    if let Some(a) = asked_at {
        v["asked_at"] = json!(a);
    }
    v.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "APK.audio/System/Protocols/visa/Device/Router/3235/Dev710";

    fn tree(doc: Value) -> BTreeMap<String, Leaf> {
        let mut t = BTreeMap::new();
        crate::capture::record(&mut t, DOC, doc.to_string().as_bytes(), true, 1);
        crate::capture::record(&mut t, &format!("{DOC}/Reply"), br#"{"resource":"TCPIP::44.44.44.222::gpib7,10::INSTR"}"#, false, 1);
        t
    }

    fn asked(answer: Option<&str>) -> Value {
        let mut check = json!({"asked_at": 100, "command": "OPEN 000-999",
                               "question": "Did you hear all the relays click open and close?"});
        if let Some(a) = answer {
            check["answer"] = json!(a);
            check["answered_at"] = json!(130);
        }
        json!({"resource": "TCPIP::44.44.44.222::gpib7,10::INSTR", "status": "declared", "ear_check": check})
    }

    #[test]
    fn the_roster_row_carries_the_open_ask() {
        let t = tree(asked(None));
        let mut roster = json!([{"identity": {"resource": "TCPIP0::44.44.44.222::gpib7,10::INSTR"}},
                                {"identity": {"resource": "TCPIP0::44.44.44.222::gpib7,11::INSTR"}}]);
        overlay(&t, &mut roster);
        let ear = &roster[0]["identity"]["ear"];
        assert_eq!(ear["topic"], DOC, "the document, not its Reply leaf");
        assert_eq!(ear["check"]["question"], "Did you hear all the relays click open and close?");
        assert!(roster[1]["identity"].get("ear").is_none(), "another unit asks nothing");
    }

    #[test]
    fn a_unit_without_an_ear_check_is_not_found() {
        let t = tree(json!({"resource": "TCPIP::44.44.44.222::gpib7,10::INSTR", "status": "declared"}));
        assert!(find(&t, "TCPIP::44.44.44.222::gpib7,10::INSTR").is_none());
    }

    #[test]
    fn an_answer_is_for_the_open_ask_only() {
        let open = asked(None);
        let doc = open.as_object().unwrap();
        assert_eq!(refuse(doc, Some(100)), None);
        assert_eq!(refuse(doc, None), None);
        assert!(refuse(doc, Some(99)).unwrap().contains("stale"));
        let done = asked(Some("heard"));
        assert!(refuse(done.as_object().unwrap(), Some(100)).unwrap().contains("already answered"));
        assert_eq!(answer_topic(DOC), format!("{DOC}/EarProof"));
        let p: Value = serde_json::from_str(&answer_payload(true, Some(100), 130)).unwrap();
        assert_eq!(p, json!({"heard": true, "asked_at": 100, "answered_at": 130}));
    }
}
