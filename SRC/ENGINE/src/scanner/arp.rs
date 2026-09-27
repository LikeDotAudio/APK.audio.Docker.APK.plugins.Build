// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Layer-2 ARP: raw AF_PACKET request frames, and reading /proc/net/arp.

use std::fs;
use std::net::UdpSocket;
use std::time::{Duration, Instant};

fn parse_mac_bytes(s: &str) -> Option<[u8; 6]> {
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() != 6 {
        return None;
    }
    let mut bytes = [0u8; 6];
    for (i, p) in parts.iter().enumerate() {
        bytes[i] = u8::from_str_radix(p.trim(), 16).ok()?;
    }
    Some(bytes)
}

/// Executes a raw Layer 2 ARP sweep using AF_PACKET raw sockets across all
/// active physical network interfaces. Sends raw Ethernet broadcast frames
/// (ethertype ETH_P_ARP 0x0806) and listens for responses.
pub fn raw_arp_sweep(prefixes: &[String]) -> Vec<String> {
    let mut responding_ips = Vec::new();

    let net_dir = match fs::read_dir("/sys/class/net") {
        Ok(d) => d,
        Err(_) => return responding_ips,
    };

    for entry in net_dir.flatten() {
        let ifname = entry.file_name().to_string_lossy().to_string();
        if ifname == "lo"
            || ifname.starts_with("docker")
            || ifname.starts_with("br-")
            || ifname.starts_with("veth")
        {
            continue;
        }

        let operstate = fs::read_to_string(entry.path().join("operstate")).unwrap_or_default();
        let state_clean = operstate.trim().to_lowercase();
        if state_clean != "up" && state_clean != "unknown" {
            continue;
        }

        let ifindex_str = match fs::read_to_string(entry.path().join("ifindex")) {
            Ok(s) => s,
            Err(_) => continue,
        };
        let ifindex: i32 = match ifindex_str.trim().parse() {
            Ok(idx) => idx,
            Err(_) => continue,
        };

        let mac_str = match fs::read_to_string(entry.path().join("address")) {
            Ok(s) => s,
            Err(_) => continue,
        };
        let if_mac = match parse_mac_bytes(mac_str.trim()) {
            Some(b) => b,
            None => continue,
        };

        let if_ips = sweep_interface_arp(&ifname, ifindex, &if_mac, prefixes);
        for ip in if_ips {
            if !responding_ips.contains(&ip) {
                responding_ips.push(ip);
            }
        }
    }

    responding_ips
}

