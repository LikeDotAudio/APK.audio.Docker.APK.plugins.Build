// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! ROAD-3680: what each box SAYS it is, carried onto its roster row.
//!
//! The Apple TV's AirPlay record says `model=AppleTV5,3`, Plugin-PLAYSTATION
//! says "PlayStation 5", the E5810's own page says "Agilent E5810" — and the
//! rows they belong to carried a vendor and a ping time, so the page's BIM
//! lookup had nothing to match. Every plugin already says it, in the one
//! shape every plugin shares: `Discovery/{proto}/{deviceId}/record` and its
//! `model`. Nothing here names a plugin or a device.
//!
//! WHICH ROW A RECORD IS — never by address (memory unreachable-is-dead):
//!   1. a MAC the record states (its serial, its id, its address), or else
//!   2. the mDNS host the record is named after (`Living-Room.local`, a cast
//!      id), when exactly one row's own mDNS announcement carries that name.
//!
//! WHAT IS NOT A MODEL (ROAD-3721) — read off the records themselves, never a
//! list of words:
//!   * a ROLE: a record that only heard the box (status `discovered`) and
//!     whose `model` names its own protocol ("SAP announcer" from `sap`) says
//!     what the box does on that wire, not what it is;
//!   * a HOSTED instance: when one plugin puts two instances on one row (a
//!     Chromecast Audio and the Cast group it leads, both `chromecast`), the
//!     row is one box, so that plugin's word alone cannot say which model is
//!     the box's; the one another plugin also states for the row wins
//!     (dnssd says "Chromecast Audio" too, nobody else says the group's). With
//!     no second witness nothing is dropped;
//!   * a HOSTED instance by its PLUGIN'S OWN CLASS (owner 2026-11-12): a
//!     record whose `protocol:deviceClass` is one config.ini's `[roster]
//!     hosted_classes` names (`chromecast:Speaker Group`) is a group the box
//!     hosts, not the box — its model never lands on the row, and a row the
//!     group's instance named takes the box's own instance's name. The group
//!     stays in BIM as a grouping (virtual part).

use std::net::IpAddr;
use std::sync::OnceLock;

use apkaudio_contracts::device_record::{DeviceRecord, DeviceRecordStatus};

use crate::net_utils::normalize_mac;
use crate::state::lifecycle::{ReportedThing, RowRef};
use crate::state::{BenchDevice, DiscoveryState};

/// The engine's config.ini, compiled in (APK_ENGINE_CONFIG names another).
const COMPILED_IN: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/config.ini"));

/// `[roster] hosted_classes`: (protocol, deviceClass) pairs, lower-cased.
fn parse_hosted_classes(text: &str) -> Vec<(String, String)> {
    let c = apk_plugin_runner::ini_to_json(text);
    let list = c.pointer("/roster/hosted_classes").and_then(|v| v.as_str()).unwrap_or("");
    list.split(',')
        .filter_map(|pair| pair.split_once(':'))
        .map(|(p, k)| (p.trim().to_ascii_lowercase(), k.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase()))
        .filter(|(p, k)| !p.is_empty() && !k.is_empty())
        .collect()
}

fn hosted_classes() -> &'static [(String, String)] {
    static CLASSES: OnceLock<Vec<(String, String)>> = OnceLock::new();
    CLASSES.get_or_init(|| {
        let text = std::env::var("APK_ENGINE_CONFIG").ok().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_else(|| COMPILED_IN.to_string());
        parse_hosted_classes(&text)
    })
}

/// The plugin's own class files this record as an instance the box HOSTS
/// (a Cast group), not the box.
fn hosted_by_class(rec: &DeviceRecord, classes: &[(String, String)]) -> bool {
    let class = rec.device_class.split_whitespace().collect::<Vec<_>>().join(" ");
    !class.is_empty()
        && classes.iter().any(|(p, k)| p.eq_ignore_ascii_case(rec.protocol.as_str()) && k.eq_ignore_ascii_case(&class))
}

