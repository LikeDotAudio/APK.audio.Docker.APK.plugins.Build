// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! One VXI-11 link to one named device: create, write `*IDN?`, read, destroy.

use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::scanner::idn::{device_family, ScpiInfo};

use super::rpc::{recv_rpc_record, send_rpc_record, xdr_string};

/// `*IDN?` over VXI-11 against ONE named device on the far end.
///
/// `device` is the VXI-11 device name: `inst0` for an instrument that IS the
/// LAN endpoint, or `gpib0,<n>` for one sitting on the GPIB bus of a gateway
/// that is. THAT DISTINCTION IS THE WHOLE POINT — this bench's DMM, LCR meter,
/// distortion analyser and load are GPIB instruments behind an Agilent E5810 at
/// 44.44.44.222, so they have no address of their own to sweep for and were
/// invisible to a scanner that only ever asked for `inst0`.
pub fn probe_vxi11_device(ip: &str, port: u16, device: &str) -> Option<ScpiInfo> {
    let addr_str = format!("{}:{}", ip, port);
    let socket_addr = addr_str.to_socket_addrs().ok()?.next()?;
    // ⚠️ THESE TIMEOUTS ARE MEASURED, NOT GUESSED, AND THE OLD ONES WERE TOO
    //    TIGHT BY A WHISKER. CREATE_LINK against a real instrument on a GPIB
    //    gateway's bus takes the gateway time to address the device on the bus:
    //    timed against `gpib7,4` (a 34401A behind the E5810 at 44.44.44.222) it
    //    is 1364ms, while the write and read after it are 2ms and 15ms. The
    //    read timeout was 1500ms, so the one exchange that matters sat 136ms
    //    inside the limit and missed it whenever the bus was busy — which is
    //    why a walk that finds five instruments by hand found none from here.
    //    An address with NOTHING on it does not fail fast either: the gateway
    //    waits for a device that never answers, so the timeout is what ends it.
    //    That is affordable only because enumerate_gpib_bus walks the whole bus
    //    CONCURRENTLY — thirty addresses cost one timeout, not thirty.
    let mut stream = TcpStream::connect_timeout(&socket_addr, Duration::from_millis(1500)).ok()?;
    stream.set_read_timeout(Some(Duration::from_millis(5000))).ok()?;
    stream.set_write_timeout(Some(Duration::from_millis(5000))).ok()?;

    // 1. CREATE_LINK (device named by the caller, proc 10)
    let mut create_req = Vec::new();
    create_req.extend_from_slice(&1u32.to_be_bytes()); // XID = 1
    create_req.extend_from_slice(&0u32.to_be_bytes()); // CALL
    create_req.extend_from_slice(&2u32.to_be_bytes()); // RPC vers 2
    create_req.extend_from_slice(&395183u32.to_be_bytes()); // DEVICE_CORE
    create_req.extend_from_slice(&1u32.to_be_bytes()); // vers 1
    create_req.extend_from_slice(&10u32.to_be_bytes()); // proc 10: CREATE_LINK
    create_req.extend_from_slice(&0u32.to_be_bytes()); // auth null
    create_req.extend_from_slice(&0u32.to_be_bytes());
    create_req.extend_from_slice(&0u32.to_be_bytes()); // verf null
    create_req.extend_from_slice(&0u32.to_be_bytes());
    // Args: clientId = 0, lockDevice = 0, lock_timeout = 2000, device = "inst0" (padded to 8 bytes)
    create_req.extend_from_slice(&0i32.to_be_bytes());
    create_req.extend_from_slice(&0u32.to_be_bytes());
    create_req.extend_from_slice(&2000u32.to_be_bytes());
    xdr_string(&mut create_req, device);

    send_rpc_record(&mut stream, &create_req).ok()?;
    let resp = recv_rpc_record(&mut stream).ok()?;
    if resp.len() < 28 {
        return None;
    }
    let verf_len = u32::from_be_bytes([resp[16], resp[17], resp[18], resp[19]]) as usize;
    let base = 20 + ((verf_len + 3) / 4) * 4;
    if resp.len() < base + 12 {
        return None;
    }
    let accept_stat = u32::from_be_bytes([resp[base], resp[base + 1], resp[base + 2], resp[base + 3]]);
    let err = i32::from_be_bytes([resp[base + 4], resp[base + 5], resp[base + 6], resp[base + 7]]);
    if accept_stat != 0 || err != 0 {
        return None;
    }
    let link_id = i32::from_be_bytes([resp[base + 8], resp[base + 9], resp[base + 10], resp[base + 11]]);

    let destroy_link = |stream: &mut TcpStream, link: i32| {
        let mut req = Vec::new();
        req.extend_from_slice(&4u32.to_be_bytes());
        req.extend_from_slice(&0u32.to_be_bytes());
        req.extend_from_slice(&2u32.to_be_bytes());
        req.extend_from_slice(&395183u32.to_be_bytes());
        req.extend_from_slice(&1u32.to_be_bytes());
        req.extend_from_slice(&23u32.to_be_bytes()); // proc 23: DESTROY_LINK
        req.extend_from_slice(&0u32.to_be_bytes());
        req.extend_from_slice(&0u32.to_be_bytes());
        req.extend_from_slice(&0u32.to_be_bytes());
        req.extend_from_slice(&0u32.to_be_bytes());
        req.extend_from_slice(&link.to_be_bytes());
        let _ = send_rpc_record(stream, &req);
    };

    // 2. DEVICE_WRITE (proc 11, *IDN?\n)
    let mut write_req = Vec::new();
    write_req.extend_from_slice(&2u32.to_be_bytes());
    write_req.extend_from_slice(&0u32.to_be_bytes());
    write_req.extend_from_slice(&2u32.to_be_bytes());
    write_req.extend_from_slice(&395183u32.to_be_bytes());
    write_req.extend_from_slice(&1u32.to_be_bytes());
    write_req.extend_from_slice(&11u32.to_be_bytes()); // proc 11: DEVICE_WRITE
    write_req.extend_from_slice(&0u32.to_be_bytes());
    write_req.extend_from_slice(&0u32.to_be_bytes());
    write_req.extend_from_slice(&0u32.to_be_bytes());
    write_req.extend_from_slice(&0u32.to_be_bytes());
    write_req.extend_from_slice(&link_id.to_be_bytes());
    write_req.extend_from_slice(&2000u32.to_be_bytes()); // io_timeout
    write_req.extend_from_slice(&2000u32.to_be_bytes()); // lock_timeout
    write_req.extend_from_slice(&8u32.to_be_bytes());    // flags = 8 (END)
    write_req.extend_from_slice(&6u32.to_be_bytes());    // data len = 6
    write_req.extend_from_slice(b"*IDN?\n\0\0");

    if send_rpc_record(&mut stream, &write_req).is_err() {
        destroy_link(&mut stream, link_id);
        return None;
    }
    let _ = recv_rpc_record(&mut stream); // Acknowledge write

    // 3. DEVICE_READ (proc 12)
    let mut read_req = Vec::new();
    read_req.extend_from_slice(&3u32.to_be_bytes());
    read_req.extend_from_slice(&0u32.to_be_bytes());
    read_req.extend_from_slice(&2u32.to_be_bytes());
    read_req.extend_from_slice(&395183u32.to_be_bytes());
    read_req.extend_from_slice(&1u32.to_be_bytes());
    read_req.extend_from_slice(&12u32.to_be_bytes()); // proc 12: DEVICE_READ
    read_req.extend_from_slice(&0u32.to_be_bytes());
    read_req.extend_from_slice(&0u32.to_be_bytes());
    read_req.extend_from_slice(&0u32.to_be_bytes());
    read_req.extend_from_slice(&0u32.to_be_bytes());
    read_req.extend_from_slice(&link_id.to_be_bytes());
    read_req.extend_from_slice(&1024u32.to_be_bytes()); // requestSize
    read_req.extend_from_slice(&2000u32.to_be_bytes()); // io_timeout
    read_req.extend_from_slice(&2000u32.to_be_bytes()); // lock_timeout
    read_req.extend_from_slice(&0u32.to_be_bytes());    // flags
    read_req.extend_from_slice(&10u32.to_be_bytes());   // termChar = '\n'

    if send_rpc_record(&mut stream, &read_req).is_err() {
        destroy_link(&mut stream, link_id);
        return None;
    }

    // ⚠️ `?` HERE WAS A LINK LEAK, AND IT TOOK A GATEWAY DOWN.
    // A VXI-11 link is a RESOURCE ON THE FAR END, and an E5810 has a small
    // fixed number of them. `recv_rpc_record(...).ok()?` returned on a read
    // timeout WITHOUT sending DESTROY_LINK, so every address whose instrument
    // was slow or absent left a link open on the gateway. Walked thirty
    // addresses at a time, twice a minute, that exhausted the device: it kept
    // answering pings and accepting TCP on 1024 while its web server and its
    // portmapper stopped responding altogether.
    // SO EVERY PATH OUT OF HERE DESTROYS THE LINK, and the read result is
    // handled rather than propagated.
    let read_resp = match recv_rpc_record(&mut stream) {
        Ok(resp) => resp,
        Err(_) => {
            destroy_link(&mut stream, link_id);
            return None;
        }
    };
    destroy_link(&mut stream, link_id);

    if read_resp.len() < 28 {
        return None;
    }
    let verf_len = u32::from_be_bytes([read_resp[16], read_resp[17], read_resp[18], read_resp[19]]) as usize;
    let base = 20 + ((verf_len + 3) / 4) * 4;
    if read_resp.len() < base + 16 {
        return None;
    }
    let accept_stat = u32::from_be_bytes([read_resp[base], read_resp[base + 1], read_resp[base + 2], read_resp[base + 3]]);
    let err = i32::from_be_bytes([read_resp[base + 4], read_resp[base + 5], read_resp[base + 6], read_resp[base + 7]]);
    if accept_stat != 0 || err != 0 {
        return None;
    }
    let data_len = u32::from_be_bytes([read_resp[base + 12], read_resp[base + 13], read_resp[base + 14], read_resp[base + 15]]) as usize;
    let data_start = base + 16;
    if read_resp.len() < data_start + data_len {
        return None;
    }

    let raw = String::from_utf8_lossy(&read_resp[data_start..data_start + data_len]).trim().to_string();
    if raw.is_empty() {
        return None;
    }

    let parts: Vec<&str> = raw.split(',').map(|s| s.trim()).collect();
    if parts.len() >= 2 {
        let make = parts[0].to_string();
        let model = parts[1].to_string();
        let serial = parts.get(2).unwrap_or(&"").to_string();
        let firmware = parts.get(3).unwrap_or(&"").to_string();
        let family = device_family(&model, &make);
        Some(ScpiInfo {
            make,
            model,
            serial,
            firmware,
            raw_idn: raw,
            family,
        })
    } else {
        Some(ScpiInfo {
            make: "Unknown".to_string(),
            model: raw.clone(),
            serial: "".to_string(),
            firmware: "".to_string(),
            raw_idn: raw,
            family: "Instrument".to_string(),
        })
    }
}

/// The instrument that IS the LAN endpoint — the ordinary case, and what every
/// existing caller means. Kept as its own name so those call sites read the
/// same as before.
pub fn probe_vxi11(ip: &str, port: u16) -> Option<ScpiInfo> {
    probe_vxi11_device(ip, port, "inst0")
}

/// Does a VXI-11 link OPEN for this device name? Used to settle which interface
/// name a gateway serves under without paying for a full `*IDN?` exchange.
pub(in crate::scanner) fn probe_vxi11_link_opens(ip: &str, port: u16, device: &str) -> bool {
    probe_vxi11_device(ip, port, device).is_some()
}
