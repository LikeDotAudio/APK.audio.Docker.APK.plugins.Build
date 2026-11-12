// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `*LRN?` after `*IDN?`: the instrument's own description of every setting it
//! holds, asked once an instrument has said who it is, and kept on its record.
//!
//! ── THE SELF-DESCRIPTION (owner, 2026-11-12: "a magical self description that
//! shall be a field in the discovery"). `*IDN?` says WHO a box is; `*LRN?`
//! (IEEE 488.2 §10.17) says WHAT IT IS SET TO, as the very headers that would
//! set it back: the HP 4263A answered `:FUNC:CONC 0;:FUNC "FADM";…;:CALC1:FORM
//! CP;:CALC2:FORM D` — its real SCPI tree, read off the unit, which no manual
//! for it could be found to give. So once a record is identified, the next
//! exchange with it is `*LRN?`, and the reply is stored as `learn`.
//!
//! ── ONCE, NOT EVERY PASS. A gateway's instruments are asked `*IDN?` again
//! every REIDENTIFY_SECS; `*LRN?` riding along would be a settings dump every
//! couple of minutes on a bus that is one bus. A record is learned once per
//! engine run (`learned_this_run`), and the stored blob carries `learn_at`.
//!
//! ── A REFUSAL IS REMEMBERED, ON THE RECORD, FOR GOOD. Not every 488.2 box
//! implements `*LRN?`. An HP SCPI unit that does not answers `-113,"Undefined
//! header"`, logs it, says nothing, and the read times out — an error in its
//! queue, and on some (the 34401A) a beep. So a refusal is stored
//! (`learn_status = "refused"`), never asked again, and the error this
//! exchange caused is read back out of the queue on the same link
//! (`SYST:ERR?`, up to ERRORS_TO_CLEAR) so the next asker does not inherit it.
//!
//! Tunables are config.ini's `[learn]`; the transports are the two the engine
//! identifies with: VXI-11 (an instrument, or one on a gateway's GPIB bus) and
//! a raw SCPI socket. Anything else (ASRL, USB, an LXI page title) is the VISA
//! agent's and is left alone.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::state::now_secs;

use super::device::{DiscoveredDevice, ScannerEvent};
use super::store::Scanner;
use super::vxi11::rpc::{call_header, recv_rpc_record, send_rpc_record, xdr_string};

/// What a learned record says about its `*LRN?`.
pub const LEARNED: &str = "learned";
/// The unit did not answer `*LRN?` (or answered an error) — never asked again.
pub const REFUSED: &str = "refused";

/// How many queue entries the refusal may have left (`-113`, `-420`).
const ERRORS_TO_CLEAR: usize = 3;

/// The engine's config.ini, compiled in (APK_ENGINE_CONFIG names another).
const COMPILED_IN: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/config.ini"));

#[derive(Debug, Clone, PartialEq)]
pub(super) struct LearnConfig {
    pub enabled: bool,
    pub max_bytes: usize,
    pub io_timeout_ms: u32,
    pub pace_ms: u64,
}

pub(super) fn parse_config(text: &str) -> LearnConfig {
    let c = apk_plugin_runner::ini_to_json(text);
    let num = |k: &str, d: u64| c.pointer(&format!("/learn/{k}")).and_then(|v| v.as_str()).and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(d);
    let enabled = c
        .pointer("/learn/enabled")
        .and_then(|v| v.as_str())
        .map(|s| !matches!(s.trim().to_ascii_lowercase().as_str(), "false" | "0" | "no" | "off"))
        .unwrap_or(true);
    LearnConfig {
        enabled,
        max_bytes: num("max_bytes", 65536) as usize,
        io_timeout_ms: num("io_timeout_ms", 3000) as u32,
        pace_ms: num("pace_ms", 250),
    }
}

fn config() -> &'static LearnConfig {
    static CONFIG: OnceLock<LearnConfig> = OnceLock::new();
    CONFIG.get_or_init(|| {
        let text = std::env::var("APK_ENGINE_CONFIG").ok().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_else(|| COMPILED_IN.to_string());
        parse_config(&text)
    })
}

/// The records asked this engine run (learned or not), by id.
fn learned_this_run() -> &'static Mutex<HashSet<String>> {
    static ASKED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    ASKED.get_or_init(|| Mutex::new(HashSet::new()))
}

/// How to reach a record for one more exchange, from its VISA resource.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Route {
    /// VXI-11 core channel at ip:port, link to `device` (`inst0`, `gpib7,11`).
    Vxi11 { ip: String, port: u16, device: String },
    /// A raw SCPI socket.
    Socket { ip: String, port: u16 },
}

