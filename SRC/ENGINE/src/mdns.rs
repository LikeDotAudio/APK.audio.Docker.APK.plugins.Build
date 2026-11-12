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

/// instance -> the host its SRV record serves it from (`<uuid>.local`).
fn served_from_cache() -> &'static Mutex<HashMap<String, String>> {
    static CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Letters and digits only, lower case: `0bb426e5-069e-….local` and
/// `…-0bb426e5069e…` compare as one name.
fn squashed(s: &str) -> String {
    let s = s.trim().trim_end_matches('.');
    let s = s.strip_suffix(".local").unwrap_or(s);
    s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase()
}

/// Remember which host each instance in this message is SERVED FROM (its SRV
/// record's target; RFC 6763 §5). The last announcement wins: a Cast group
/// whose leader changes is served from the new leader's host.
pub fn remember_served_from(buf: &[u8]) {
    let found = srv_records(buf);
    if found.is_empty() {
        return;
    }
    let mut cache = served_from_cache().lock().unwrap();
    for (instance, host) in found {
        cache.insert(instance, host);
    }
}

/// THE BOX'S OWN INSTANCE, OR ONE IT HOSTS (ROAD-3726). A box announces its
/// own instance from its own host, named after it — `Google-Nest-Mini-0bb426e5…`
/// served from `0bb426e5-069e-….local`, `A61D0FBB7EAD@Living Room` from
/// `Living-Room.local`. An instance it HOSTS for something else (a Cast group
/// it leads, `Google-Cast-Group-43822cc0…`) is served from the same host but
/// carries another name. Some(true) = own, Some(false) = hosted, None = no
/// SRV heard for it (nothing is assumed). Read off the SRV record, never a
/// list of words.
pub fn is_own_instance(instance: &str) -> Option<bool> {
    let host = served_from_cache().lock().unwrap().get(instance).cloned()?;
    let host = squashed(&host);
    (host.len() >= 4).then(|| squashed(instance).contains(&host))
}

