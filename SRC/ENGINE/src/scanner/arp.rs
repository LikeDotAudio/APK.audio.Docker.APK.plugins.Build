// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The kernel's neighbour table, read from /proc/net/arp.
//!
//! NO ARP IS SENT FROM HERE ANY MORE. This file used to hold an AF_PACKET
//! who-has sweep of every candidate /24 on every up interface — twice an
//! unknown-device pass, once directly and once through a "trigger" that also
//! fired a UDP discard packet at all 254 addresses of each of the eleven
//! prefixes — and it was the only reason the engine held NET_RAW. PLUGIN.PING
//! already asks every neighbour once a minute (ICMP echo plus its own ARP
//! who-has, its arp.rs) and says each host that answers on
//! `APK.audio/System/Protocols/ping/Device/<ip>`, which the engine reads into
//! `ping_hosts`; the sweep takes its candidates from there (scan_unknown's
//! `heard`). PING's echoes go through the kernel, which resolves each
//! neighbour as it sends, so this table is still worth reading.

use std::fs;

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