pub(super) fn route_of(dev: &DiscoveredDevice) -> Option<Route> {
    let parts: Vec<&str> = dev.resource.split("::").collect();
    if parts.len() != 4 || !parts[0].to_ascii_uppercase().starts_with("TCPIP") {
        return None;
    }
    let ip = parts[1].to_string();
    match parts[3].to_ascii_uppercase().as_str() {
        "SOCKET" => parts[2].parse::<u16>().ok().map(|port| Route::Socket { ip, port }),
        "INSTR" if dev.port > 0 => Some(Route::Vxi11 { ip, port: dev.port, device: parts[2].to_string() }),
        _ => None,
    }
}

/// Is this reply a refusal rather than settings? Empty, or an error-queue
/// entry (`-113,"Undefined header"`) — a learn string starts with a header.
pub(super) fn is_refusal(reply: &str) -> bool {
    let r = reply.trim();
    r.is_empty() || r.split(',').next().map(|f| f.trim().parse::<i64>().is_ok()).unwrap_or(false)
}

/// One VXI-11 link, held open for a few exchanges, destroyed on drop — every
/// path out of here gives the gateway its link back (see link.rs: a leak once
/// took an E5810 down).
struct Link {
    stream: TcpStream,
    id: i32,
    xid: u32,
    io_timeout_ms: u32,
}

impl Link {
    fn open(ip: &str, port: u16, device: &str, io_timeout_ms: u32) -> Option<Link> {
        let addr = format!("{ip}:{port}").to_socket_addrs().ok()?.next()?;
        let stream = TcpStream::connect_timeout(&addr, Duration::from_millis(1500)).ok()?;
        let wait = Duration::from_millis(u64::from(io_timeout_ms) + 3000);
        stream.set_read_timeout(Some(wait)).ok()?;
        stream.set_write_timeout(Some(wait)).ok()?;
        let mut link = Link { stream, id: -1, xid: 100, io_timeout_ms };
        let mut req = call_header(link.next_xid(), 10); // CREATE_LINK
        req.extend_from_slice(&0i32.to_be_bytes());
        req.extend_from_slice(&0u32.to_be_bytes());
        req.extend_from_slice(&2000u32.to_be_bytes());
        xdr_string(&mut req, device);
        send_rpc_record(&mut link.stream, &req).ok()?;
        let resp = recv_rpc_record(&mut link.stream).ok()?;
        let base = reply_base(&resp, 12)?;
        if word(&resp, base) != 0 || word(&resp, base + 4) != 0 {
            return None;
        }
        link.id = word(&resp, base + 8) as i32;
        Some(link)
    }

    fn next_xid(&mut self) -> u32 {
        self.xid += 1;
        self.xid
    }

