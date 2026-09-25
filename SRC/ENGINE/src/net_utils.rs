// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Network interface and IP validation utilities for discovery engine.

use std::net::Ipv4Addr;

/// Returns true if the given IP address is loopback, a Docker bridge network,
/// link-local, or one of the host machine's own local interfaces.
pub fn is_ignored_ip(ip_str: &str) -> bool {
    let clean = ip_str.trim();
    if clean.is_empty() || clean == "0.0.0.0" {
        return true;
    }
    if let Ok(ip) = clean.parse::<Ipv4Addr>() {
        // 127.0.0.0/8 (loopback)
        if ip.is_loopback() {
            return true;
        }
        let octets = ip.octets();
        // 172.16.0.0/12 (Docker bridge networks: 172.16.x.x - 172.31.x.x)
        if octets[0] == 172 && (16..=31).contains(&octets[1]) {
            return true;
        }
        // Link-local 169.254.0.0/16
        if octets[0] == 169 && octets[1] == 254 {
            return true;
        }
        // Host local interface IPs (e.g. 44.44.44.44)
        for host_ip in list_host_ips() {
            if ip == host_ip {
                return true;
            }
        }
    }
    false
}

/// Enumerate non-loopback, non-bridge local interface IPv4 addresses.
pub fn list_host_ips() -> Vec<Ipv4Addr> {
    let mut addrs = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/sys/class/net") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name == "lo"
                || name.starts_with("docker")
                || name.starts_with("br-")
                || name.starts_with("veth")
            {
                continue;
            }
            if let Some(ip) = local_interface_ipv4(&name) {
                if !ip.is_unspecified() && !ip.is_loopback() {
                    addrs.push(ip);
                }
            }
        }
    }
    addrs
}

/// Retrieve IPv4 address for a named network interface via SIOCGIFADDR ioctl.
pub fn local_interface_ipv4(name: &str) -> Option<Ipv4Addr> {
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

/// `AA-BB-cc:dd:EE:ff` → `aa:bb:cc:dd:ee:ff`. `None` for anything that is not
/// six octets, and for the all-zero address an incomplete ARP entry carries.
pub fn normalize_mac(mac: &str) -> Option<String> {
    let parts: Vec<&str> = mac.trim().split(|c| c == ':' || c == '-').collect();
    if parts.len() != 6 || parts.iter().any(|p| p.len() != 2 || !p.chars().all(|c| c.is_ascii_hexdigit())) {
        return None;
    }
    let out = parts.join(":").to_ascii_lowercase();
    (out != "00:00:00:00:00:00").then_some(out)
}

/// The MAC a PTP clock identity embeds, when it embeds one: an EUI-64 built
/// from a MAC carries `ff:fe` in its middle (`00:1d:c1:ff:fe:12:34:56` →
/// `00:1d:c1:12:34:56`). Anything else says nothing about the box.
pub fn eui64_to_mac(clock_identity: &str) -> Option<String> {
    let b: Vec<&str> = clock_identity.trim().split(|c| c == ':' || c == '-').collect();
    if b.len() != 8 || !b[3].eq_ignore_ascii_case("ff") || !b[4].eq_ignore_ascii_case("fe") {
        return None;
    }
    normalize_mac(&[b[0], b[1], b[2], b[5], b[6], b[7]].join(":"))
}

/// ── WHO IS AT EACH ADDRESS NOW: `/proc/net/arp` text → address → MAC.
///
/// COMPLETE ENTRIES ONLY (ATF_COM, flag 0x2). An incomplete entry is the
/// kernel still asking; it is not an answer, and reading its zero MAC as one
/// would "contradict" every piece of evidence at that address. Pure, so the
/// roster's identity rule can be tested without a network.
pub fn parse_arp_macs(content: &str) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    for line in content.lines().skip(1) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 6 {
            continue;
        }
        let flags = u32::from_str_radix(parts[2].trim_start_matches("0x"), 16).unwrap_or(0);
        if flags & 0x2 == 0 {
            continue;
        }
        if let Some(mac) = normalize_mac(parts[3]) {
            out.insert(parts[0].to_string(), mac);
        }
    }
    out
}

/// The live ARP table as address → MAC. Empty when it cannot be read.
pub fn read_arp_macs() -> std::collections::HashMap<String, String> {
    std::fs::read_to_string("/proc/net/arp").map(|c| parse_arp_macs(&c)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ignored_ips() {
        assert!(is_ignored_ip("127.0.0.1"));
        assert!(is_ignored_ip("127.0.0.2"));
        assert!(is_ignored_ip("172.17.0.1"));
        assert!(is_ignored_ip("172.18.0.1"));
        assert!(is_ignored_ip("172.20.0.1"));
        assert!(is_ignored_ip("169.254.1.1"));
        assert!(is_ignored_ip("0.0.0.0"));
        assert!(is_ignored_ip(""));

        // Remote IPs should NOT be ignored unless matching host IP
        assert!(!is_ignored_ip("192.168.1.50"));
        assert!(!is_ignored_ip("10.0.0.25"));
    }

    #[test]
    fn test_arp_reads_complete_entries_only() {
        let arp = "IP address       HW type     Flags       HW address            Mask     Device\n\
44.44.44.152     0x1         0x2         00:30:D3:0A:BE:D9     *        enp12s0\n\
44.44.44.155     0x1         0x0         00:00:00:00:00:00     *        enp12s0\n\
44.44.44.164     0x1         0x6         00:1d:c1:12:34:56     *        enp12s0\n";
        let m = parse_arp_macs(arp);
        assert_eq!(m.len(), 2);
        assert_eq!(m["44.44.44.152"], "00:30:d3:0a:be:d9");
        assert!(!m.contains_key("44.44.44.155"), "an incomplete entry is not an answer");
        assert_eq!(eui64_to_mac("00:1D:C1:FF:FE:12:34:56").as_deref(), Some("00:1d:c1:12:34:56"));
        assert_eq!(eui64_to_mac("00:1d:c1:12:34:56:78:9a"), None);
    }
}
