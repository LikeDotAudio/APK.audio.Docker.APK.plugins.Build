// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! "Is this host still answering?" — the one liveness probe the killer, the
//! HTTP routes and the graveyard's resurrection check all share. TCP only.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// Active liveness probe for a host IP, port, and protocol.
///
/// Returns `true` if the target is still alive and answering, `false` if dead.
pub fn probe_host_liveness(ip: &str, port: Option<u16>, protocol: &str) -> bool {
    let clean_ip = ip.trim();
    if clean_ip.is_empty() || clean_ip == "0.0.0.0" || crate::net_utils::is_ignored_ip(clean_ip) {
        return false;
    }

    // Special check for VXI-11 / SCPI instruments
    if protocol == "visa" || protocol == "scpi" {
        return crate::scanner::probe_device_liveness(clean_ip, port.unwrap_or(111), protocol);
    }

    // 1. If explicit port provided, attempt TCP connect with a fast timeout
    if let Some(p) = port {
        if p > 0 {
            let addr_str = format!("{}:{}", clean_ip, p);
            if let Ok(mut addrs) = addr_str.to_socket_addrs() {
                if let Some(sa) = addrs.next() {
                    if let Ok(mut stream) = TcpStream::connect_timeout(&sa, Duration::from_millis(350)) {
                        if p == 5025 {
                            let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
                            let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));
                            if stream.write_all(b"*IDN?\n").is_ok() {
                                let mut buf = [0u8; 64];
                                if let Ok(n) = stream.read(&mut buf) {
                                    return n > 0;
                                }
                            }
                        }
                        return true;
                    }
                }
            }
        }
    }

    // 2. Protocol-specific common probe ports
    let candidate_ports: &[u16] = match protocol {
        "visa" | "scpi" => &[5025, 1024, 80],
        "appletv" => &[7000, 5000, 80],
        "chromecast" => &[8008, 8009],
        "dante" => &[4321, 8700, 80],
        "ravenna" => &[80, 8080],
        "nmos" => &[80, 3211, 3212],
        "aes70" => &[65000, 50014, 80],
        "printers" => &[631, 9100, 80],
        "midi" => &[5004, 5005],
        "netgear" | "trendnet" => &[80, 443, 22],
        _ => &[80, 443, 22],
    };

    for &p in candidate_ports {
        let addr_str = format!("{}:{}", clean_ip, p);
        if let Ok(mut addrs) = addr_str.to_socket_addrs() {
            if let Some(sa) = addrs.next() {
                if TcpStream::connect_timeout(&sa, Duration::from_millis(200)).is_ok() {
                    return true;
                }
            }
        }
    }

    // NO ICMP FALLBACK HERE (PLAN-3316.01 loose end). There was a
    // `Command::new("ping")` one: the engine image has no ping binary, so in the
    // container it forked, failed to exec and answered "dead" on every probe
    // that reached it, and even with the binary a uid-1000 process cannot open
    // an ICMP socket on this host (ping_group_range). ICMP is PLUGIN:PING's job
    // — the one container that holds NET_RAW for it.

    // All probes failed: target is confirmed DEAD
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_probe_host_liveness_invalid_ip() {
        assert!(!probe_host_liveness("0.0.0.0", None, "visa"));
        assert!(!probe_host_liveness("", None, "visa"));
        assert!(!probe_host_liveness("127.0.0.1", None, "visa"));
    }
}
