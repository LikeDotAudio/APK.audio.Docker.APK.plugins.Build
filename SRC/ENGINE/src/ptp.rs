// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Network sniffer and packet parser for PTP (IEEE 1588v1, 1588v2, gPTP).

use std::io;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::mpsc::Sender;
use std::time::Duration;

pub const PORT_EVENT: u16 = 319;
pub const PORT_GENERAL: u16 = 320;
pub const PTP_PRIMARY_GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 1, 129);
pub const PTP_PDELAY_GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 107);
pub const PTP_V1_ALT_GROUPS: [Ipv4Addr; 3] = [
    Ipv4Addr::new(224, 0, 1, 130),
    Ipv4Addr::new(224, 0, 1, 131),
    Ipv4Addr::new(224, 0, 1, 132),
];

#[derive(Debug, Clone)]
pub struct PtpDiscovered {
    pub source_ip: String,
    pub port: u16,
    pub version: u8,
    pub domain: u8,
    pub message_type: String,
    pub clock_identity: String,
    pub sequence_id: u16,
}

fn message_type_name(id: u8) -> &'static str {
    match id {
        0 => "Sync",
        1 => "Delay_Req",
        2 => "Pdelay_Req",
        3 => "Pdelay_Resp",
        8 => "Follow_Up",
        9 => "Delay_Resp",
        10 => "Pdelay_Resp_Follow_Up",
        11 => "Announce",
        12 => "Signaling",
        13 => "Management",
        _ => "Unknown",
    }
}

pub fn parse_ptp(buf: &[u8], source_ip: String, udp_port: u16) -> Option<PtpDiscovered> {
    if crate::net_utils::is_ignored_ip(&source_ip) {
        return None;
    }
    if buf.len() < 34 {
        return None;
    }
    let message_type_id = buf[0] & 0x0F;
    let version = buf[1] & 0x0F;
    if version != 1 && version != 2 {
        return None;
    }
    let domain = buf[4];
    let clock_id_bytes = &buf[20..28];
    let clock_identity = format!(
        "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
        clock_id_bytes[0],
        clock_id_bytes[1],
        clock_id_bytes[2],
        clock_id_bytes[3],
        clock_id_bytes[4],
        clock_id_bytes[5],
        clock_id_bytes[6],
        clock_id_bytes[7]
    );
    let seq_id = u16::from_be_bytes([buf[30], buf[31]]);

    Some(PtpDiscovered {
        source_ip,
        port: udp_port,
        version,
        domain,
        message_type: message_type_name(message_type_id).to_string(),
        clock_identity,
        sequence_id: seq_id,
    })
}

fn list_interfaces() -> Vec<Ipv4Addr> {
    let mut addrs = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/sys/class/net") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name == "lo" || name.starts_with("docker") || name.starts_with("br-") {
                continue;
            }
            if let Some(ip) = local_ipv4(&name) {
                if !ip.is_unspecified() && !ip.is_loopback() {
                    addrs.push(ip);
                }
            }
        }
    }
    addrs
}

fn local_ipv4(name: &str) -> Option<Ipv4Addr> {
    let fd = unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0) };
    if fd < 0 {
        return None;
    }
    let mut req: libc::ifreq = unsafe { std::mem::zeroed() };
    for (i, b) in name.bytes().take(15).enumerate() {
        req.ifr_name[i] = b as libc::c_char;
    }
    let rc = unsafe { libc::ioctl(fd, libc::SIOCGIFADDR, &mut req) };
    let addr = if rc == 0 {
        let sa = unsafe { &*(&req.ifr_ifru as *const _ as *const libc::sockaddr_in) };
        Some(Ipv4Addr::from(u32::from_be(sa.sin_addr.s_addr)))
    } else {
        None
    };
    unsafe { libc::close(fd) };
    addr
}