/// A name compared as letters and digits only: `Living-Room.local` and
/// "Living Room" are one name, `52d67414-9f6a-…` and `…52d674149f6a…` too.
/// A RAOP instance is `<12 hex>@<name>` (`A61D0FBB7EAD@Living Room`): the
/// prefix is the AirPlay id, the name is after the `@`.
fn squash(s: &str) -> String {
    let s = s.trim();
    let s = match s.split_once('@') {
        Some((id, name)) if id.len() == 12 && id.chars().all(|c| c.is_ascii_hexdigit()) => name,
        _ => s,
    };
    let s = s.strip_suffix('.').unwrap_or(s);
    let s = s.strip_suffix(".local").unwrap_or(s);
    s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase()
}

/// The record's `model` when it is one: not empty, not `-`, not a DNS-SD
/// label (`_0000000000000e01`, `_gateway`), not a hardware address, and not
/// the record restating its own address (`WBS-32me.local`).
fn said_model(rec: &DeviceRecord) -> Option<String> {
    let model = rec.model.split_whitespace().collect::<Vec<_>>().join(" ");
    let octets: Vec<&str> = model.split(|c| c == ':' || c == '-').collect();
    let address_like = octets.len() >= 6 && octets.iter().all(|o| o.len() == 2 && o.chars().all(|c| c.is_ascii_hexdigit()));
    let restated = squash(&model) == squash(&rec.address);
    (model.chars().count() > 1 && model != "-" && !model.starts_with('_') && !address_like && !restated && !role(rec, &model))
        .then_some(model)
}

/// A merely discovered record whose model names its own protocol as a word
/// ("SAP announcer" from `sap`): the role it heard, not the box.
fn role(rec: &DeviceRecord, model: &str) -> bool {
    let proto = rec.protocol.as_str();
    !matches!(rec.status, DeviceRecordStatus::Identified)
        && model.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w.eq_ignore_ascii_case(proto))
}

/// One plugin, one row, several models: keep the ones a second witness (any
/// other plugin, or the gateway's page) also states for that row; with no
/// witness for any of them, keep them all. `said` = (row, rank, model, by).
fn keep_witnessed(said: &mut Vec<(usize, u8, String, String)>) {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let snapshot = said.clone();
    said.retain(|(row, _, model, by)| {
        let mine: Vec<&String> = snapshot.iter().filter(|s| s.0 == *row && s.3 == *by).map(|s| &s.2).collect();
        if mine.iter().all(|m| same(m, &mine[0][..])) {
            return true;
        }
        let witnessed = |m: &str| snapshot.iter().any(|s| s.0 == *row && s.3 != *by && same(&s.2, m));
        witnessed(model) || !mine.iter().any(|m| witnessed(m))
    });
}

/// THE BOX'S OWN INSTANCE IS ITS WITNESS (ROAD-3726). When one plugin's
/// records on a row were found by mDNS instances whose SRV records tell them
/// apart — one served as the box's own, another hosted by it (a Cast group it
/// leads) — the hosted one's model is not the box's: drop it. The .163 Google
/// Home leading "Upstairs" had no second plugin to witness it, so both models
/// stayed and "Google Cast Group" came first. `found_by` = (row, by, model, own).
fn drop_hosted(said: &mut Vec<(usize, u8, String, String)>, found_by: &[(usize, String, String, Option<bool>)]) {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let hosted = |row: usize, by: &str, model: &str| {
        let mine = |o: Option<bool>| found_by.iter().any(|f| f.0 == row && f.1 == by && f.3 == o);
        mine(Some(true))
            && found_by.iter().any(|f| f.0 == row && f.1 == by && same(&f.2, model) && f.3 == Some(false))
            && !found_by.iter().any(|f| f.0 == row && f.1 == by && same(&f.2, model) && f.3 != Some(false))
    };
    said.retain(|(row, _, model, by)| !hosted(*row, by, model));
}

/// NAMED AFTER THE BOX, NEVER THE GROUP IT HOSTS (owner 2026-11-12). A row
/// whose name is the mDNS instance a hosted-class record was found by takes
/// the instance the same plugin's box record was found by — when there is
/// exactly one; else the name stays (nothing is guessed).
fn rename_from_hosted(roster: &mut [BenchDevice], instances: &[(usize, String, String, bool)]) {
    for (i, d) in roster.iter_mut().enumerate() {
        if d.identity.is_some() {
            continue;
        }
        let Some((_, by, _, _)) = instances.iter().find(|f| f.0 == i && f.3 && f.2 == d.name) else { continue };
        let mut own = instances.iter().filter(|f| f.0 == i && !f.3 && &f.1 == by).map(|f| &f.2).collect::<Vec<_>>();
        own.sort();
        own.dedup();
        if let [name] = own[..] {
            d.name = name.clone();
        }
    }
}

