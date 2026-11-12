// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! One VXI-11 link to one named device: create, write `*IDN?`, read, destroy.

use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::scanner::idn::ScpiInfo;

use super::rpc::{call_header, recv_rpc_record, send_rpc_record, xdr_string};

/// `*IDN?` over VXI-11 against ONE named device on the far end.
///
/// `device` is the VXI-11 device name: `inst0` for an instrument that IS the
/// LAN endpoint, or `gpib0,<n>` for one sitting on the GPIB bus of a gateway
/// that is. THAT DISTINCTION IS THE WHOLE POINT — this bench's DMM, LCR meter,
/// distortion analyser and load are GPIB instruments behind an Agilent E5810 at
/// 44.44.44.222, so they have no address of their own to sweep for and were
/// invisible to a scanner that only ever asked for `inst0`.
pub fn probe_vxi11_device(ip: &str, port: u16, device: &str) -> Option<ScpiInfo> {
    match probe_vxi11_device_outcome(ip, port, device) {
        LinkOutcome::Answered(info) => Some(info),
        LinkOutcome::Refused(_) | LinkOutcome::Silent => None,
    }
}

/// What ONE VXI-11 `*IDN?` attempt came to.
///
/// ⚠️ "NO ANSWER" IS NOT "REFUSED", AND THE SWEEP USED TO TREAT THEM AS ONE.
/// A gateway REFUSES `inst0`: CREATE_LINK comes back with a VXI-11 error code
/// (an E5810 says 3, "device not accessible"). An instrument on a link that
/// cannot carry the exchange says NOTHING: the connect or the reply times out.
/// The N9340B at 44.44.44.164 (2026-11-12) sits on a 10 Mbit half-duplex port
/// that the switch fills with flooded AES67 multicast; its CREATE_LINK never
/// got a reply, and the sweep logged "refused inst0 — that is what a LAN/GPIB
/// gateway does. Walking its bus…" and walked a spectrum analyser for a GPIB
/// bus it does not have, adding links to a box that could not answer one.
/// Only `Refused` is evidence of a gateway.
#[derive(Debug)]
pub enum LinkOutcome {
    /// The device answered `*IDN?`.
    Answered(ScpiInfo),
    /// CREATE_LINK came back with this VXI-11 error code (3 = device not
    /// accessible, 9 = out of resources, 11 = device locked, …) or the RPC
    /// itself was not accepted (reported as the negated accept_stat).
    Refused(i32),
    /// No usable reply: the connect, the CREATE_LINK reply, or the exchange on
    /// an open link timed out or failed. Says nothing about what the box is.
    Silent,
}

/// probe_vxi11_device, keeping WHY it got no answer — see LinkOutcome.
pub fn probe_vxi11_device_outcome(ip: &str, port: u16, device: &str) -> LinkOutcome {
    use LinkOutcome::Silent;
    let Some(socket_addr) = format!("{}:{}", ip, port).to_socket_addrs().ok().and_then(|mut a| a.next()) else {
        return Silent;
    };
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
    let Ok(mut stream) = TcpStream::connect_timeout(&socket_addr, Duration::from_millis(1500)) else {
        return Silent;
    };
    if stream.set_read_timeout(Some(Duration::from_millis(5000))).is_err()
        || stream.set_write_timeout(Some(Duration::from_millis(5000))).is_err()
    {
        return Silent;
    }

    // 1. CREATE_LINK (device named by the caller, proc 10)
    let mut create_req = call_header(1, 10); // proc 10: CREATE_LINK
    // Args: clientId = 0, lockDevice = 0, lock_timeout = 2000, device = "inst0" (padded to 8 bytes)
    create_req.extend_from_slice(&0i32.to_be_bytes());
    create_req.extend_from_slice(&0u32.to_be_bytes());
    create_req.extend_from_slice(&2000u32.to_be_bytes());
    xdr_string(&mut create_req, device);

    if send_rpc_record(&mut stream, &create_req).is_err() {
        return Silent;
    }
    let Ok(resp) = recv_rpc_record(&mut stream) else {
        return Silent;
    };
    let link_id = match create_link_reply(&resp) {
        Some(Ok(link_id)) => link_id,
        Some(Err(code)) => return LinkOutcome::Refused(code),
        None => return Silent,
    };

    let destroy_link = |stream: &mut TcpStream, link: i32| {
        let mut req = call_header(4, 23); // proc 23: DESTROY_LINK
        req.extend_from_slice(&link.to_be_bytes());
        let _ = send_rpc_record(stream, &req);
    };

    // 2. DEVICE_WRITE (proc 11, *IDN?\n)
    let mut write_req = call_header(2, 11); // proc 11: DEVICE_WRITE
    write_req.extend_from_slice(&link_id.to_be_bytes());
    write_req.extend_from_slice(&2000u32.to_be_bytes()); // io_timeout
    write_req.extend_from_slice(&2000u32.to_be_bytes()); // lock_timeout
    write_req.extend_from_slice(&8u32.to_be_bytes());    // flags = 8 (END)
    write_req.extend_from_slice(&6u32.to_be_bytes());    // data len = 6
    write_req.extend_from_slice(b"*IDN?\n\0\0");

    if send_rpc_record(&mut stream, &write_req).is_err() {
        destroy_link(&mut stream, link_id);
        return Silent;
    }
    let _ = recv_rpc_record(&mut stream); // Acknowledge write

    // 3. DEVICE_READ (proc 12)
    let mut read_req = call_header(3, 12); // proc 12: DEVICE_READ
    read_req.extend_from_slice(&link_id.to_be_bytes());
    read_req.extend_from_slice(&1024u32.to_be_bytes()); // requestSize
    read_req.extend_from_slice(&2000u32.to_be_bytes()); // io_timeout
    read_req.extend_from_slice(&2000u32.to_be_bytes()); // lock_timeout
    read_req.extend_from_slice(&0u32.to_be_bytes());    // flags
    read_req.extend_from_slice(&10u32.to_be_bytes());   // termChar = '\n'

    if send_rpc_record(&mut stream, &read_req).is_err() {
        destroy_link(&mut stream, link_id);
        return Silent;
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
            return Silent;
        }
    };
    destroy_link(&mut stream, link_id);

    if read_resp.len() < 28 {
        return Silent;
    }
    let verf_len = u32::from_be_bytes([read_resp[16], read_resp[17], read_resp[18], read_resp[19]]) as usize;
    let base = 20 + ((verf_len + 3) / 4) * 4;
    if read_resp.len() < base + 16 {
        return Silent;
    }
    let accept_stat = u32::from_be_bytes([read_resp[base], read_resp[base + 1], read_resp[base + 2], read_resp[base + 3]]);
    let err = i32::from_be_bytes([read_resp[base + 4], read_resp[base + 5], read_resp[base + 6], read_resp[base + 7]]);
    if accept_stat != 0 || err != 0 {
        return Silent;
    }
    let data_len = u32::from_be_bytes([read_resp[base + 12], read_resp[base + 13], read_resp[base + 14], read_resp[base + 15]]) as usize;
    let data_start = base + 16;
    if read_resp.len() < data_start + data_len {
        return Silent;
    }

    let raw = String::from_utf8_lossy(&read_resp[data_start..data_start + data_len]).trim().to_string();
    if raw.is_empty() {
        return Silent;
    }

    LinkOutcome::Answered(ScpiInfo::from_idn(raw))
}

