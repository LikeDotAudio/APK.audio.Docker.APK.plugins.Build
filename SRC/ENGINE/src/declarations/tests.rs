// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The DECLARED section's rules: a person's word is shown beside discovery,
//! laid over an Unknown, never mistaken for an answer, and written only valid.

use serde_json::{json, Value};

use super::write::{apply, Edit};
use super::*;

const R10: &str = "TCPIP::44.44.44.222::gpib7,10::INSTR";

fn file() -> String {
    json!({"schemaVersion": 1, "declarations": {
        R10: {"model": "3235", "tag": "BENCH-MATRIX-1", "declared_by": "Anthony Kuzub", "declared_at": "2026-11-05"}
    }}).to_string()
}

fn src() -> Source {
    Source { path: None, text: file() }
}

/// The engine's Unknown row at GPIB 10 (its own spelling, TCPIP0::).
fn roster_with(identity: Value) -> Value {
    json!([{ "key": "res:x", "name": "Unknown @ gpib7,10", "identity": identity }])
}

fn unknown_listed() -> Value {
    json!({"make": "Unknown", "model": "Unknown", "family": "Unknown", "raw_idn": "",
           "resource": "TCPIP0::44.44.44.222::gpib7,10::INSTR", "status": "listed",
           "is_online": false, "identified_at": 0})
}

#[test]
fn the_shipped_file_declares_gpib_10_the_3235() {
    let e = entries(apkaudio_known_devices::DECLARED_JSON).unwrap();
    let (_, d) = e.iter().find(|(l, _)| same_resource(l, "TCPIP0::44.44.44.222::gpib7,10::INSTR")).unwrap();
    assert_eq!(d["model"], "3235");
}

#[test]
fn a_silent_declared_switcher_reads_as_the_3235_and_is_not_verified() {
    let mut roster = roster_with(unknown_listed());
    let v = view(&src(), &roster);
    let d = &v["declarations"][0];
    assert_eq!(d["live"]["state"], "silent", "listed, not answering: declared, never verified");
    assert_eq!(d["live"]["last_proof"], Value::Null, "no proof of its own");
    assert_eq!(d["type"], "Router");
    overlay(&src(), &mut roster);
    let id = &roster[0]["identity"];
    assert_eq!((id["model"].as_str(), id["family"].as_str(), id["status"].as_str()),
               (Some("3235"), Some("Router"), Some("declared")));
    assert!(id["make"].as_str().unwrap().contains("HP"));
    assert_eq!(id["is_online"], false, "a declaration is not an answer");
    assert_eq!(id["declared"]["tag"], "BENCH-MATRIX-1");
}

#[test]
fn an_answer_is_seen_or_a_mismatch_and_the_instrument_is_believed() {
    let mut speaking = unknown_listed();
    speaking["make"] = json!("HP");
    speaking["model"] = json!("3235");
    speaking["raw_idn"] = json!("HP,3235,0,1");
    speaking["is_online"] = json!(true);
    speaking["identified_at"] = json!(1_793_000_000u64);
    assert_eq!(view(&src(), &roster_with(speaking.clone()))["declarations"][0]["live"]["state"], "seen");

    speaking["model"] = json!("34401A");
    let mut roster = roster_with(speaking);
    let live = &view(&src(), &roster)["declarations"][0]["live"];
    assert_eq!(live["state"], "mismatch");
    assert_eq!(live["problem"]["code"], "declaration_mismatch");
    assert_eq!(live["answered_as"], "34401A");
    overlay(&src(), &mut roster);
    assert_eq!(roster[0]["identity"]["model"], "34401A", "the instrument's own answer stands");
}

#[test]
fn nothing_seen_at_a_declared_place_is_absent() {
    assert_eq!(view(&src(), &json!([]))["declarations"][0]["live"]["state"], "absent");
}

#[test]
fn declare_confirm_withdraw_round_trip_and_refuse_what_is_not_valid() {
    let now = "2026-11-05T12:00:00Z";
    let at = "TCPIP0::44.44.44.222::gpib7,30,3::INSTR";
    let (text, _) = apply(&file(), &Edit::Declare {
        locator: at.into(), model: "66104A".into(), tag: "".into(), note: "slot 3".into(), by: "Anthony".into(),
    }, now).unwrap();
    let e = entries(&text).unwrap();
    let (_, d) = e.iter().find(|(l, _)| l == at).expect("written at the locator");
    assert_eq!((d["model"].as_str(), d["declared_by"].as_str(), d["declared_at"].as_str()),
               (Some("66104A"), Some("Anthony"), Some(now)));

    // OK, got it — by the engine's own spelling of the owner's locator.
    let (text, w) = apply(&text, &Edit::Confirm {
        locator: "TCPIP0::44.44.44.222::gpib7,10::INSTR".into(), by: "Anthony".into() }, now).unwrap();
    assert_eq!(w["locator"], R10, "the existing key, not a twin");
    let e = entries(&text).unwrap();
    let (_, d) = e.iter().find(|(l, _)| l == R10).unwrap();
    assert_eq!((d["confirmed_by"].as_str(), d["confirmed_at"].as_str()), (Some("Anthony"), Some(now)));
    assert_eq!(d["model"], "3235", "a confirmation changes nothing else");

    let (text, _) = apply(&text, &Edit::Withdraw { locator: at.into(), by: "Anthony".into() }, now).unwrap();
    assert!(entries(&text).unwrap().iter().all(|(l, _)| l != at));
    assert!(text.ends_with("}\n") && text.contains("\"schemaVersion\": 1"), "the rest of the file is kept");

    for (edit, why) in [
        (Edit::Declare { locator: at.into(), model: "NOT-A-MODEL".into(), tag: "".into(), note: "".into(), by: "A".into() }, "unknown model"),
        (Edit::Declare { locator: at.into(), model: "".into(), tag: "0".into(), note: "".into(), by: "A".into() }, "placeholder tag"),
        (Edit::Declare { locator: at.into(), model: "3235".into(), tag: "".into(), note: "".into(), by: " ".into() }, "nobody"),
        (Edit::Declare { locator: "".into(), model: "3235".into(), tag: "".into(), note: "".into(), by: "A".into() }, "nowhere"),
        (Edit::Declare { locator: "http://x::y".into(), model: "3235".into(), tag: "".into(), note: "".into(), by: "A".into() }, "not VISA"),
        (Edit::Confirm { locator: "TCPIP::1.2.3.4::INSTR".into(), by: "A".into() }, "nothing to confirm"),
    ] {
        let r = apply(&file(), &edit, now).expect_err(why);
        assert_eq!(r.code, "bad_input", "{why}");
        assert_eq!(r.card()["code"], "bad_input");
        assert!(r.card()["fix"].as_array().is_some_and(|f| !f.is_empty()), "a way back: {why}");
    }
    assert_eq!(apply("{", &Edit::Confirm { locator: R10.into(), by: "A".into() }, now).unwrap_err().code,
               "config_invalid");
}

#[test]
fn a_whole_write_replaces_the_file_and_leaves_no_temp() {
    let dir = std::env::temp_dir().join(format!("apk-declared-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("declared.json");
    std::fs::write(&path, file()).unwrap();
    super::write::write_whole(&path, "{\"declarations\":{}}\n").unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"declarations\":{}}\n");
    assert!(!dir.join("declared.json.tmp").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