/// The id after its `proto:` prefix.
fn id_tail(thing: &ReportedThing) -> &str {
    thing.device_id.split_once(':').map(|(_, t)| t).unwrap_or(&thing.device_id)
}

/// The row a record is: by a MAC it states, else by its mDNS host name.
/// `(row, by_mac, own)`: `own` says whether the mDNS instance it was found by
/// is the box's own (Some(true)) or one it hosts (Some(false)) — see
/// `mdns::is_own_instance`; None by MAC or when no SRV was heard.
fn row_for(roster: &[BenchDevice], thing: &ReportedThing, rec: &DeviceRecord) -> Option<(usize, bool, Option<bool>, Vec<String>)> {
    let open = |d: &BenchDevice| d.identity.is_none();
    let stated = [rec.serial.as_deref().unwrap_or(""), id_tail(thing), rec.address.as_str()];
    if let Some(mac) = stated.iter().find_map(|s| normalize_mac(s)) {
        if let Some(i) = roster.iter().position(|d| open(d) && d.mac.as_deref().and_then(normalize_mac).as_deref() == Some(&mac)) {
            return Some((i, true, None, Vec::new()));
        }
    }
    // NEVER AN ADDRESS: an IP in the address field names where, not who.
    let hosts: Vec<String> = stated
        .iter()
        .filter(|s| s.parse::<IpAddr>().is_err() && normalize_mac(s).is_none())
        .map(|s| squash(s))
        .filter(|s| s.len() >= 4)
        .collect();
    let names = |d: &BenchDevice| -> Vec<(String, String)> {
        d.services.iter().filter(|s| s.wire == "mdns" && !s.stale).map(|s| (squash(&s.name), s.name.clone())).filter(|n| !n.0.is_empty()).collect()
    };
    let matched = |d: &BenchDevice| -> Vec<String> {
        names(d).into_iter().filter(|(n, _)| hosts.iter().any(|h| n == h || (h.len() >= 16 && n.contains(h.as_str())))).map(|(_, raw)| raw).collect()
    };
    let mut hits = roster.iter().enumerate().filter(|(_, d)| open(d) && !matched(d).is_empty()).map(|(i, _)| i);
    match (hits.next(), hits.next()) {
        (Some(i), None) => {
            let names = matched(&roster[i]);
            let own: Vec<Option<bool>> = names.iter().map(|n| crate::mdns::is_own_instance(n)).collect();
            let own = if own.contains(&Some(true)) { Some(true) } else if !own.is_empty() && own.iter().all(|o| *o == Some(false)) { Some(false) } else { None };
            Some((i, false, own, names))
        }
        _ => None,
    }
}