fn bind_ptp_socket(port: u16, ifaces: &[Ipv4Addr]) -> io::Result<UdpSocket> {
    let socket = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )?;
    socket.set_reuse_address(true)?;
    #[cfg(unix)]
    socket.set_reuse_port(true)?;
    socket.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)).into())?;
    socket.set_read_timeout(Some(Duration::from_millis(500)))?;
    let sock: UdpSocket = socket.into();

    let groups = [
        PTP_PRIMARY_GROUP,
        PTP_PDELAY_GROUP,
        PTP_V1_ALT_GROUPS[0],
        PTP_V1_ALT_GROUPS[1],
        PTP_V1_ALT_GROUPS[2],
    ];

    for g in groups {
        let _ = sock.join_multicast_v4(&g, &Ipv4Addr::UNSPECIFIED);
        for ip in ifaces {
            let _ = sock.join_multicast_v4(&g, ip);
        }
    }
    Ok(sock)
}

pub fn start_sniffing(sender: Sender<PtpDiscovered>) {
    let ifaces = list_interfaces();

    for port in [PORT_EVENT, PORT_GENERAL] {
        let s = sender.clone();
        let if_list = ifaces.clone();
        std::thread::Builder::new()
            .name(format!("ptp-sniffer:{port}"))
            .spawn(move || {
                match bind_ptp_socket(port, &if_list) {
                    Ok(sock) => {
                        println!("📡 [PTP] Listening for network PTP announcements on UDP {port}...");
                        let mut buf = [0u8; 2048];
                        loop {
                            match sock.recv_from(&mut buf) {
                                Ok((len, src)) => {
                                    if let Some(event) = parse_ptp(&buf[..len], src.ip().to_string(), port) {
                                        let _ = s.send(event);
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
                                    eprintln!("⚠️ [PTP] socket error on port {port}: {e}");
                                    std::thread::sleep(Duration::from_secs(2));
                                }
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!(
                            "⚠️ [PTP] could not bind UDP {port}: {e} (need net_bind_service or sudo)"
                        );
                    }
                }
            })
            .expect("spawn ptp thread");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_ptpv2_announce() {
        let mut pkt = [0u8; 64];
        pkt[0] = 0x0B; // Announce message
        pkt[1] = 0x02; // PTPv2
        pkt[4] = 0x00; // Domain 0
        pkt[20..28].copy_from_slice(&[0x00, 0x07, 0xf5, 0xff, 0xfe, 0x42, 0x06, 0xa2]);
        pkt[30] = 0x00;
        pkt[31] = 0x2A; // seq 42

        let parsed = parse_ptp(&pkt, "192.168.1.100".to_string(), 320).expect("parse ptp");
        assert_eq!(parsed.message_type, "Announce");
        assert_eq!(parsed.version, 2);
        assert_eq!(parsed.domain, 0);
        assert_eq!(parsed.clock_identity, "00:07:f5:ff:fe:42:06:a2");
        assert_eq!(parsed.sequence_id, 42);
        assert_eq!(parsed.source_ip, "192.168.1.100");
    }

    #[test]
    fn test_parse_ptpv2_sync() {
        let mut pkt = [0u8; 44];
        pkt[0] = 0x00; // Sync message
        pkt[1] = 0x02; // PTPv2
        pkt[4] = 0x01; // Domain 1
        pkt[20..28].copy_from_slice(&[0xaa, 0xbb, 0xcc, 0xff, 0xfe, 0x11, 0x22, 0x33]);

        let parsed = parse_ptp(&pkt, "192.168.1.101".to_string(), 319).expect("parse ptp");
        assert_eq!(parsed.message_type, "Sync");
        assert_eq!(parsed.domain, 1);
        assert_eq!(parsed.clock_identity, "aa:bb:cc:ff:fe:11:22:33");
    }

    #[test]
    fn test_rejects_invalid_short_packet() {
        let pkt = [0u8; 20];
        assert!(parse_ptp(&pkt, "127.0.0.1".to_string(), 319).is_none());
    }
}
