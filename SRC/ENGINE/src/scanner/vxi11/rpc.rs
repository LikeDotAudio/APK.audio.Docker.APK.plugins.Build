// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! ONC-RPC record framing, XDR strings and the portmapper's GETPORT.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
use std::time::Duration;

pub(in crate::scanner) fn send_rpc_record(stream: &mut TcpStream, body: &[u8]) -> Result<(), std::io::Error> {
    let len = body.len() as u32;
    let header = (0x8000_0000u32 | len).to_be_bytes();
    stream.write_all(&header)?;
    stream.write_all(body)?;
    stream.flush()?;
    Ok(())
}

pub(in crate::scanner) fn recv_rpc_record(stream: &mut TcpStream) -> Result<Vec<u8>, std::io::Error> {
    let mut header = [0u8; 4];
    stream.read_exact(&mut header)?;
    let hdr_val = u32::from_be_bytes(header);
    let len = (hdr_val & 0x7FFF_FFFF) as usize;
    if len > 65536 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "RPC record too large",
        ));
    }
    let mut body = vec![0u8; len];
    stream.read_exact(&mut body)?;
    Ok(body)
}

/// RPC PMAPPROC_GETPORT (prog=100000, vers=2, proc=3), querying for
/// prog=395183 (DEVICE_CORE), vers=1, prot=6 (IPPROTO_TCP). The one request
/// both portmapper probes send, UDP and TCP alike.
fn getport_request() -> Vec<u8> {
    let mut req = Vec::with_capacity(56);
    req.extend_from_slice(&0x12345678u32.to_be_bytes()); // XID
    req.extend_from_slice(&0u32.to_be_bytes());          // CALL
    req.extend_from_slice(&2u32.to_be_bytes());          // RPC vers 2
    req.extend_from_slice(&100000u32.to_be_bytes());     // PMAPPROG
    req.extend_from_slice(&2u32.to_be_bytes());          // PMAPVERS
    req.extend_from_slice(&3u32.to_be_bytes());          // PMAPPROC_GETPORT
    req.extend_from_slice(&0u32.to_be_bytes());          // auth null
    req.extend_from_slice(&0u32.to_be_bytes());
    req.extend_from_slice(&0u32.to_be_bytes());          // verf null
    req.extend_from_slice(&0u32.to_be_bytes());
    req.extend_from_slice(&395183u32.to_be_bytes());     // DEVICE_CORE
    req.extend_from_slice(&1u32.to_be_bytes());          // vers 1
    req.extend_from_slice(&6u32.to_be_bytes());          // IPPROTO_TCP
    req.extend_from_slice(&0u32.to_be_bytes());          // port 0
    req
}

/// The ONC-RPC CALL header of one DEVICE_CORE request (prog 395183, vers 1):
/// XID, CALL, RPC version 2, program, version, procedure, then null auth and
/// null verifier. The procedure's own arguments follow it.
pub(in crate::scanner) fn call_header(xid: u32, proc_: u32) -> Vec<u8> {
    let mut req = Vec::new();
    req.extend_from_slice(&xid.to_be_bytes());
    req.extend_from_slice(&0u32.to_be_bytes()); // CALL
    req.extend_from_slice(&2u32.to_be_bytes()); // RPC vers 2
    req.extend_from_slice(&395183u32.to_be_bytes()); // DEVICE_CORE
    req.extend_from_slice(&1u32.to_be_bytes()); // vers 1
    req.extend_from_slice(&proc_.to_be_bytes());
    req.extend_from_slice(&0u32.to_be_bytes()); // auth null
    req.extend_from_slice(&0u32.to_be_bytes());
    req.extend_from_slice(&0u32.to_be_bytes()); // verf null
    req.extend_from_slice(&0u32.to_be_bytes());
    req
}

pub fn check_vxi11_udp(ip: &str) -> Option<u16> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.set_read_timeout(Some(Duration::from_millis(200))).ok()?;
    socket.set_write_timeout(Some(Duration::from_millis(200))).ok()?;

    let req = getport_request();

    let target = format!("{}:111", ip);
    socket.send_to(&req, &target).ok()?;

    let mut buf = [0u8; 512];
    let (len, _) = socket.recv_from(&mut buf).ok()?;
    if len >= 28 {
        let port = u32::from_be_bytes([buf[len - 4], buf[len - 3], buf[len - 2], buf[len - 1]]);
        if port > 0 && port < 65536 {
            return Some(port as u16);
        }
    }
    None
}

pub fn check_vxi11_tcp(ip: &str) -> Option<u16> {
    let addr_str = format!("{}:111", ip);
    let socket_addr = addr_str.to_socket_addrs().ok()?.next()?;
    let mut stream = TcpStream::connect_timeout(&socket_addr, Duration::from_millis(300)).ok()?;
    stream.set_read_timeout(Some(Duration::from_millis(500))).ok()?;
    stream.set_write_timeout(Some(Duration::from_millis(500))).ok()?;

    let req = getport_request();

    send_rpc_record(&mut stream, &req).ok()?;
    let resp = recv_rpc_record(&mut stream).ok()?;
    if resp.len() >= 28 {
        let port = u32::from_be_bytes([resp[resp.len() - 4], resp[resp.len() - 3], resp[resp.len() - 2], resp[resp.len() - 1]]);
        if port > 0 && port < 65536 {
            return Some(port as u16);
        }
    }
    None
}

/// XDR string: a 4-byte length, the bytes, then zero padding to the next
/// multiple of four. The device name used to be the literal `"inst0"` with its
/// padding typed out by hand, which is why only one device per gateway could
/// ever be addressed — see `probe_vxi11_device`.
pub(in crate::scanner) fn xdr_string(out: &mut Vec<u8>, value: &str) {
    let bytes = value.as_bytes();
    out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    out.extend_from_slice(bytes);
    let padding = (4 - (bytes.len() % 4)) % 4;
    out.extend_from_slice(&vec![0u8; padding]);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Big-endian words, the way every request here is built.
    fn words(ws: &[u32]) -> Vec<u8> {
        ws.iter().flat_map(|w| w.to_be_bytes()).collect()
    }

    /// The bytes on the wire, pinned as they were before the builders were
    /// shared: the GETPORT both portmapper probes send.
    #[test]
    fn test_getport_request_bytes_are_unchanged() {
        let want = words(&[0x12345678, 0, 2, 100000, 2, 3, 0, 0, 0, 0, 395183, 1, 6, 0]);
        assert_eq!(want.len(), 56);
        assert_eq!(getport_request(), want);
    }

    /// The four DEVICE_CORE headers probe_vxi11_device used to type out by
    /// hand: CREATE_LINK (xid 1, proc 10), DEVICE_WRITE (2, 11), DEVICE_READ
    /// (3, 12) and DESTROY_LINK (4, 23).
    #[test]
    fn test_call_header_bytes_are_unchanged() {
        for (xid, proc_) in [(1, 10), (2, 11), (3, 12), (4, 23)] {
            assert_eq!(call_header(xid, proc_), words(&[xid, 0, 2, 395183, 1, proc_, 0, 0, 0, 0]));
        }
    }
}
