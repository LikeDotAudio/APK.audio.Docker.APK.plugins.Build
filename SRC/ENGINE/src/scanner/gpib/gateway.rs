// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Asking an E5810-style gateway who is listening on its bus.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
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
    parse_listeners(&String::from_utf8_lossy(&body))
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

    #[test]
    fn test_an_empty_bus_is_an_answer_and_a_foreign_page_is_not() {
        assert_eq!(parse_listeners(r#"<select name="devices" size="14"></select>"#), Some(vec![]));
        assert_eq!(parse_listeners("<html><title>not a gateway</title></html>"), None);
    }
}
