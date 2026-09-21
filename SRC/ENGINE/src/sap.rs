// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Network sniffer and parser for SAP (Session Announcement Protocol, RFC 2974 / AES67 / Ravenna).

use std::io;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::mpsc::Sender;
use std::time::Duration;

pub const SAP_PORT: u16 = 9875;
pub const SAP_GLOBAL_GROUP: Ipv4Addr = Ipv4Addr::new(224, 2, 127, 254);
pub const SAP_LOCAL_GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 255, 255);

#[derive(Debug, Clone)]
pub struct SapDiscovered {
    pub source_ip: String,
    pub session_name: String,
    pub payload: String,
}

pub fn parse_sap(buf: &[u8], source_ip: String) -> Option<SapDiscovered> {
    if crate::net_utils::is_ignored_ip(&source_ip) {
        return None;
    }
    if buf.len() < 8 {
        return None;
    }
    let flags = buf[0];
    let version = (flags >> 5) & 0x07;
    if version != 1 {
        return None;
    }
    let auth_len = buf[1] as usize;
    let is_ipv6 = (flags & 0x10) != 0;
    let ip_len = if is_ipv6 { 16 } else { 4 };
    let header_len = 4 + ip_len + (auth_len * 4);
    if buf.len() <= header_len {
        return None;
    }

    let payload = String::from_utf8_lossy(&buf[header_len..]).to_string();
    let mut session_name = "Unknown Session".to_string();
    for line in payload.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("s=") {
            session_name = rest.trim().to_string();
            break;
        }
    }

    Some(SapDiscovered {
        source_ip,
        session_name,
        payload,
    })
}

pub fn start_sniffing(sender: Sender<SapDiscovered>) {
    std::thread::Builder::new()
        .name("sap-sniffer".to_string())
        .spawn(move || {
            let socket = match socket2::Socket::new(
                socket2::Domain::IPV4,
                socket2::Type::DGRAM,
                Some(socket2::Protocol::UDP),
            ) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("⚠️ [SAP] could not create socket: {e}");
                    return;
                }
            };

            let _ = socket.set_reuse_address(true);
            #[cfg(unix)]
            let _ = socket.set_reuse_port(true);

            if let Err(e) = socket.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, SAP_PORT)).into()) {
                eprintln!("⚠️ [SAP] could not bind UDP {SAP_PORT}: {e}");
                return;
            }
            let _ = socket.set_read_timeout(Some(Duration::from_millis(500)));
            let sock: UdpSocket = socket.into();

            let _ = sock.join_multicast_v4(&SAP_GLOBAL_GROUP, &Ipv4Addr::UNSPECIFIED);
            let _ = sock.join_multicast_v4(&SAP_LOCAL_GROUP, &Ipv4Addr::UNSPECIFIED);

            println!("📡 [SAP] Listening for AES67/Ravenna/Dante announcements on UDP {SAP_PORT}...");
            let mut buf = [0u8; 4096];
            loop {
                match sock.recv_from(&mut buf) {
                    Ok((len, src)) => {
                        if let Some(event) = parse_sap(&buf[..len], src.ip().to_string()) {
                            let _ = sender.send(event);
                        }
                    }
                    Err(ref e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                        ) =>
                    {
                        continue;
                    }
                    Err(e) => {
                        eprintln!("⚠️ [SAP] receive error: {e}");
                        std::thread::sleep(Duration::from_secs(2));
                    }
                }
            }
        })
        .expect("spawn sap thread");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_sap_sdp() {
        let mut buf = Vec::new();
        // Header byte 0: version 1 (0x20)
        buf.push(0x20);
        // Auth len = 0
        buf.push(0x00);
        // Msg ID hash
        buf.extend_from_slice(&[0x12, 0x34]);
        // IPv4 source: 192.168.1.55
        buf.extend_from_slice(&[192, 168, 1, 55]);
        // SDP payload
        let sdp = "v=0\r\no=- 123 456 IN IP4 192.168.1.55\r\ns=Ravenna Test Stream 1\r\nm=audio 5004 RTP/AVP 96\r\n";
        buf.extend_from_slice(sdp.as_bytes());

        let parsed = parse_sap(&buf, "192.168.1.55".to_string()).expect("parse sap");
        assert_eq!(parsed.session_name, "Ravenna Test Stream 1");
        assert_eq!(parsed.source_ip, "192.168.1.55");
    }
}
