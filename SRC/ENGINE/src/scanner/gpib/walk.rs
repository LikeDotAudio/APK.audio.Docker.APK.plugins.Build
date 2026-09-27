// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Walking a gateway's bus, and the rate limits that keep the gateway alive.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;

use crate::scanner::idn::ScpiInfo;
use crate::scanner::vxi11::link::{probe_vxi11_device, probe_vxi11_link_opens};
use crate::state::now_secs;

use super::gateway::gateway_listeners;
use super::names::{GPIB_ADDRESSES, GPIB_INTERFACE_NAMES};

/// How long a gateway's bus reading is trusted before it is walked again.
///
/// ⚠️ A GPIB BUS IS NOT A NETWORK AND DOES NOT CHANGE EVERY THIRTY SECONDS.
/// Instruments on it are racked, cabled and switched on; one appearing is a
/// person walking into the room. Re-walking it on every sweep bought nothing
/// and cost the gateway a full bus scan twice a minute, which is most of how
/// this engine flattened an E5810. Ten minutes is far more often than the bus
/// changes and far less often than the sweep.
/// LIVENESS IS NOT AFFECTED: each instrument found becomes a device in its own
/// right and is verified by check_known_devices() on the ordinary cadence, so
/// one being switched off is still noticed within a sweep.
pub const GPIB_BUS_RESCAN_SECS: u64 = 600;

/// A listed address that would not identify (a listen-only unit such as the
/// HP 3235 answers nothing) is asked again only every GPIB_BUS_RESCAN_SECS,
/// not every pass — each miss holds the bus for seconds.
pub(in crate::scanner) fn unidentified_asked() -> &'static Mutex<HashMap<String, u64>> {
    static ASKED: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
    ASKED.get_or_init(Default::default)
}

pub(in crate::scanner) fn unidentified_retry_due(ip: &str, name: &str, now: u64) -> bool {
    let mut asked = unidentified_asked().lock().unwrap_or_else(|e| e.into_inner());
    let key = format!("{ip}/{name}");
    match asked.get(&key) {
        Some(&last) if now.saturating_sub(last) < GPIB_BUS_RESCAN_SECS => false,
        _ => {
            asked.insert(key, now);
            true
        }
    }
}

/// `*IDN?` each named listener, ONE AT A TIME — the bus is one bus.
fn identify_listeners(ip: &str, port: u16, names: &[String]) -> Vec<(String, ScpiInfo)> {
    let mut out = Vec::new();
    for device in names {
        match probe_vxi11_device(ip, port, device) {
            Some(info) => {
                println!("🎯 [GPIB] {} {} ({}) at {} on {}", info.make, info.model, info.serial, device, ip);
                out.push((format!("TCPIP0::{ip}::{device}::INSTR"), info));
            }
            None => {
                println!("❔ [GPIB] {device} on {ip} is listed by the gateway but did not answer *IDN? — recorded as Unknown");
                out.push((format!("TCPIP0::{ip}::{device}::INSTR"), ScpiInfo::unidentified()));
            }
        }
    }
    out
}

/// The gateways already walked, and when. Keyed by address.
pub(in crate::scanner) fn gpib_walk_log() -> &'static Mutex<HashMap<String, u64>> {
    static WALKED: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
    WALKED.get_or_init(|| Mutex::new(HashMap::new()))
}

/// True when this gateway is due a bus walk, and records that it is being done.
fn gpib_walk_due(ip: &str, now: u64) -> bool {
    let mut log = gpib_walk_log().lock().unwrap_or_else(|e| e.into_inner());
    match log.get(ip) {
        Some(&last) if now.saturating_sub(last) < GPIB_BUS_RESCAN_SECS => false,
        _ => {
            log.insert(ip.to_string(), now);
            true
        }
    }
}