fn sweep_interface_arp(
    ifname: &str,
    ifindex: i32,
    if_mac: &[u8; 6],
    prefixes: &[String],
) -> Vec<String> {
    let mut ips = Vec::new();

    unsafe {
        let sock = libc::socket(
            libc::AF_PACKET,
            libc::SOCK_RAW,
            (libc::ETH_P_ARP as u16).to_be() as i32,
        );
        if sock < 0 {
            return ips;
        }

        let flags = libc::fcntl(sock, libc::F_GETFL, 0);
        if flags >= 0 {
            libc::fcntl(sock, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }

        let mut sll: libc::sockaddr_ll = std::mem::zeroed();
        sll.sll_family = libc::AF_PACKET as u16;
        sll.sll_protocol = (libc::ETH_P_ARP as u16).to_be();
        sll.sll_ifindex = ifindex;

        if libc::bind(
            sock,
            &sll as *const libc::sockaddr_ll as *const libc::sockaddr,
            std::mem::size_of::<libc::sockaddr_ll>() as libc::socklen_t,
        ) < 0
        {
            libc::close(sock);
            return ips;
        }

        let bcast_mac = [0xffu8; 6];
        let sender_ip = [44, 44, 44, 166];

        for prefix in prefixes {
            let p_str = if prefix.ends_with('.') {
                prefix.as_str()
            } else {
                prefix
            };
            for i in 1..255 {
                let target_str = format!("{}{}", p_str, i);
                let Ok(target_ip) = target_str.parse::<std::net::Ipv4Addr>() else {
                    continue;
                };
                let target_octets = target_ip.octets();

                let mut frame = [0u8; 42];
                frame[0..6].copy_from_slice(&bcast_mac);
                frame[6..12].copy_from_slice(if_mac);
                frame[12..14].copy_from_slice(&0x0806u16.to_be_bytes());

                frame[14..16].copy_from_slice(&1u16.to_be_bytes());
                frame[16..18].copy_from_slice(&0x0800u16.to_be_bytes());
                frame[18] = 6;
                frame[19] = 4;
                frame[20..22].copy_from_slice(&1u16.to_be_bytes()); // ARP Request
                frame[22..28].copy_from_slice(if_mac);
                frame[28..32].copy_from_slice(&sender_ip);
                frame[38..42].copy_from_slice(&target_octets);

                let mut to_sll: libc::sockaddr_ll = std::mem::zeroed();
                to_sll.sll_family = libc::AF_PACKET as u16;
                to_sll.sll_protocol = (libc::ETH_P_ARP as u16).to_be();
                to_sll.sll_ifindex = ifindex;
                to_sll.sll_halen = 6;
                to_sll.sll_addr[0..6].copy_from_slice(&bcast_mac);

                libc::sendto(
                    sock,
                    frame.as_ptr() as *const libc::c_void,
                    frame.len(),
                    0,
                    &to_sll as *const libc::sockaddr_ll as *const libc::sockaddr,
                    std::mem::size_of::<libc::sockaddr_ll>() as libc::socklen_t,
                );
            }
        }

        let start = Instant::now();
        let timeout = Duration::from_millis(350);
        let mut buf = [0u8; 1024];

        while start.elapsed() < timeout {
            let n = libc::recv(sock, buf.as_mut_ptr() as *mut libc::c_void, buf.len(), 0);
            if n >= 42 {
                let ethertype = u16::from_be_bytes([buf[12], buf[13]]);
                if ethertype == 0x0806 {
                    let oper = u16::from_be_bytes([buf[20], buf[21]]);
                    if oper == 2 {
                        let sha = &buf[22..28];
                        let spa = &buf[28..32];
                        let ip = format!("{}.{}.{}.{}", spa[0], spa[1], spa[2], spa[3]);
                        let mac = format!(
                            "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
                            sha[0], sha[1], sha[2], sha[3], sha[4], sha[5]
                        );
                        if !ips.contains(&ip) {
                            println!("📡 [RAW-ARP] Device responded on {}: IP={} MAC={}", ifname, ip, mac);
                            ips.push(ip);
                        }
                    }
                }
            } else {
                std::thread::sleep(Duration::from_millis(4));
            }
        }

        libc::close(sock);
    }

    ips
}

/// Triggers active Layer 2 ARP resolution across a /24 subnet prefix.
pub fn trigger_raw_arp_sweep(prefix: &str) {
    let p = if prefix.ends_with('.') { prefix.to_string() } else { format!("{}.", prefix) };
    let _ = raw_arp_sweep(&[p]);
    if let Ok(socket) = UdpSocket::bind("0.0.0.0:0") {
        let _ = socket.set_nonblocking(true);
        let dummy = [0u8; 1];
        for i in 1..255 {
            let target = format!("{}{}:9", prefix, i);
            let _ = socket.send_to(&dummy, &target);
        }
    }
}

pub fn parse_arp_table() -> Vec<(String, String, String)> {
    let mut entries = Vec::new();
    if let Ok(content) = fs::read_to_string("/proc/net/arp") {
        for line in content.lines().skip(1) {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 6 {
                let ip = parts[0];
                let flags = parts[2];
                let mac = parts[3];
                let iface = parts[5];
                if flags != "0x0"
                    && !iface.starts_with("br-")
                    && !iface.starts_with("docker")
                    && !iface.starts_with("veth")
                    && iface != "lo"
                {
                    entries.push((ip.to_string(), mac.to_string(), iface.to_string()));
                }
            }
        }
    }
    entries
}
