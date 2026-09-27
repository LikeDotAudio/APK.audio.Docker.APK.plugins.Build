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

#[derive(Debug, Clone, Default)]
pub struct PtpDiscovered {
    pub source_ip: String,
    pub port: u16,
    pub version: u8,
    pub domain: u8,
    pub message_type: String,
    pub clock_identity: String,
    pub sequence_id: u16,
    /// The packet itself (PTP messages are 44–124 bytes). Kept so the state
    /// can read the profile, the grandmaster dataset and the time off it —
    /// on a clock's first packet of each type and every 100th after, not on
    /// every one: none of it changes packet to packet (`parse_detail`).
    pub raw: Vec<u8>,
}

/// What a PTP packet says about the KIND of PTP and the time it carries.
/// Read from `raw` only when the state asks — see `PtpDiscovered::raw`.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PtpDetail {
    /// v2 `majorSdoId` (was transportSpecific): 1 is gPTP / IEEE 802.1AS.
    pub transport_specific: u8,
    /// v2 `minorVersionPTP`: 1 is IEEE 1588-2019 (v2.1).
    pub minor_version: u8,
    /// v1 only: the subdomain name (`_DFLT`, `_ALT1`…).
    pub subdomain: Option<String>,
    pub flags: u16,
    pub two_step: bool,
    /// v2 flag: the time is on the PTP timescale (TAI), not ARB.
    pub ptp_timescale: bool,
    pub utc_offset_valid: bool,
    /// logMessageInterval of THIS message (Sync → sync rate, Announce →
    /// announce rate). 0x7F (unspecified) is `None`.
    pub log_interval: Option<i8>,
    /// Seconds + nanoseconds since the PTP epoch, when the message carries a
    /// usable one (Follow_Up precise origin, one-step Sync, Announce origin,
    /// v1 Sync/Follow_Up).
    pub timestamp: Option<(u64, u32)>,
    pub announce: Option<AnnounceDataset>,
    pub v1_grandmaster: Option<V1Grandmaster>,
}

/// The v2 Announce body — the grandmaster the BMCA is choosing on.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AnnounceDataset {
    pub grandmaster: String,
    pub priority1: u8,
    pub priority2: u8,
    pub clock_class: u8,
    pub clock_accuracy: u8,
    pub variance: u16,
    pub steps_removed: u16,
    pub time_source: u8,
    pub utc_offset: i16,
}

/// The grandmaster fields a PTPv1 Sync carries.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct V1Grandmaster {
    pub uuid: String,
    pub stratum: u8,
    pub identifier: String,
    pub variance: i16,
    pub preferred: bool,
    pub boundary_clock: bool,
    pub sync_interval: i8,
    pub utc_offset: i16,
}

fn mac6(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(":")
}

fn ts48(b: &[u8]) -> (u64, u32) {
    let secs = u64::from_be_bytes([0, 0, b[0], b[1], b[2], b[3], b[4], b[5]]);
    let ns = u32::from_be_bytes([b[6], b[7], b[8], b[9]]);
    (secs, ns)
}