/// Every SRV record in the message: (instance, target host).
fn srv_records(buf: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if buf.len() < 12 {
        return out;
    }
    let count = |i: usize| u16::from_be_bytes([buf[i], buf[i + 1]]) as usize;
    let questions = count(4);
    let records = count(6) + count(8) + count(10);
    let mut at = 12;
    for _ in 0..questions {
        let Some((_, next)) = read_name(buf, at) else { return out };
        at = next + 4;
    }
    for _ in 0..records {
        let Some((owner, next)) = read_name(buf, at) else { return out };
        let (Some(kind), Some(size)) = (buf.get(next..next + 2), buf.get(next + 8..next + 10)) else {
            return out;
        };
        let rdata = next + 10;
        // SRV (33): priority, weight, port (2 each), then the target name.
        if u16::from_be_bytes([kind[0], kind[1]]) == 33 {
            let instance = owner.first().filter(|l| !l.is_empty() && !l.starts_with('_') && owner.get(1).is_some_and(|s| s.starts_with('_')));
            if let (Some(instance), Some((target, _))) = (instance, read_name(buf, rdata + 6)) {
                if !target.is_empty() {
                    out.push((instance.trim().to_string(), target.join(".")));
                }
            }
        }
        at = rdata + u16::from_be_bytes([size[0], size[1]]) as usize;
    }
    out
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

/// One DNS name at `at`, following compression pointers (RFC 1035 §4.1.4).
/// Returns its labels and the offset just past the name where it STARTED — a
/// pointer ends the name in place, wherever it jumps to.
fn read_name(buf: &[u8], mut at: usize) -> Option<(Vec<String>, usize)> {
    let mut labels = Vec::new();
    let mut resume = None;
    let mut hops = 0;
    loop {
        let len = *buf.get(at)? as usize;
        match len & 0xC0 {
            0x00 if len == 0 => return Some((labels, resume.unwrap_or(at + 1))),
            0x00 => {
                let label = buf.get(at + 1..at + 1 + len)?;
                labels.push(String::from_utf8_lossy(label).into_owned());
                at += 1 + len;
            }
            0xC0 => {
                let low = *buf.get(at + 1)? as usize;
                resume.get_or_insert(at + 2);
                hops += 1;
                if hops > 32 {
                    return None; // a pointer loop, not a name
                }
                at = ((len & 0x3F) << 8) | low;
            }
            _ => return None, // 0x40 / 0x80: reserved label types
        }
    }
}

/// Every name the message carries where a service instance can appear: the
/// question names, every record's owner (SRV and TXT are owned by the
/// instance) and the data of every PTR (which points AT the instance).
fn message_names(buf: &[u8]) -> Vec<Vec<String>> {
    let mut names = Vec::new();
    if buf.len() < 12 {
        return names;
    }
    let count = |i: usize| u16::from_be_bytes([buf[i], buf[i + 1]]) as usize;
    let questions = count(4);
    let records = count(6) + count(8) + count(10);
    let mut at = 12;
    for _ in 0..questions {
        let Some((labels, next)) = read_name(buf, at) else { return names };
        names.push(labels);
        at = next + 4; // QTYPE, QCLASS
    }
    for _ in 0..records {
        let Some((labels, next)) = read_name(buf, at) else { return names };
        names.push(labels);
        // TYPE(2) CLASS(2) TTL(4) RDLENGTH(2), then RDATA.
        let (Some(kind), Some(size)) = (buf.get(next..next + 2), buf.get(next + 8..next + 10)) else {
            return names;
        };
        let rdata = next + 10;
        if u16::from_be_bytes([kind[0], kind[1]]) == 12 {
            if let Some((target, _)) = read_name(buf, rdata) {
                names.push(target);
            }
        }
        at = rdata + u16::from_be_bytes([size[0], size[1]]) as usize;
    }
    names
}

/// The service instance name in an mDNS message: the label just before the
/// first `_service` label starting with `pattern`, in any name it carries.
///
/// PARSED, NOT SCANNED. This used to walk back from the pattern's bytes over
/// "printable" ones, which swallowed the instance label's LENGTH BYTE whenever
/// the label was 32..=126 bytes long, because that byte is then printable too:
/// `Google-Cast-Group-<32 hex>-1` (52 = '4') was published as
/// `4Google-Cast-Group-…-1`, `Google-Home-<32 hex>` (44 = ',') as
/// `,Google-Home-…`. Each mangled name was a presence document nothing else
/// links to, so the BareMetal launcher made a container for it that it could
/// never re-verify (no MAC, no address) and buried it 300 s later — measured
/// 2026-10-25: `apk-chromecast-4google-cast-group-6dd02…-1` destroyed and
/// re-created 105 s apart, every few minutes, for every Cast group.
pub fn extract_instance_name(buf: &[u8], pattern: &str) -> Option<String> {
    message_names(buf).into_iter().find_map(|labels| {
        let service = labels.iter().position(|l| l.starts_with(pattern))?;
        let instance = labels.get(service.checked_sub(1)?)?.trim();
        (!instance.is_empty() && !instance.starts_with('_')).then(|| instance.to_string())
    })
}

pub fn inspect_mdns_payload(buf: &[u8], source_ip: &str) -> Vec<MdnsDiscovered> {
    // 1. Discard loopback, Docker bridge interfaces, and host machine's own local IPs
    if crate::net_utils::is_ignored_ip(source_ip) {
        return Vec::new();
    }

    let mut results = Vec::new();
    let text = String::from_utf8_lossy(buf);
    remember_served_from(buf);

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
pub(crate) mod tests_support {
    /// One SRV record: `<instance>._googlecast._tcp.local` served from `host`.
    pub fn srv_message(instance: &str, host: &str) -> Vec<u8> {
        let mut msg = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        for label in [instance, "_googlecast", "_tcp", "local"] {
            msg.push(label.len() as u8);
            msg.extend_from_slice(label.as_bytes());
        }
        msg.push(0);
        msg.extend_from_slice(&[0, 33, 0x80, 1, 0, 0, 0, 120]);
        let mut rdata = vec![0, 0, 0, 0, 0x1f, 0x49];
        for label in [host, "local"] {
            rdata.push(label.len() as u8);
            rdata.extend_from_slice(label.as_bytes());
        }
        rdata.push(0);
        msg.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
        msg.extend_from_slice(&rdata);
        msg
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use super::tests_support::srv_message;

    #[test]
    fn test_inspect_mdns_services() {
        let fake_payload = b"\x00\x00\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x08Apple TV\x08_airplay\x04_tcp\x05local\x00";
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
        let fake_payload = b"\x00\x00\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x0dMyDanteDevice\x0d_netaudio-arc\x04_sub\x09_audinate\x04_udp\x05local\x00";
        let matches = inspect_mdns_payload(fake_payload, "192.168.1.150");
        assert!(!matches.is_empty());
        assert_eq!(matches[0].plugin_token, "dante");
        assert_eq!(matches[0].device_name, "MyDanteDevice");
    }
    /// A label 32..=126 bytes long has a PRINTABLE length byte, which the old
    /// byte scan read as the name's first character (52 = '4').
    #[test]
    fn long_instance_label_keeps_its_length_byte_out() {
        let instance = "Google-Cast-Group-6dd02efae3bb402794c16b75059a499e-1";
        assert_eq!(instance.len(), 52);
        let mut msg = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        // PTR _googlecast._tcp.local -> <instance>._googlecast._tcp.local,
        // the target compressed onto the owner name at offset 12.
        for label in ["_googlecast", "_tcp", "local"] {
            msg.push(label.len() as u8);
            msg.extend_from_slice(label.as_bytes());
        }
        msg.push(0);
        msg.extend_from_slice(&[0, 12, 0, 1, 0, 0, 0, 120]);
        let rdata = [&[instance.len() as u8][..], instance.as_bytes(), &[0xC0, 12]].concat();
        msg.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
        msg.extend_from_slice(&rdata);

        let found = inspect_mdns_payload(&msg, "44.44.44.159");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].device_name, instance);
    }

    /// ROAD-3726, as avahi resolved .159 on 2026-11-12: the Nest Mini's own
    /// instance and the Cast group it leads, both served from its host.
    #[test]
    fn the_srv_host_tells_a_boxs_own_instance_from_one_it_hosts() {
        let host = "0bb426e5-069e-6ecc-0866-a8a9f387e649";
        let own = "Google-Nest-Mini-0bb426e5069e6ecc0866a8a9f387e649";
        let group = "Google-Cast-Group-43822cc06e154fc980e1c37f07c5d045";
        assert_eq!(is_own_instance(own), None, "nothing assumed before an SRV is heard");
        inspect_mdns_payload(&srv_message(own, host), "44.44.44.159");
        inspect_mdns_payload(&srv_message(group, host), "44.44.44.159");
        assert_eq!(is_own_instance(own), Some(true));
        assert_eq!(is_own_instance(group), Some(false));
        inspect_mdns_payload(&srv_message("A61D0FBB7EAD@Living Room", "Living-Room"), "44.44.44.152");
        assert_eq!(is_own_instance("A61D0FBB7EAD@Living Room"), Some(true));
    }

    #[test]
    fn a_bare_service_query_names_no_instance() {
        assert_eq!(extract_instance_name(&make_services_query(), "_services"), None);
        let q = b"\x00\x00\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\x0b_googlecast\x04_tcp\x05local\x00\x00\x0c\x00\x01";
        assert_eq!(extract_instance_name(q, "_googlecast"), None);
    }

    #[test]
    fn a_pointer_loop_is_not_a_name() {
        let msg = b"\x00\x00\x00\x00\x00\x01\x00\x00\x00\x00\x00\x00\xC0\x0C";
        assert_eq!(extract_instance_name(msg, "_googlecast"), None);
    }
}