/// CREATE_LINK's reply: `Ok(link id)`, `Err(code)` when the far end refused —
/// the VXI-11 error, or the negated RPC accept_stat when the call itself was
/// not accepted — or `None` when the record is too short to read.
fn create_link_reply(resp: &[u8]) -> Option<Result<i32, i32>> {
    if resp.len() < 28 {
        return None;
    }
    let verf_len = u32::from_be_bytes([resp[16], resp[17], resp[18], resp[19]]) as usize;
    let base = 20 + ((verf_len + 3) / 4) * 4;
    if resp.len() < base + 4 {
        return None;
    }
    let accept_stat = u32::from_be_bytes([resp[base], resp[base + 1], resp[base + 2], resp[base + 3]]);
    if accept_stat != 0 {
        return Some(Err(-(accept_stat as i32)));
    }
    if resp.len() < base + 12 {
        return None;
    }
    let err = i32::from_be_bytes([resp[base + 4], resp[base + 5], resp[base + 6], resp[base + 7]]);
    if err != 0 {
        return Some(Err(err));
    }
    Some(Ok(i32::from_be_bytes([resp[base + 8], resp[base + 9], resp[base + 10], resp[base + 11]])))
}

/// The instrument that IS the LAN endpoint — the ordinary case, and what every
/// existing caller means. Kept as its own name so those call sites read the
/// same as before.
pub fn probe_vxi11(ip: &str, port: u16) -> Option<ScpiInfo> {
    probe_vxi11_device(ip, port, "inst0")
}

/// probe_vxi11, keeping why `inst0` gave no answer (see LinkOutcome).
pub fn probe_vxi11_outcome(ip: &str, port: u16) -> LinkOutcome {
    probe_vxi11_device_outcome(ip, port, "inst0")
}

/// Does a VXI-11 link OPEN for this device name? Used to settle which interface
/// name a gateway serves under without paying for a full `*IDN?` exchange.
pub(in crate::scanner) fn probe_vxi11_link_opens(ip: &str, port: u16, device: &str) -> bool {
    probe_vxi11_device(ip, port, device).is_some()
}

#[cfg(test)]
mod tests {
    use super::create_link_reply;

    /// A CREATE_LINK reply: xid, REPLY, MSG_ACCEPTED, null verifier, then
    /// accept_stat, error, lid, abortPort, maxRecvSize.
    fn reply(accept_stat: u32, err: i32, lid: i32) -> Vec<u8> {
        let mut r = Vec::new();
        for w in [1u32, 1, 0, 0, 0] {
            r.extend_from_slice(&w.to_be_bytes());
        }
        r.extend_from_slice(&accept_stat.to_be_bytes());
        r.extend_from_slice(&err.to_be_bytes());
        r.extend_from_slice(&lid.to_be_bytes());
        r.extend_from_slice(&0u32.to_be_bytes());
        r.extend_from_slice(&1024u32.to_be_bytes());
        r
    }

    #[test]
    fn test_create_link_reply_tells_link_refusal_and_garbage_apart() {
        assert_eq!(create_link_reply(&reply(0, 0, 7)), Some(Ok(7)));
        // An E5810 refusing `inst0`: "device not accessible".
        assert_eq!(create_link_reply(&reply(0, 3, 0)), Some(Err(3)));
        // Out of link resources is a refusal too, with its own code.
        assert_eq!(create_link_reply(&reply(0, 9, 0)), Some(Err(9)));
        // PROG_UNAVAIL: the RPC was not accepted at all.
        assert_eq!(create_link_reply(&reply(1, 0, 0)), Some(Err(-1)));
        // A truncated record is not a refusal — it is no answer.
        assert_eq!(create_link_reply(&[0u8; 12]), None);
    }
}
