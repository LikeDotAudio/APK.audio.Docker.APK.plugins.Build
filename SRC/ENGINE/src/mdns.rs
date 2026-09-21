// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Network sniffer and querier for mDNS / DNS-SD (RFC 6762 / 6763).

use std::collections::HashMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

fn get_instance_cache() -> &'static Mutex<HashMap<(String, String), String>> {
    static CACHE: OnceLock<Mutex<HashMap<(String, String), String>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub const MDNS_PORT: u16 = 5353;
pub const MDNS_GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);

#[derive(Debug, Clone)]
pub struct MdnsDiscovered {
    pub service_type: String,
    pub plugin_token: String,
    pub device_name: String,
    pub source_ip: String,
}

struct ServiceMapping {
    pattern: &'static str,
    service_type: &'static str,
    plugin_token: &'static str,
}

const MAPPINGS: &[ServiceMapping] = &[
    ServiceMapping {
        pattern: "_airplay",
        service_type: "_airplay._tcp",
        plugin_token: "appletv",
    },
    ServiceMapping {
        pattern: "_raop",
        service_type: "_raop._tcp",
        plugin_token: "appletv",
    },
    ServiceMapping {
        pattern: "_googlecast",
        service_type: "_googlecast._tcp",
        plugin_token: "chromecast",
    },
    ServiceMapping {
        pattern: "_netaudio",
        service_type: "_netaudio-arc._sub._audinate._udp",
        plugin_token: "dante",
    },
    ServiceMapping {
        pattern: "_audinate",
        service_type: "_audinate._udp",
        plugin_token: "dante",
    },
    ServiceMapping {
        pattern: "_ravenna",
        service_type: "_ravenna._tcp",
        plugin_token: "ravenna",
    },
    ServiceMapping {
        pattern: "_nmos-node",
        service_type: "_nmos-node._tcp",
        plugin_token: "nmos",
    },
    ServiceMapping {
        pattern: "_nmos-register",
        service_type: "_nmos-register._tcp",
        plugin_token: "nmos",
    },
    ServiceMapping {
        pattern: "_oca",
        service_type: "_oca._tcp",
        plugin_token: "aes70",
    },
    ServiceMapping {
        pattern: "_ipp",
        service_type: "_ipp._tcp",
        plugin_token: "printers",
    },
    ServiceMapping {
        pattern: "_printer",
        service_type: "_printer._tcp",
        plugin_token: "printers",
    },
    ServiceMapping {
        pattern: "_apple-midi",
        service_type: "_apple-midi._udp",
        plugin_token: "midi",
    },
    ServiceMapping {
        pattern: "_ndi",
        service_type: "_ndi._tcp",
        plugin_token: "ndi",
    },
];

/// Extract service instance name preceding the service pattern in mDNS payload.
pub fn extract_instance_name(buf: &[u8], pattern: &str) -> Option<String> {
    let pat_bytes = pattern.as_bytes();
    if let Some(pos) = buf.windows(pat_bytes.len()).position(|w| w == pat_bytes) {
        if pos >= 2 {
            let mut end = pos - 1;
            if end > 0 && (buf[end] == b'.' || buf[end] < 32) {
                end -= 1;
            }
            let mut start = end;
            while start > 0 && (buf[start] >= 32 && buf[start] <= 126 && buf[start] != b'.') {
                start -= 1;
            }
            if buf[start] < 32 || buf[start] == b'.' {
                start += 1;
            }
            if end >= start && (end - start + 1) >= 2 {
                if let Ok(name) = std::str::from_utf8(&buf[start..=end]) {
                    let trimmed = name.trim();
                    if !trimmed.is_empty() && !trimmed.starts_with('_') {
                        return Some(trimmed.to_string());
                    }
                }
            }
        }
    }
    None
}

pub fn inspect_mdns_payload(buf: &[u8], source_ip: &str) -> Vec<MdnsDiscovered> {
    // 1. Discard loopback, Docker bridge interfaces, and host machine's own local IPs
    if crate::net_utils::is_ignored_ip(source_ip) {
        return Vec::new();
    }

    let mut results = Vec::new();
    let text = String::from_utf8_lossy(buf);

    // Filter out audio channel announcements (e.g. _netaudio-chan._udp)
    if text.contains("_netaudio-chan") {
        return Vec::new();
    }

    for m in MAPPINGS {
        if text.contains(m.pattern) {
            let instance_opt = extract_instance_name(buf, m.pattern);
            if let Some(ref inst) = instance_opt {
                let low = inst.to_lowercase();
                if low.contains("midi-through")
                    || (low.starts_with("ch") && low.chars().nth(2).map_or(false, |c| c.is_ascii_digit()))
                    || (low.starts_with("channel") && low.chars().nth(7).map_or(false, |c| c.is_ascii_digit()))
                {
                    continue;
                }
            }

            let device_name = match instance_opt {
                Some(name) => {
                    let mut cache = get_instance_cache().lock().unwrap();
                    cache.insert((m.plugin_token.to_string(), source_ip.to_string()), name.clone());
                    name
                }
                None => {
                    let cache = get_instance_cache().lock().unwrap();
                    if let Some(cached) = cache.get(&(m.plugin_token.to_string(), source_ip.to_string())) {
                        cached.clone()
                    } else {
                        format!("{}:{}", m.plugin_token, source_ip)
                    }
                }
            };

            results.push(MdnsDiscovered {
                service_type: m.service_type.to_string(),
                plugin_token: m.plugin_token.to_string(),
                device_name,
                source_ip: source_ip.to_string(),
            });
        }
    }
    results
}