/// The profile, the grandmaster and the time off one PTP packet.
pub fn parse_detail(buf: &[u8], version: u8) -> PtpDetail {
    let mut d = PtpDetail::default();
    if version == 1 {
        // IEEE 1588-2002: versionPTP(2) versionNetwork(2) subdomain(16)
        // messageType(1) sourceCommunicationTechnology(1) sourceUuid(6)
        // sourcePortId(2) sequenceId(2) control(1) reserved(1) flags(2)…
        if buf.len() < 40 {
            return d;
        }
        d.subdomain = Some(String::from_utf8_lossy(&buf[4..20]).trim_end_matches('\0').to_string());
        d.flags = u16::from_be_bytes([buf[34], buf[35]]);
        // PTP_ASSIST: a Follow_Up carries the precise time (two-step).
        d.two_step = buf[35] & 0x02 != 0;
        let control = buf[32];
        // Sync (0), Delay_Req (1): originTimestamp; Follow_Up (2): precise.
        if buf.len() >= 48 && matches!(control, 0 | 1) {
            let secs = u32::from_be_bytes([buf[40], buf[41], buf[42], buf[43]]) as u64;
            let ns = i32::from_be_bytes([buf[44], buf[45], buf[46], buf[47]]).unsigned_abs();
            d.timestamp = Some((secs, ns));
        }
        if control == 2 && buf.len() >= 52 {
            let secs = u32::from_be_bytes([buf[44], buf[45], buf[46], buf[47]]) as u64;
            let ns = i32::from_be_bytes([buf[48], buf[49], buf[50], buf[51]]).unsigned_abs();
            d.timestamp = Some((secs, ns));
        }
        if control == 0 && buf.len() >= 84 {
            d.v1_grandmaster = Some(V1Grandmaster {
                uuid: mac6(&buf[54..60]),
                stratum: buf[67],
                identifier: String::from_utf8_lossy(&buf[68..72]).trim_end_matches('\0').to_string(),
                variance: i16::from_be_bytes([buf[74], buf[75]]),
                preferred: buf[77] != 0,
                boundary_clock: buf[79] != 0,
                sync_interval: buf[83] as i8,
                utc_offset: i16::from_be_bytes([buf[50], buf[51]]),
            });
            d.log_interval = Some(buf[83] as i8);
        }
        return d;
    }
    if buf.len() < 34 {
        return d;
    }
    let mt = buf[0] & 0x0F;
    d.transport_specific = buf[0] >> 4;
    d.minor_version = buf[1] >> 4;
    d.flags = u16::from_be_bytes([buf[6], buf[7]]);
    d.two_step = buf[6] & 0x02 != 0;
    d.utc_offset_valid = buf[7] & 0x04 != 0;
    d.ptp_timescale = buf[7] & 0x08 != 0;
    d.log_interval = match buf[33] as i8 { 0x7F => None, v => Some(v) };
    if buf.len() >= 44 {
        let ts = ts48(&buf[34..44]);
        let usable = match mt {
            8 => true,                  // Follow_Up: preciseOriginTimestamp
            0 => !d.two_step,           // Sync: only one-step carries it
            11 => ts.0 != 0,            // Announce: often zero
            _ => false,
        };
        if usable {
            d.timestamp = Some(ts);
        }
    }
    if mt == 11 && buf.len() >= 64 {
        d.announce = Some(AnnounceDataset {
            utc_offset: i16::from_be_bytes([buf[44], buf[45]]),
            priority1: buf[47],
            clock_class: buf[48],
            clock_accuracy: buf[49],
            variance: u16::from_be_bytes([buf[50], buf[51]]),
            priority2: buf[52],
            grandmaster: buf[53..61].iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(":"),
            steps_removed: u16::from_be_bytes([buf[61], buf[62]]),
            time_source: buf[63],
        });
    }
    d
}

/// v1 `control` field → message name.
fn v1_message_name(control: u8) -> &'static str {
    match control {
        0 => "Sync",
        1 => "Delay_Req",
        2 => "Follow_Up",
        3 => "Delay_Resp",
        4 => "Management",
        _ => "Unknown",
    }
}

