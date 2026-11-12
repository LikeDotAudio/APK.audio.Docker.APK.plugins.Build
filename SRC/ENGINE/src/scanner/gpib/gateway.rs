// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Asking an E5810-style gateway who is listening on its bus.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use super::names::is_gpib_device_name;

/// ── WHO IS ON THE BUS: ASK THE GATEWAY, DON'T GUESS 30 ADDRESSES.
///
/// An E5810 answers "Find" from its own Instruments page with the SICL
/// address of every listener on its bus — `gpib7,2 gpib7,4 gpib7,5 gpib7,6
/// gpib7,11 gpib7,16` on this bench — in ~0.2s, because the GATEWAY does a
/// bus-level find rather than opening a link per address. Opening links is
/// what the walk below does, and measured it is the wrong tool: an EMPTY
/// address costs the gateway 3–4s to give up on, and the bus serves one
/// transaction at a time, so four walkers queued real instruments behind
/// empty ones until their reads timed out (34401A at gpib7,5 → error 15 while
/// gpib7,3/7/8 were in flight). The 4-wide walk found 2 of 6; one at a time it
/// found all 6 but took 97s.
pub const GATEWAY_FIND_PATH: &str = "/html/instrumentspage.html?whichbutton=find&timeout=2";

/// The GPIB device names a gateway reports as present, from its Find page.
/// `None` when the gateway has no such page (not an E5810-style unit) or did
/// not answer; `Some(empty)` is a real answer — nothing is on the bus.
pub fn gateway_listeners(ip: &str) -> Option<Vec<String>> {
    let socket_addr = format!("{ip}:80").to_socket_addrs().ok()?.next()?;
    let mut stream = TcpStream::connect_timeout(&socket_addr, Duration::from_millis(800)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    stream.set_write_timeout(Some(Duration::from_secs(2))).ok()?;
    let req = format!(
        "GET {GATEWAY_FIND_PATH} HTTP/1.0\r\nHost: {ip}\r\nUser-Agent: apk-discovery\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).ok()?;
    let mut body = Vec::new();
    let _ = stream.take(256 * 1024).read_to_end(&mut body);
    let listeners = parse_listeners(&String::from_utf8_lossy(&body))?;
    // It IS a gateway: learn what it says it is (ROAD-3680), at most hourly.
    learn_gateway_identity(ip);
    Some(listeners)
}

/// ── WHAT THE GATEWAY SAYS IT IS (ROAD-3680). The E5810's home page is titled
/// `Agilent E5810 (00-30-D3-05-70-7E)`: its model and its own MAC. Its row on
/// the roster is a ping row (vendor and RTT only) whose MAC thirteen GPIB
/// instruments also carry, so the BIM library can only tell it apart by
/// model. The page names the MAC itself, so the model is filed under the MAC
/// the box states — identity is the MAC, never the address it was fetched from.
///
/// ONE GET OF THE STATIC HOME PAGE, NOT THE BUS. `/` is the frameset a browser
/// opens first; it walks nothing. Asked only of a host whose Find page already
/// proved it a gateway, and at most once per [`GATEWAY_TITLE_EVERY_SECS`].
pub const GATEWAY_HOME_PATH: &str = "/";
pub const GATEWAY_TITLE_EVERY_SECS: u64 = 3600;

fn gateway_asked() -> &'static Mutex<HashMap<String, u64>> {
    static ASKED: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
    ASKED.get_or_init(|| Mutex::new(HashMap::new()))
}

fn gateway_models() -> &'static Mutex<HashMap<String, String>> {
    static MODELS: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    MODELS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The model a gateway's own page stated, by the MAC that page stated.
pub fn gateway_model_for_mac(mac: &str) -> Option<String> {
    let mac = crate::net_utils::normalize_mac(mac)?;
    gateway_models().lock().ok()?.get(&mac).cloned()
}

/// File what a gateway's page said (also the tests' door).
pub fn remember_gateway_identity(mac: &str, model: &str) {
    if let (Some(mac), Ok(mut map)) = (crate::net_utils::normalize_mac(mac), gateway_models().lock()) {
        map.insert(mac, model.to_string());
    }
}

fn learn_gateway_identity(ip: &str) {
    let now = crate::state::now_secs();
    {
        let Ok(mut asked) = gateway_asked().lock() else { return };
        if asked.get(ip).is_some_and(|at| now.saturating_sub(*at) < GATEWAY_TITLE_EVERY_SECS) {
            return;
        }
        asked.insert(ip.to_string(), now);
    }
    let Some(html) = http_page(ip, GATEWAY_HOME_PATH) else { return };
    if let Some((model, mac)) = parse_gateway_title(&html) {
        println!("🔌 [GPIB] the gateway at {ip} says it is {model} ({mac})");
        remember_gateway_identity(&mac, &model);
    }
}

fn http_page(ip: &str, path: &str) -> Option<String> {
    let socket_addr = format!("{ip}:80").to_socket_addrs().ok()?.next()?;
    let mut stream = TcpStream::connect_timeout(&socket_addr, Duration::from_millis(800)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    stream.set_write_timeout(Some(Duration::from_secs(2))).ok()?;
    let req = format!("GET {path} HTTP/1.0\r\nHost: {ip}\r\nUser-Agent: apk-discovery\r\nConnection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).ok()?;
    let mut body = Vec::new();
    let _ = stream.take(64 * 1024).read_to_end(&mut body);
    Some(String::from_utf8_lossy(&body).into_owned())
}

/// `<title>Agilent E5810 (00-30-D3-05-70-7E)</title>` → (`Agilent E5810`,
/// `00:30:d3:05:70:7e`). `None` when the title names no MAC: without it the
/// model could only be filed under an address, and an address is not a box.
pub fn parse_gateway_title(html: &str) -> Option<(String, String)> {
    let lower = html.to_ascii_lowercase();
    let start = lower.find("<title>")? + "<title>".len();
    let end = start + lower[start..].find("</title>")?;
    let title = html[start..end].split_whitespace().collect::<Vec<_>>().join(" ");
    let open = title.rfind('(')?;
    let close = open + title[open..].find(')')?;
    let mac = crate::net_utils::normalize_mac(&title[open + 1..close])?;
    let model = title[..open].trim();
    (!model.is_empty()).then(|| (model.to_string(), mac))
}

/// The `<select name="devices">` options of an E5810 Instruments page that
/// name a GPIB listener (`gpib7,4`). The page's other entries — `COM1,488`,
/// its serial port — are not instruments on the bus.
pub fn parse_listeners(html: &str) -> Option<Vec<String>> {
    let lower = html.to_ascii_lowercase();
    let start = lower.find("name=\"devices\"")?;
    let end = lower[start..].find("</select>").map(|e| start + e).unwrap_or(lower.len());
    let mut out = Vec::new();
    for chunk in html[start..end].split("<option").skip(1) {
        let Some(gt) = chunk.find('>') else { continue };
        let name: String = chunk[gt + 1..].chars().take_while(|c| *c != '<' && *c != '\n').collect();
        let name = name.trim();
        if is_gpib_device_name(name) && !out.iter().any(|n| n == name) {
            out.push(name.to_string());
        }
    }
    // Every address listed is a bus with NOTHING powered on it — the lines
    // float and all thirty "respond". See [`bus_is_dark`].
    if bus_is_dark(&out) {
        return Some(Vec::new());
    }
    Some(out)
}

/// ⚠️ EVERY ADDRESS LISTED MEANS NOTHING IS ON. An E5810 whose bus has no
/// powered instrument answers its own Find with every primary address,
/// `gpib7,0` … `gpib7,30` (all but its own) — the lines float and everything
/// "responds". Read literally that is 30 instruments; it is zero. Measured on
/// the bench: the list went from six to thirty with the bench off, and back to
/// one (`gpib7,4`) with one meter on.
pub const DARK_BUS_LISTENERS: usize = 30;

/// Whether a gateway's listing is a dark bus, COUNTED BY PRIMARY ADDRESS: a
/// frame lists one entry per slot at secondary addresses (`gpib7,30,0` …
/// `gpib7,30,7`), so counting names would call a busy bus dark the day one
/// more frame was plugged in.
///
/// The same rule as PLUGIN.VISA's `scanner::bus_is_dark`, held here so the
/// engine does not link the VISA driver for seven lines (audit 2026-10-30);
/// `a_dark_bus_is_counted_by_primary_address` pins it.
pub fn bus_is_dark(listed: &[String]) -> bool {
    let mut primaries: Vec<&str> = listed.iter().filter_map(|n| n.split(',').nth(1)).collect();
    primaries.sort();
    primaries.dedup();
    primaries.len() >= DARK_BUS_LISTENERS
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_dark_bus_is_counted_by_primary_address() {
        let dark: Vec<String> = (0..=30).filter(|a| *a != 21).map(|a| format!("gpib7,{a}")).collect();
        assert!(bus_is_dark(&dark));
        let frame: Vec<String> = (0..8).map(|s| format!("gpib7,30,{s}")).chain(["gpib7,4".to_string()]).collect();
        assert!(!bus_is_dark(&frame), "eight slots of one frame are one primary address");
    }

    use super::*;

    /// The E5810's own Instruments page, as it answered on this bench: the
    /// six GPIB listeners come back, its serial port does not.
    #[test]
    fn test_parse_listeners_reads_the_e5810_find_page() {
        let html = r#"<form method="GET" name="deviceform">
                           <select name="devices" size="14">
                       <option style="font-family:monospace">COM1,488
                       <option style="font-family:monospace">gpib7,2
                       <option style="font-family:monospace">gpib7,4
                       <option style="font-family:monospace">gpib7,5
                       <option style="font-family:monospace">gpib7,6
                       <option style="font-family:monospace">gpib7,11
                       <option style="font-family:monospace">gpib7,16
                           </select>
                 <input type="text" size="4" maxlength="4" name="timeout" value="2">"#;
        assert_eq!(
            parse_listeners(html).unwrap(),
            ["gpib7,2", "gpib7,4", "gpib7,5", "gpib7,6", "gpib7,11", "gpib7,16"]
        );
    }

    /// Thirty listeners is a dark bus, not thirty instruments.
    #[test]
    fn test_every_address_listed_means_nothing_is_on() {
        let options: String = (0..=30).filter(|a| *a != 21)
            .map(|a| format!("<option style=\"font-family:monospace\">gpib7,{a}\n")).collect();
        let html = format!(r#"<select name="devices" size="14"><option>COM1,488
{options}</select>"#);
        assert_eq!(parse_listeners(&html), Some(vec![]));
    }

    /// The E5810's home page, as this bench's answered (2026-11-11).
    #[test]
    fn the_gateway_title_names_its_model_and_its_own_mac() {
        let html = "<html>\n  <head>\n    <title>\nAgilent E5810 (00-30-D3-05-70-7E)    </title>";
        assert_eq!(parse_gateway_title(html), Some(("Agilent E5810".to_string(), "00:30:d3:05:70:7e".to_string())));
        assert_eq!(parse_gateway_title("<title>Agilent E5810</title>"), None, "no MAC, nothing to file it under");
        assert_eq!(parse_gateway_title("<html>no title</html>"), None);
        remember_gateway_identity("00-30-D3-AA-BB-CC", "Agilent E5810");
        assert_eq!(gateway_model_for_mac("00:30:d3:aa:bb:cc").as_deref(), Some("Agilent E5810"));
    }

    #[test]
    fn test_an_empty_bus_is_an_answer_and_a_foreign_page_is_not() {
        assert_eq!(parse_listeners(r#"<select name="devices" size="14"></select>"#), Some(vec![]));
        assert_eq!(parse_listeners("<html><title>not a gateway</title></html>"), None);
    }
}