/// Construct a raw DNS query for `_services._dns-sd._udp.local`
fn make_services_query() -> Vec<u8> {
    let mut q = Vec::with_capacity(64);
    // Header: ID=0, Flags=0x0000, QDCOUNT=1, ANCOUNT=0, NSCOUNT=0, ARCOUNT=0
    q.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    // QNAME: _services . _dns-sd . _udp . local . 0
    let parts = ["_services", "_dns-sd", "_udp", "local"];
    for p in parts {
        q.push(p.len() as u8);
        q.extend_from_slice(p.as_bytes());
    }
    q.push(0x00);
    // QTYPE = PTR (12), QCLASS = IN (1)
    q.extend_from_slice(&[0x00, 0x0C, 0x00, 0x01]);
    q
}

pub fn start_sniffing(sender: Sender<MdnsDiscovered>) {
    std::thread::Builder::new()
        .name("mdns-sniffer".to_string())
        .spawn(move || {
            let socket = match socket2::Socket::new(
                socket2::Domain::IPV4,
                socket2::Type::DGRAM,
                Some(socket2::Protocol::UDP),
            ) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("⚠️ [mDNS] could not create socket: {e}");
                    return;
                }
            };

            let _ = socket.set_reuse_address(true);
            #[cfg(unix)]
            let _ = socket.set_reuse_port(true);

            if let Err(e) = socket.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, MDNS_PORT)).into()) {
                eprintln!("⚠️ [mDNS] could not bind UDP {MDNS_PORT}: {e}");
                return;
            }
            let _ = socket.set_read_timeout(Some(Duration::from_millis(500)));
            let sock: UdpSocket = socket.into();
            let _ = sock.join_multicast_v4(&MDNS_GROUP, &Ipv4Addr::UNSPECIFIED);

            println!("📡 [mDNS] Listening for DNS-SD service announcements on UDP {MDNS_PORT}...");

            // Query probe timer
            let query_sock = match sock.try_clone() {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("⚠️ [mDNS] clone socket error: {e}");
                    return;
                }
            };
            std::thread::Builder::new()
                .name("mdns-prober".to_string())
                .spawn(move || {
                    let dest = SocketAddr::from((MDNS_GROUP, MDNS_PORT));
                    let query = make_services_query();
                    loop {
                        let _ = query_sock.send_to(&query, dest);
                        std::thread::sleep(Duration::from_secs(30));
                    }
                })
                .expect("spawn mdns prober");

            let mut buf = [0u8; 4096];
            loop {
                match sock.recv_from(&mut buf) {
                    Ok((len, src)) => {
                        let matches = inspect_mdns_payload(&buf[..len], &src.ip().to_string());
                        for ev in matches {
                            let _ = sender.send(ev);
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
                        eprintln!("⚠️ [mDNS] recv error: {e}");
                        std::thread::sleep(Duration::from_secs(2));
                    }
                }
            }
        })
        .expect("spawn mdns thread");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_inspect_mdns_services() {
        let fake_payload = b"\x00\x00\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x09Apple TV\x08_airplay\x04_tcp\x05local\x00";
        let matches = inspect_mdns_payload(fake_payload, "192.168.1.120");
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].plugin_token, "appletv");
        assert_eq!(matches[0].source_ip, "192.168.1.120");
        assert_eq!(matches[0].device_name, "Apple TV");

        // Loopback and docker bridge IPs should be ignored
        assert!(inspect_mdns_payload(fake_payload, "127.0.0.1").is_empty());
        assert!(inspect_mdns_payload(fake_payload, "172.18.0.1").is_empty());
    }

    #[test]
    fn test_inspect_dante_mdns() {
        let fake_payload = b"\x00\x00\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x0cMyDanteDevice\x0d_netaudio-arc\x04_sub\x09_audinate\x04_udp\x05local\x00";
        let matches = inspect_mdns_payload(fake_payload, "192.168.1.150");
        assert!(!matches.is_empty());
        assert_eq!(matches[0].plugin_token, "dante");
        assert_eq!(matches[0].device_name, "MyDanteDevice");
    }
}
