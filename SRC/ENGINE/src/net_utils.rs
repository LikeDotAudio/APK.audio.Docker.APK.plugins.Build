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
}
