// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! One session per instrument: the per-address lock, and the liveness and
//! identity probes that run under it.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use crate::scanner::gpib::names::gateway_device_name;
use crate::scanner::idn::ScpiInfo;
use crate::scanner::vxi11::link::{probe_vxi11, probe_vxi11_device};
use crate::scanner::vxi11::rpc::{check_vxi11_tcp, check_vxi11_udp};

use super::tcp_idn::{probe_http_lxi, probe_scpi};

/// ONE PROBE AT A TIME PER INSTRUMENT, and it is not an optimisation.
///
/// A SCPI instrument's raw socket is frequently SINGLE-SESSION. Measured on the
/// 33220A at 44.44.44.33: one `*IDN?` to :5025 while it is idle answers
/// `Agilent Technologies,33220A,MY44044028,2.07-…`, and a second socket opened
/// while the first is still live simply times out. There is no error and no
/// refusal — the instrument is busy, so the prober reads silence as death.
/// This engine has two probers on independent timers (the scanner's circling
/// loop and the Killer's patrol) and they were taking turns winning that
/// socket, so a healthy generator was logged `verified ONLINE` and buried,
/// alternately, for as long as the engine ran.
/// The TTL rule in Killer::patrol removes the usual collision; this removes the
/// rest of them — a sweep probing a candidate while the patrol probes the same
/// address, two sweeps overlapping, anything future.
/// KEYED ON THE ADDRESS, NOT THE PORT: it is the INSTRUMENT that has one
/// session, and 5025 and 111 are two doors into the same box.
/// The map only grows by one entry per address ever seen, and holds a mutex
/// each — a bench is tens of addresses, not thousands.
fn probe_lock_for(ip: &str) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    let locks = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = locks.lock().unwrap_or_else(|e| e.into_inner());
    Arc::clone(
        guard
            .entry(ip.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(()))),
    )
}

pub fn probe_device_liveness(ip: &str, port: u16, protocol: &str) -> bool {
    let lock = probe_lock_for(ip);
    // `unwrap_or_else(into_inner)`: a prober that panicked mid-probe poisons
    // this mutex, and refusing every later probe of that address would turn one
    // panic into a permanently dead-looking instrument.
    let _session = lock.lock().unwrap_or_else(|e| e.into_inner());

    if protocol == "visa" {
        if port == 111 || port == 1024 {
            // Safe VXI-11 check:
            // Query UDP 111 portmapper
            if let Some(vxi_port) = check_vxi11_udp(ip) {
                let addr_str = format!("{}:{}", ip, vxi_port);
                if let Ok(mut addrs) = addr_str.to_socket_addrs() {
                    if let Some(socket_addr) = addrs.next() {
                        return TcpStream::connect_timeout(&socket_addr, Duration::from_millis(400)).is_ok();
                    }
                }
                return true;
            }
            // Query TCP 111 portmapper
            if let Some(vxi_port) = check_vxi11_tcp(ip) {
                let addr_str = format!("{}:{}", ip, vxi_port);
                if let Ok(mut addrs) = addr_str.to_socket_addrs() {
                    if let Some(socket_addr) = addrs.next() {
                        return TcpStream::connect_timeout(&socket_addr, Duration::from_millis(400)).is_ok();
                    }
                }
                return true;
            }
            // If portmappers didn't reply, check TCP 1024 directly
            let addr_str = format!("{}:1024", ip);
            if let Ok(mut addrs) = addr_str.to_socket_addrs() {
                if let Some(socket_addr) = addrs.next() {
                    return TcpStream::connect_timeout(&socket_addr, Duration::from_millis(400)).is_ok();
                }
            }
            return false;
        } else if port == 5025 || port == 5555 {
            let addr_str = format!("{}:{}", ip, port);
            let Ok(mut addrs) = addr_str.to_socket_addrs() else { return false; };
            let Some(socket_addr) = addrs.next() else { return false; };
            let Ok(mut stream) = TcpStream::connect_timeout(&socket_addr, Duration::from_millis(600)) else { return false; };
            let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
            let _ = stream.set_write_timeout(Some(Duration::from_millis(800)));
            if stream.write_all(b"*IDN?\n").is_ok() {
                let mut buf = [0u8; 256];
                if let Ok(n) = stream.read(&mut buf) {
                    return n > 0;
                }
            }
            return false;
        }
    }

    let addr_str = format!("{}:{}", ip, port);
    let Ok(mut addrs) = addr_str.to_socket_addrs() else {
        return false;
    };
    let Some(socket_addr) = addrs.next() else {
        return false;
    };
    TcpStream::connect_timeout(&socket_addr, Duration::from_millis(600)).is_ok()
}

/// `*IDN?` the instrument a known record names, at the record's address and
/// over the record's own door — the identity half of re-verification.
///
/// UNDER probe_lock_for(ip), like probe_device_liveness: this is the ONE
/// session a pass opens to the box, not an extra one. A gateway instrument is
/// asked by its bus name; a SOCKET one on its port; an LXI page is read again;
/// an `inst0` endpoint through the core port its portmapper hands out now.
pub fn probe_resource_identity(ip: &str, port: u16, resource: &str) -> Option<ScpiInfo> {
    let lock = probe_lock_for(ip);
    let _session = lock.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(name) = gateway_device_name(resource) {
        return probe_vxi11_device(ip, port, name);
    }
    if resource.to_ascii_uppercase().ends_with("::SOCKET") || port == 5025 || port == 5555 {
        return probe_scpi(ip, port);
    }
    if port == 80 {
        return probe_http_lxi(ip, 80);
    }
    let core = check_vxi11_udp(ip).or_else(|| check_vxi11_tcp(ip)).unwrap_or(1024);
    probe_vxi11(ip, core)
}