    /// Write `cmd` and read its whole reply (to END, up to `max` bytes).
    /// None = no answer (an I/O timeout is how an unknown query ends).
    fn ask(&mut self, cmd: &str, max: usize) -> Option<(String, bool)> {
        let mut req = call_header(self.next_xid(), 11); // DEVICE_WRITE
        req.extend_from_slice(&self.id.to_be_bytes());
        req.extend_from_slice(&self.io_timeout_ms.to_be_bytes());
        req.extend_from_slice(&2000u32.to_be_bytes());
        req.extend_from_slice(&8u32.to_be_bytes()); // END
        xdr_string(&mut req, &format!("{cmd}\n"));
        send_rpc_record(&mut self.stream, &req).ok()?;
        let resp = recv_rpc_record(&mut self.stream).ok()?;
        let base = reply_base(&resp, 8)?;
        if word(&resp, base) != 0 || word(&resp, base + 4) != 0 {
            return None;
        }
        let mut data = Vec::new();
        loop {
            let mut req = call_header(self.next_xid(), 12); // DEVICE_READ
            req.extend_from_slice(&self.id.to_be_bytes());
            req.extend_from_slice(&16384u32.to_be_bytes());
            req.extend_from_slice(&self.io_timeout_ms.to_be_bytes());
            req.extend_from_slice(&2000u32.to_be_bytes());
            req.extend_from_slice(&0u32.to_be_bytes());
            req.extend_from_slice(&10u32.to_be_bytes());
            send_rpc_record(&mut self.stream, &req).ok()?;
            let resp = recv_rpc_record(&mut self.stream).ok()?;
            let base = reply_base(&resp, 16)?;
            if word(&resp, base) != 0 || word(&resp, base + 4) != 0 {
                return None; // device error 15 = I/O timeout: nothing to say
            }
            let reason = word(&resp, base + 8);
            let len = word(&resp, base + 12) as usize;
            let start = base + 16;
            if resp.len() < start + len {
                return None;
            }
            data.extend_from_slice(&resp[start..start + len]);
            // END (4) or the term char (2) ends the message.
            if reason & 0b110 != 0 || len == 0 {
                return Some((String::from_utf8_lossy(&data).trim().to_string(), false));
            }
            if data.len() >= max {
                return Some((String::from_utf8_lossy(&data[..max]).trim().to_string(), true));
            }
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        if self.id >= 0 {
            let mut req = call_header(self.next_xid(), 23); // DESTROY_LINK
            req.extend_from_slice(&self.id.to_be_bytes());
            let _ = send_rpc_record(&mut self.stream, &req);
            let _ = recv_rpc_record(&mut self.stream);
        }
    }
}

fn word(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// Where an accepted RPC reply's results start, if `need` bytes follow.
fn reply_base(resp: &[u8], need: usize) -> Option<usize> {
    if resp.len() < 24 {
        return None;
    }
    let verf_len = word(resp, 16) as usize;
    let base = 20 + verf_len.div_ceil(4) * 4;
    (resp.len() >= base + need).then_some(base)
}

/// One raw-socket exchange: write, read to the newline (or `max`).
fn socket_ask(stream: &mut TcpStream, cmd: &str, max: usize) -> Option<(String, bool)> {
    stream.write_all(format!("{cmd}\n").as_bytes()).ok()?;
    let mut data = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = stream.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        if data.ends_with(b"\n") {
            break;
        }
        if data.len() >= max {
            return Some((String::from_utf8_lossy(&data[..max]).trim().to_string(), true));
        }
    }
    (!data.is_empty()).then(|| (String::from_utf8_lossy(&data).trim().to_string(), false))
}

/// The outcome of one learn: the reply (and whether it was cut at max_bytes),
/// or a refusal; None = the unit could not be reached at all (asked again
/// next run, nothing recorded).
#[derive(Debug, PartialEq)]
enum Outcome {
    Learned(String, bool),
    Refused(String),
}

fn learn(route: &Route, cfg: &LearnConfig) -> Option<Outcome> {
    // Each answer to `SYST:ERR?` until the queue says +0 (or stays silent).
    fn clear<F: FnMut(&str) -> Option<(String, bool)>>(mut ask: F) -> Vec<String> {
        let mut popped = Vec::new();
        for _ in 0..ERRORS_TO_CLEAR {
            match ask(":SYSTem:ERRor?") {
                Some((e, _)) if !e.trim_start_matches('+').starts_with('0') => popped.push(e),
                _ => break,
            }
        }
        popped
    }
    match route {
        Route::Vxi11 { ip, port, device } => {
            let mut link = Link::open(ip, *port, device, cfg.io_timeout_ms)?;
            match link.ask("*LRN?", cfg.max_bytes) {
                Some((r, cut)) if !is_refusal(&r) => Some(Outcome::Learned(r, cut)),
                other => {
                    let mut why = other.map(|(r, _)| r).unwrap_or_default();
                    let popped = clear(|c| link.ask(c, 512));
                    if !popped.is_empty() {
                        why = popped.join(" | ");
                    }
                    Some(Outcome::Refused(if why.is_empty() { "no answer".into() } else { why }))
                }
            }
        }
        Route::Socket { ip, port } => {
            let addr = format!("{ip}:{port}").to_socket_addrs().ok()?.next()?;
            let mut s = TcpStream::connect_timeout(&addr, Duration::from_millis(800)).ok()?;
            let wait = Duration::from_millis(u64::from(cfg.io_timeout_ms));
            s.set_read_timeout(Some(wait)).ok()?;
            s.set_write_timeout(Some(wait)).ok()?;
            match socket_ask(&mut s, "*LRN?", cfg.max_bytes) {
                Some((r, cut)) if !is_refusal(&r) => Some(Outcome::Learned(r, cut)),
                other => {
                    let mut why = other.map(|(r, _)| r).unwrap_or_default();
                    let popped = clear(|c| socket_ask(&mut s, c, 512));
                    if !popped.is_empty() {
                        why = popped.join(" | ");
                    }
                    Some(Outcome::Refused(if why.is_empty() { "no answer".into() } else { why }))
                }
            }
        }
    }
}

/// Is this record owed a `*LRN?` now? Identified, online, reachable by the
/// engine's own transports, not refused before, not asked this run.
pub(super) fn due(dev: &DiscoveredDevice, asked: &HashSet<String>) -> bool {
    dev.is_online
        && !dev.is_unidentified()
        && dev.learn_status != REFUSED
        && !asked.contains(&dev.id)
        && route_of(dev).is_some()
}

impl Scanner {
    /// Ask every identified record that is owed one its `*LRN?`, one at a
    /// time, paced; store what it said. Returns the records that changed.
    pub fn learn_pending(&mut self) -> Vec<ScannerEvent> {
        let cfg = config();
        if !cfg.enabled {
            return Vec::new();
        }
        let ids: Vec<String> = {
            let asked = learned_this_run().lock().unwrap_or_else(|e| e.into_inner());
            self.known_devices.values().filter(|d| due(d, &asked)).map(|d| d.id.clone()).collect()
        };
        let mut events = Vec::new();
        for id in ids {
            let Some(route) = self.known_devices.get(&id).and_then(route_of) else { continue };
            let outcome = learn(&route, cfg);
            std::thread::sleep(Duration::from_millis(cfg.pace_ms));
            let Some(outcome) = outcome else {
                continue; // unreachable this pass: asked again next pass
            };
            learned_this_run().lock().unwrap_or_else(|e| e.into_inner()).insert(id.clone());
            let Some(dev) = self.known_devices.get_mut(&id) else { continue };
            dev.learn_at = now_secs();
            match outcome {
                Outcome::Learned(blob, cut) => {
                    println!("📖 [LEARN] {} {} ({}) — *LRN? {} bytes{}", dev.make, dev.model, dev.resource, blob.len(), if cut { ", cut at max_bytes" } else { "" });
                    dev.learn = blob;
                    dev.learn_status = LEARNED.to_string();
                    dev.learn_truncated = cut;
                    dev.learn_refused_because.clear();
                }
                Outcome::Refused(why) => {
                    println!("📕 [LEARN] {} {} ({}) does not answer *LRN? ({why}) — remembered, never asked again", dev.make, dev.model, dev.resource);
                    dev.learn_status = REFUSED.to_string();
                    dev.learn_refused_because = why;
                }
            }
            events.push(ScannerEvent::DeviceLearned(dev.clone()));
        }
        if !events.is_empty() {
            self.save();
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(resource: &str, port: u16) -> DiscoveredDevice {
        DiscoveredDevice {
            id: "4263a-3145j01840".into(),
            make: "HEWLETT-PACKARD".into(),
            model: "4263A".into(),
            raw_idn: "HEWLETT-PACKARD,4263A,3145J01840,02.00".into(),
            resource: resource.into(),
            port,
            is_online: true,
            status: "identified".into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_gateway_instrument_is_reached_over_its_gateways_vxi11_link() {
        let d = rec("TCPIP0::44.44.44.222::gpib7,11::INSTR", 1024);
        assert_eq!(route_of(&d), Some(Route::Vxi11 { ip: "44.44.44.222".into(), port: 1024, device: "gpib7,11".into() }));
        let s = rec("TCPIP0::44.44.44.33::5025::SOCKET", 5025);
        assert_eq!(route_of(&s), Some(Route::Socket { ip: "44.44.44.33".into(), port: 5025 }));
        assert_eq!(route_of(&rec("ASRL/dev/ttyUSB0::INSTR", 0)), None);
    }

    #[test]
    fn learned_once_refused_for_good_unknowns_never() {
        let mut asked = HashSet::new();
        let mut d = rec("TCPIP0::44.44.44.222::gpib7,11::INSTR", 1024);
        assert!(due(&d, &asked));
        asked.insert(d.id.clone());
        assert!(!due(&d, &asked), "asked this run: not again");
        asked.clear();
        d.learn_status = REFUSED.into();
        assert!(!due(&d, &asked), "a refusal is remembered across runs");
        let mut u = rec("TCPIP0::44.44.44.222::gpib7,9::INSTR", 1024);
        u.make = "Unknown".into();
        u.raw_idn.clear();
        assert!(!due(&u, &HashSet::new()), "an Unknown has said nothing to learn from");
        u = rec("TCPIP0::44.44.44.222::gpib7,11::INSTR", 1024);
        u.is_online = false;
        assert!(!due(&u, &HashSet::new()));
    }

    #[test]
    fn an_error_entry_is_a_refusal_a_header_string_is_not() {
        assert!(is_refusal("-113,\"Undefined header\""));
        assert!(is_refusal("+0,\"No error\""));
        assert!(is_refusal("  "));
        assert!(!is_refusal(":FUNC:CONC 0;:FUNC \"FADM\";:CALC1:FORM CP"));
        assert!(!is_refusal("*RST;:SOUR:FREQ +1.0E+03"));
    }

    #[test]
    fn config_reads_learn_and_defaults_on() {
        let c = parse_config("[learn]\nenabled = off\nmax_bytes = 100\n");
        assert!(!c.enabled);
        assert_eq!(c.max_bytes, 100);
        assert_eq!(c.io_timeout_ms, 3000);
        assert!(parse_config("").enabled);
    }
}
