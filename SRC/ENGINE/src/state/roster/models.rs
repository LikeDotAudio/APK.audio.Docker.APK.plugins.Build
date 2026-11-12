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

use std::net::IpAddr;

use apkaudio_contracts::device_record::{DeviceRecord, DeviceRecordStatus};

use crate::net_utils::normalize_mac;
use crate::state::lifecycle::{ReportedThing, RowRef};
use crate::state::{BenchDevice, DiscoveryState};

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
    (model.chars().count() > 1 && model != "-" && !model.starts_with('_') && !address_like && !restated).then_some(model)
}

/// The id after its `proto:` prefix.
fn id_tail(thing: &ReportedThing) -> &str {
    thing.device_id.split_once(':').map(|(_, t)| t).unwrap_or(&thing.device_id)
}

/// The row a record is: by a MAC it states, else by its mDNS host name.
/// `(row, by_mac)`.
fn row_for(roster: &[BenchDevice], thing: &ReportedThing, rec: &DeviceRecord) -> Option<(usize, bool)> {
    let open = |d: &BenchDevice| d.identity.is_none();
    let stated = [rec.serial.as_deref().unwrap_or(""), id_tail(thing), rec.address.as_str()];
    if let Some(mac) = stated.iter().find_map(|s| normalize_mac(s)) {
        if let Some(i) = roster.iter().position(|d| open(d) && d.mac.as_deref().and_then(normalize_mac).as_deref() == Some(&mac)) {
            return Some((i, true));
        }
    }
    // NEVER AN ADDRESS: an IP in the address field names where, not who.
    let hosts: Vec<String> = stated
        .iter()
        .filter(|s| s.parse::<IpAddr>().is_err() && normalize_mac(s).is_none())
        .map(|s| squash(s))
        .filter(|s| s.len() >= 4)
        .collect();
    let names = |d: &BenchDevice| -> Vec<String> {
        d.services.iter().filter(|s| s.wire == "mdns" && !s.stale).map(|s| squash(&s.name)).filter(|n| !n.is_empty()).collect()
    };
    let claims = |d: &BenchDevice| names(d).iter().any(|n| hosts.iter().any(|h| n == h || (h.len() >= 16 && n.contains(h.as_str()))));
    let mut hits = roster.iter().enumerate().filter(|(_, d)| open(d) && claims(d)).map(|(i, _)| i);
    match (hits.next(), hits.next()) {
        (Some(i), None) => Some((i, false)),
        _ => None,
    }
}

impl DiscoveryState {
    /// Fill every row's `models` (see `BenchDevice::models`).
    pub(in crate::state) fn attach_models(&self, roster: &mut [BenchDevice]) {
        // (row, rank, model): rank 0 = the gateway's own page, then identified
        // records by MAC, by name, then merely discovered ones.
        let mut said: Vec<(usize, u8, String)> = Vec::new();
        for thing in self.reported.values() {
            let Some(rec) = thing.record.as_ref() else { continue };
            // This machine's own cards and the air around it (nic, wifi,
            // bluetooth) are hardware tables, not boxes on the LAN.
            if thing.rows.iter().any(|r| matches!(r, RowRef::Hardware(_))) {
                continue;
            }
            let Some(model) = said_model(rec) else { continue };
            let Some((row, by_mac)) = row_for(roster, thing, rec) else { continue };
            let identified = matches!(rec.status, DeviceRecordStatus::Identified);
            said.push((row, 1 + u8::from(!identified) * 2 + u8::from(!by_mac), model));
        }
        for (i, d) in roster.iter().enumerate() {
            if d.identity.is_none() {
                if let Some(model) = d.mac.as_deref().and_then(crate::scanner::gateway_model_for_mac) {
                    said.push((i, 0, model));
                }
            }
        }
        said.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        for (row, _, model) in said {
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