impl DiscoveryState {
    /// Fill every row's `models` (see `BenchDevice::models`).
    pub(in crate::state) fn attach_models(&self, roster: &mut [BenchDevice]) {
        // (row, rank, model): rank 0 = the gateway's own page, then identified
        // records by MAC, by name, then merely discovered ones.
        let mut said: Vec<(usize, u8, String, String)> = Vec::new();
        let mut found_by: Vec<(usize, String, String, Option<bool>)> = Vec::new();
        // (row, plugin, mDNS instance it was found by, hosted by class?)
        let mut instances: Vec<(usize, String, String, bool)> = Vec::new();
        let classes = hosted_classes();
        for thing in self.reported.values() {
            let Some(rec) = thing.record.as_ref() else { continue };
            // This machine's own cards and the air around it (nic, wifi,
            // bluetooth) are hardware tables, not boxes on the LAN.
            if thing.rows.iter().any(|r| matches!(r, RowRef::Hardware(_))) {
                continue;
            }
            let hosted = hosted_by_class(rec, classes);
            if hosted {
                if let Some((row, _, _, names)) = row_for(roster, thing, rec) {
                    instances.extend(names.into_iter().map(|n| (row, rec.protocol.to_string(), n, true)));
                }
                continue;
            }
            let Some(model) = said_model(rec) else { continue };
            let Some((row, by_mac, own, names)) = row_for(roster, thing, rec) else { continue };
            instances.extend(names.into_iter().map(|n| (row, rec.protocol.to_string(), n, false)));
            let identified = matches!(rec.status, DeviceRecordStatus::Identified);
            said.push((row, 1 + u8::from(!identified) * 2 + u8::from(!by_mac), model.clone(), rec.protocol.to_string()));
            found_by.push((row, rec.protocol.to_string(), model, own));
        }
        drop_hosted(&mut said, &found_by);
        rename_from_hosted(roster, &instances);
        for (i, d) in roster.iter().enumerate() {
            if d.identity.is_none() {
                if let Some(model) = d.mac.as_deref().and_then(crate::scanner::gateway_model_for_mac) {
                    said.push((i, 0, model, String::new()));
                }
            }
        }
        keep_witnessed(&mut said);
        said.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        for (row, _, model, _) in said {
            let models = &mut roster[row].models;
            if !models.iter().any(|m| m.eq_ignore_ascii_case(&model)) {
                models.push(model);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::mdns::MdnsDiscovered;
    use crate::state::now_secs;
    use crate::state::test_support::*;
    use crate::state::wires::reported::test_feed::*;

    fn ping(st: &mut crate::state::DiscoveryState, ip: &str, mac: &str) {
        st.record_ping(crate::ping::PingSeen { ip: ip.into(), mac: Some(mac.into()), hostname: None, vendor: None, rtt_ms: Some(1.0) });
    }

    fn rec(protocol: &str, device_id: &str, address: &str, model: &str, serial: Option<&str>) -> serde_json::Value {
        let mut r = record(protocol, device_id, address, model, serde_json::json!({}));
        r.as_object_mut().unwrap().remove("extra");
        if let Some(s) = serial {
            r["serial"] = serde_json::json!(s);
        }
        r
    }

    /// The PS5 says its model under its MAC; the Apple TV under the mDNS
    /// host its AirPlay announcement named; a ping record's "-" and a DNS-SD
    /// label say nothing.
    #[test]
    fn a_box_carries_the_model_its_plugins_state() {
        let ps5 = "b4:1f:4d:47:7c:99";
        let atv = "28:ff:3c:8f:13:6a";
        let mut st = state_with_arp(&[("44.44.44.167", ps5), ("44.44.44.152", atv)]);
        ping(&mut st, "44.44.44.167", ps5);
        ping(&mut st, "44.44.44.152", atv);
        st.record_mdns(&MdnsDiscovered {
            service_type: "_raop._tcp".into(),
            plugin_token: "appletv".into(),
            device_name: "A61D0FBB7EAD@Living Room".into(),
            source_ip: "44.44.44.152".into(),
        });
        say_now(&mut st, "playstation", &rec("playstation", &format!("playstation:{ps5}"), "B41F4D477C99", "PlayStation 5", Some(ps5)));
        say_now(&mut st, "dnssd", &rec("dnssd", "dnssd:Living-Room.local", "Living-Room.local", "AppleTV5,3", None));
        say_now(&mut st, "ping", &rec("ping", "ping:B4:1F:4D:47:7C:99", "B4:1F:4D:47:7C:99", "-", None));
        say_now(&mut st, "dnssd", &rec("dnssd", "dnssd:PS5-477C99.local", "PS5-477C99.local", "_spotify", None));
        let roster = st.roster(now_secs(), st.presence_ttl());
        let row = |mac: &str| roster.iter().find(|d| d.mac.as_deref() == Some(mac)).expect("row");
        assert_eq!(row(ps5).models, ["PlayStation 5"]);
        assert_eq!(row(atv).models, ["AppleTV5,3"]);
    }

    /// An address is never who: a record that names only an IP files nowhere.
    #[test]
    fn an_address_alone_names_no_row() {
        let mac = "20:df:b9:9e:cd:4b";
        let mut st = state_with_arp(&[("44.44.44.155", mac)]);
        ping(&mut st, "44.44.44.155", mac);
        say_now(&mut st, "chromecast", &rec("chromecast", "chromecast:somewhere", "44.44.44.155", "Google Home Mini", None));
        let roster = st.roster(now_secs(), st.presence_ttl());
        assert!(roster.iter().all(|d| d.models.is_empty()), "{roster:?}");
    }

    /// ROAD-3721: the WBS-32me's SAP record (discovered, by its MAC) says
    /// "SAP announcer" — a role on the `sap` wire, not a model.
    #[test]
    fn a_role_its_protocol_names_is_not_a_model() {
        let mac = "00:07:f5:42:06:a2";
        let mut st = state_with_arp(&[("44.44.44.158", mac)]);
        ping(&mut st, "44.44.44.158", mac);
        let mut sap = rec("sap", "sap:00:07:F5:42:06:A2", "44.44.44.158", "SAP announcer", Some("00:07:F5:42:06:A2"));
        sap["status"] = serde_json::json!("discovered");
        say_now(&mut st, "sap", &sap);
        let roster = st.roster(now_secs(), st.presence_ttl());
        assert!(roster.iter().find(|d| d.mac.as_deref() == Some(mac)).unwrap().models.is_empty(), "{roster:?}");
    }

    /// ROAD-3721: a Chromecast Audio leading a Cast group carries both
    /// instances from `chromecast`; dnssd also says "Chromecast Audio", so
    /// the group's model drops. Without that second witness both stay.
    #[test]
    fn a_hosted_group_yields_to_the_witnessed_model() {
        let mac = "54:60:09:e5:07:ce";
        let host = "5587bfe38c16316332276dea2a38b946";
        let group = "68fc1b57-3d02-4b54-94a8-824b6fe64cd6";
        let mut st = state_with_arp(&[("44.44.44.154", mac)]);
        ping(&mut st, "44.44.44.154", mac);
        for name in [format!("Chromecast-Audio-{host}"), format!("Google-Cast-Group-{}-1", group.replace('-', ""))] {
            st.record_mdns(&MdnsDiscovered {
                service_type: "_googlecast._tcp".into(),
                plugin_token: "chromecast".into(),
                device_name: name,
                source_ip: "44.44.44.154".into(),
            });
        }
        say_now(&mut st, "chromecast", &rec("chromecast", &format!("chromecast:{host}"), "44.44.44.154", "Chromecast Audio", Some(host)));
        say_now(&mut st, "chromecast", &rec("chromecast", &format!("chromecast:{group}"), "44.44.44.154", "Google Cast Group", Some(group)));
        let models = |st: &crate::state::DiscoveryState| {
            st.roster(now_secs(), st.presence_ttl()).into_iter().find(|d| d.mac.as_deref() == Some(mac)).unwrap().models
        };
        assert_eq!(models(&st), ["Chromecast Audio", "Google Cast Group"]);
        let dashed = "5587bfe3-8c16-3163-3227-6dea2a38b946.local";
        say_now(&mut st, "dnssd", &rec("dnssd", &format!("dnssd:{dashed}"), dashed, "Chromecast Audio", None));
        assert_eq!(models(&st), ["Chromecast Audio"]);
    }

    /// ROAD-3726: .163, a Google Home leading the Cast group "Upstairs" —
    /// both instances from `chromecast`, no second plugin. The SRV records
    /// say which instance is the box's own: the row is named after it and the
    /// group's model drops. With no SRV heard, nothing changes.
    #[test]
    fn the_boxs_own_instance_names_the_row_and_its_hosted_group_drops() {
        let mac = "48:d6:d5:8d:d6:b7";
        let own_id = "fc04caeffad85c5cfec12c9d95b28993";
        let group = "6dd02efa-e3bb-4027-94c1-6b75059a499e";
        let host = "fc04caef-fad8-5c5c-fec1-2c9d95b28993";
        let group_instance = format!("Google-Cast-Group-{}-1", group.replace('-', ""));
        let own_instance = format!("Google-Home-{own_id}");
        let mut st = state_with_arp(&[("44.44.44.163", mac)]);
        ping(&mut st, "44.44.44.163", mac);
        // the group is heard first, as on the bench
        for name in [&group_instance, &own_instance] {
            st.record_mdns(&MdnsDiscovered {
                service_type: "_googlecast._tcp".into(),
                plugin_token: "chromecast".into(),
                device_name: name.clone(),
                source_ip: "44.44.44.163".into(),
            });
        }
        say_now(&mut st, "chromecast", &rec("chromecast", &format!("chromecast:{own_id}"), "44.44.44.163", "Google Home", Some(own_id)));
        say_now(&mut st, "chromecast", &rec("chromecast", &format!("chromecast:{group}"), "44.44.44.163", "Google Cast Group", Some(group)));
        let row = |st: &crate::state::DiscoveryState| {
            st.roster(now_secs(), st.presence_ttl()).into_iter().find(|d| d.mac.as_deref() == Some(mac)).unwrap()
        };
        let before = row(&st);
        assert_eq!(before.models.len(), 2, "no SRV heard: nothing assumed {:?}", before.models);
        for instance in [&group_instance, &own_instance] {
            crate::mdns::inspect_mdns_payload(&crate::mdns::tests_support::srv_message(instance, host), "44.44.44.163");
        }
        let after = row(&st);
        assert_eq!(after.name, own_instance);
        assert_eq!(after.models, ["Google Home"]);
    }

    /// ROAD-3721 (owner 2026-11-12): the plugin's own class says which
    /// record is the group. .163, a Google Home leading "Upstairs", no SRV
    /// heard and no second plugin: the record chromecast files under
    /// "Speaker Group" carries no model onto the row, and the row the group's
    /// instance named (heard first) takes the box's own instance's name.
    #[test]
    fn the_plugins_group_class_marks_the_hosted_instance() {
        let mac = "48:d6:d5:8d:d6:b8";
        let own_id = "ac04caeffad85c5cfec12c9d95b28993";
        let group = "7dd02efa-e3bb-4027-94c1-6b75059a499e";
        let group_instance = format!("Google-Cast-Group-{}-1", group.replace('-', ""));
        let own_instance = format!("Google-Home-{own_id}");
        let mut st = state_with_arp(&[("44.44.44.173", mac)]);
        ping(&mut st, "44.44.44.173", mac);
        for name in [&group_instance, &own_instance] {
            st.record_mdns(&MdnsDiscovered {
                service_type: "_googlecast._tcp".into(),
                plugin_token: "chromecast".into(),
                device_name: name.clone(),
                source_ip: "44.44.44.173".into(),
            });
        }
        let mut home = rec("chromecast", &format!("chromecast:{own_id}"), "44.44.44.173", "Google Home", Some(own_id));
        home["deviceClass"] = serde_json::json!("Speaker");
        let mut cast_group = rec("chromecast", &format!("chromecast:{group}"), "44.44.44.173", "Google Cast Group", Some(group));
        cast_group["deviceClass"] = serde_json::json!("Speaker Group");
        say_now(&mut st, "chromecast", &home);
        say_now(&mut st, "chromecast", &cast_group);
        let row = st.roster(now_secs(), st.presence_ttl()).into_iter().find(|d| d.mac.as_deref() == Some(mac)).unwrap();
        assert_eq!(row.models, ["Google Home"]);
        assert_eq!(row.name, own_instance);
    }

    /// The class field counts only for the protocol config.ini pairs it with,
    /// and a box the group alone names keeps its name (no box record to name it).
    #[test]
    fn a_class_counts_only_for_its_own_plugin() {
        let classes = super::parse_hosted_classes("[roster]\nhosted_classes = chromecast:Speaker  Group, bogus, :x\n");
        assert_eq!(classes, [("chromecast".to_string(), "speaker group".to_string())]);
        let mut r: apkaudio_contracts::device_record::DeviceRecord = serde_json::from_value(rec("chromecast", "chromecast:x", "h.local", "G", None)).unwrap();
        r.device_class = "SPEAKER group".into();
        assert!(super::hosted_by_class(&r, &classes));
        let mut other: apkaudio_contracts::device_record::DeviceRecord = serde_json::from_value(rec("dnssd", "dnssd:x", "h.local", "G", None)).unwrap();
        other.device_class = "Speaker Group".into();
        assert!(!super::hosted_by_class(&other, &classes));
        assert!(super::parse_hosted_classes("[roster]\n").is_empty());
    }

    /// The gateway's own page names its model under the MAC it states.
    #[test]
    fn the_gateway_row_carries_what_its_page_said() {
        let gw = "00:30:d3:01:02:03";
        let mut st = state_with_arp(&[("44.44.44.222", gw)]);
        ping(&mut st, "44.44.44.222", gw);
        crate::scanner::remember_gateway_identity(gw, "Agilent E5810");
        let roster = st.roster(now_secs(), st.presence_ttl());
        assert_eq!(roster.iter().find(|d| d.mac.as_deref() == Some(gw)).unwrap().models, ["Agilent E5810"]);
    }
}