/// A v1 subdomain name as the v2 domain number IEEE 1588-2008 Annex maps it
/// to (`_DFLT` 0, `_ALT1` 1, `_ALT2` 2, `_ALT3` 3); anything else 0.
fn v1_domain(sub: &str) -> u8 {
    match sub {
        "_ALT1" => 1,
        "_ALT2" => 2,
        "_ALT3" => 3,
        _ => 0,
    }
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
    // ⚠️ PTPv1 IS A DIFFERENT HEADER. Read with the v2 layout, byte 4 is the
    // `_` of the subdomain `_DFLT` (0x5F = "domain 95"), bytes 20..28 are
    // messageType + commTechnology + the 6-byte UUID (one clock as two
    // identities, `01:01:…` and `02:01:…`), and byte 0 is versionPTP's high
    // byte, so every v1 packet read as "Sync". Metro16-DANTE2AVB showed as
    // two leaders on a domain 95 that does not exist.
    if version == 1 {
        if buf.len() < 36 {
            return None;
        }
        let sub = String::from_utf8_lossy(&buf[4..20]).trim_end_matches('\0').to_string();
        return Some(PtpDiscovered {
            source_ip,
            port: udp_port,
            version,
            domain: v1_domain(&sub),
            message_type: v1_message_name(buf[32]).to_string(),
            clock_identity: mac6(&buf[22..28]),
            sequence_id: u16::from_be_bytes([buf[30], buf[31]]),
            raw: buf.to_vec(),
        });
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
        raw: buf.to_vec(),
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
    fn a_v1_sync_is_read_as_v1_not_as_domain_95() {
        // Metro16-DANTE2AVB's Sync, as captured: subdomain _DFLT, UUID
        // 00:0a:92:02:77:5b, stratum 121, identifier DFLT, sync interval -2.
        let mut pkt = [0u8; 124];
        pkt[1] = 0x01;
        pkt[4..9].copy_from_slice(b"_DFLT");
        pkt[20] = 1;
        pkt[21] = 1;
        pkt[22..28].copy_from_slice(&[0x00, 0x0a, 0x92, 0x02, 0x77, 0x5b]);
        pkt[32] = 0; // Sync
        pkt[40..44].copy_from_slice(&1000u32.to_be_bytes());
        pkt[67] = 121;
        pkt[68..72].copy_from_slice(b"DFLT");
        pkt[83] = (-2i8) as u8;
        let p = parse_ptp(&pkt, "44.44.44.184".into(), 319).unwrap();
        assert_eq!((p.version, p.domain, p.message_type.as_str()), (1, 0, "Sync"));
        assert_eq!(p.clock_identity, "00:0a:92:02:77:5b");
        let d = parse_detail(&p.raw, 1);
        assert_eq!(d.subdomain.as_deref(), Some("_DFLT"));
        assert_eq!(d.timestamp, Some((1000, 0)));
        let gm = d.v1_grandmaster.unwrap();
        assert_eq!((gm.stratum, gm.identifier.as_str(), gm.sync_interval), (121, "DFLT", -2));
    }

    #[test]
    fn announce_and_follow_up_details_are_read() {
        // WBS-32ME-RIGHT's Announce: flags 000c, prio 200/200, class 255,
        // accuracy 0x21, time source 0x60, logMessageInterval 1.
        let mut a = [0u8; 64];
        a[0] = 0x0B;
        a[1] = 0x02;
        a[4] = 44;
        a[7] = 0x0c;
        a[33] = 1;
        a[47] = 200;
        a[48] = 255;
        a[49] = 0x21;
        a[52] = 200;
        a[53..61].copy_from_slice(&[0x00, 0x07, 0xf5, 0xff, 0xfe, 0x42, 0x06, 0xa2]);
        a[63] = 0x60;
        let d = parse_detail(&a, 2);
        assert!(d.ptp_timescale && d.utc_offset_valid);
        assert_eq!(d.log_interval, Some(1));
        let ds = d.announce.unwrap();
        assert_eq!((ds.priority1, ds.clock_class, ds.clock_accuracy, ds.time_source), (200, 255, 0x21, 0x60));
        assert_eq!(ds.grandmaster, "00:07:f5:ff:fe:42:06:a2");

        let mut f = [0u8; 44];
        f[0] = 0x08;
        f[1] = 0x02;
        f[34..40].copy_from_slice(&[0, 0, 0x6a, 0x3b, 0x5c, 0x10]);
        f[40..44].copy_from_slice(&500u32.to_be_bytes());
        assert_eq!(parse_detail(&f, 2).timestamp, Some((0x6a3b5c10, 500)));

        let mut g = [0u8; 54];
        g[0] = 0x12; // transportSpecific 1, Pdelay_Req
        g[1] = 0x02;
        assert_eq!(parse_detail(&g, 2).transport_specific, 1);
    }

    #[test]
    fn test_rejects_invalid_short_packet() {
        let pkt = [0u8; 20];
        assert!(parse_ptp(&pkt, "127.0.0.1".to_string(), 319).is_none());
    }
}