/// ── EVERY INSTRUMENT ON A GPIB GATEWAY'S BUS.
///
/// ⚠️ THIS IS THE HALF OF THE BENCH THAT HAD NO ADDRESS TO SWEEP FOR.
/// A subnet sweep finds hosts, and a GPIB instrument is not a host: two 34401A
/// meters, a 4263A LCR meter and two 54641D scopes on this bench sit on a bus
/// behind ONE LAN endpoint — an Agilent E5810 at 44.44.44.222. The scanner
/// found the gateway (its portmapper answers on 111), asked it for `inst0`,
/// got "device not accessible" because a gateway is not an instrument, and
/// moved on. Five instruments that are switched on and answering `*IDN?` all
/// day were never asked.
///
/// ⚠️ THE INTERFACE NAME IS NOT `gpib0`, AND MUST NOT BE ASSUMED. This E5810
///    answers on `gpib7` — 7 is the classic HP-IB select code and it is what
///    the unit is configured with; `gpib0,4` is refused instantly with error 3
///    while `gpib7,4` returns a 34401A. So the names are TRIED, in order, and
///    the first that links is the one this gateway uses. Its own status page
///    (http://<gw>/html/statuspage.html) prints the name it is serving under,
///    which is how this one was found.
///
/// ⚠️ AN EMPTY ADDRESS TIMES OUT, IT DOES NOT FAIL FAST. A wrong INTERFACE is
///    refused immediately, but a valid interface with no instrument at that
///    address makes the gateway wait for a device that never answers. Serially
///    that is 30 × the timeout — over a minute for one gateway, on a sweep with
///    a 30s interval. So every address is walked CONCURRENTLY, one connection
///    each, and the walk costs one timeout rather than thirty.
///
/// EACH ANSWER IS A DEVICE IN ITS OWN RIGHT, at
/// `TCPIP0::<gateway>::gpib7,<n>::INSTR` — the string VISA uses and the one
/// bench.json records.
pub fn enumerate_gpib_bus(ip: &str, port: u16) -> Vec<(String, ScpiInfo)> {
    // The gateway's own list first: cheap enough to ask on every pass.
    if let Some(listeners) = gateway_listeners(ip) {
        println!("🔌 [GPIB] {} lists {} listener(s): {}", ip, listeners.len(), listeners.join(" "));
        return identify_listeners(ip, port, &listeners);
    }
    if !gpib_walk_due(ip, now_secs()) {
        return Vec::new();
    }

    // WHICH INTERFACE THIS GATEWAY SERVES UNDER, decided once against a couple
    // of addresses rather than by walking every name: a wrong name is refused
    // in milliseconds, so this costs almost nothing, and it keeps the walk
    // below to ONE name instead of three.
    let mut interface: Option<&str> = None;
    'names: for name in GPIB_INTERFACE_NAMES {
        for probe_address in [4u8, 1, 22] {
            if probe_vxi11_link_opens(ip, port, &format!("{}, {}", name, probe_address).replace(", ", ",")) {
                interface = Some(name);
                break 'names;
            }
        }
    }
    let interface = match interface {
        Some(name) => name,
        // Not a gateway, or none of the names it uses. Not an error: most
        // VXI-11 endpoints are instruments, and they have no bus.
        None => return Vec::new(),
    };

    // ⚠️ A FEW AT A TIME, NOT THIRTY. A LAN/GPIB gateway is a small embedded
    //    device with a handful of VXI-11 sessions, and one GPIB bus that every
    //    one of them has to take a turn on — thirty concurrent links is not
    //    thirty times faster, it is a denial of service against the thing being
    //    asked. Measured on an E5810: a 30-wide walk repeated every sweep left
    //    it answering pings with its web server and portmapper dead.
    //    Four is enough to hide the timeouts of empty addresses behind each
    //    other without ever asking the gateway for more than it has.
    //    AND ONE, NOT FOUR: the bus serves one transaction at a time, so a
    //    second walker only queues a real instrument behind an empty address
    //    until its read times out — see GATEWAY_FIND_PATH. This walk is the
    //    fallback for a gateway that cannot list its own bus.
    const WALKERS: usize = 1;
    let found = Arc::new(Mutex::new(Vec::new()));
    let next = Arc::new(Mutex::new(*GPIB_ADDRESSES.start()));
    let last = *GPIB_ADDRESSES.end();
    let mut walkers = Vec::new();
    for _ in 0..WALKERS {
        let ip = ip.to_string();
        let interface = interface.to_string();
        let found = Arc::clone(&found);
        let next = Arc::clone(&next);
        walkers.push(thread::spawn(move || loop {
            let primary = {
                let mut n = next.lock().unwrap_or_else(|e| e.into_inner());
                if *n > last {
                    return;
                }
                let taken = *n;
                *n += 1;
                taken
            };
            let device = format!("{},{}", interface, primary);
            if let Some(info) = probe_vxi11_device(&ip, port, &device) {
                let resource = format!("TCPIP0::{}::{}::INSTR", ip, device);
                println!(
                    "🎯 [GPIB] {} {} ({}) at {} on {}",
                    info.make, info.model, info.serial, device, ip
                );
                found.lock().unwrap_or_else(|e| e.into_inner()).push((resource, info));
            }
        }));
    }
    for walker in walkers {
        let _ = walker.join();
    }
    let mut out = Arc::try_unwrap(found)
        .map(|m| m.into_inner().unwrap_or_else(|e| e.into_inner()))
        .unwrap_or_default();
    // Threads finish in whatever order the bus answers; sort so `Dev<n>` is the
    // same instrument on every sweep.
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A gateway's bus is walked once and then left alone for a good while —
    /// the guard that stops a sweep cadence turning into a bus scan every 30s.
    #[test]
    fn test_gpib_bus_is_not_rewalked_every_sweep() {
        let gw = "203.0.113.7";           // TEST-NET-3; nothing is contacted.
        let t0 = 1_000_000u64;
        assert!(gpib_walk_due(gw, t0), "never walked before, so it is due");
        assert!(!gpib_walk_due(gw, t0 + 30), "a sweep later it is NOT due again");
        assert!(
            !gpib_walk_due(gw, t0 + GPIB_BUS_RESCAN_SECS - 1),
            "still inside the window"
        );
        assert!(
            gpib_walk_due(gw, t0 + GPIB_BUS_RESCAN_SECS),
            "and due again once the window has passed"
        );
        // A different gateway has its own clock.
        assert!(gpib_walk_due("203.0.113.8", t0 + 1));
    }
}
