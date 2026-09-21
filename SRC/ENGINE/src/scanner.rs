// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Active network scanner and continuous circling discovery loop.
//!
//! Circling architecture:
//! Every 30 seconds (or configured interval):
//! 1. Verify previously discovered / known devices first (quick targeted probe).
//! 2. Perform a full scan / sweep on unknown devices (ARP cache + local subnet probe).
//! 3. Broadcast discovery presence & protocol topics onto MQTT.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::net_utils::{is_ignored_ip, list_host_ips};
use crate::DiscoveryMsg;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredDevice {
    pub id: String,
    pub ip: String,
    pub port: u16,
    pub protocol: String,
    pub family: String,
    pub make: String,
    pub model: String,
    pub serial: String,
    pub firmware: String,
    pub raw_idn: String,
    pub resource: String,
    pub status: String,
    pub is_online: bool,
    pub first_seen: u64,
    pub last_seen: u64,
}

#[derive(Debug, Clone)]
pub struct ScpiInfo {
    pub make: String,
    pub model: String,
    pub serial: String,
    pub firmware: String,
    pub raw_idn: String,
    pub family: String,
}

#[derive(Debug, Clone)]
pub enum ScannerEvent {
    DeviceDiscovered(DiscoveredDevice),
    DeviceVerified(DiscoveredDevice),
    DeviceOffline(DiscoveredDevice),
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn infer_family(model: &str, _make: &str) -> String {
    let m = model.to_uppercase();
    if m.contains("33220")
        || m.contains("33250")
        || m.contains("33500")
        || m.contains("AFG")
        || m.contains("DG")
        || m.contains("FGEN")
        || m.contains("AWG")
    {
        "Generator".to_string()
    } else if m.contains("DSO")
        || m.contains("MSO")
        || m.contains("SDS")
        || m.contains("TBS")
        || m.contains("TDS")
        || m.contains("SCOPE")
    {
        "Scope".to_string()
    } else if m.contains("34401")
        || m.contains("34461")
        || m.contains("DMM")
        || m.contains("2000")
        || m.contains("DM")
    {
        "Multimeter".to_string()
    } else if m.contains("E5810") || m.contains("GATEWAY") || m.contains("GPIB") {
        "Gateway".to_string()
    } else if m.contains("E3631")
        || m.contains("POWER")
        || m.contains("SPD")
        || m.contains("DP8")
        || m.contains("PSU")
    {
        "PowerSupply".to_string()
    } else if m.contains("N9340")
        || m.contains("SPECTRUM")
        || m.contains("RSA")
        || m.contains("FSH")
        || m.contains("N90")
    {
        "Spectrum".to_string()
    } else {
        "Instrument".to_string()
    }
}

fn resolve_storage_path() -> PathBuf {
    let candidates = [
        "/var/lib/apkaudio/discovered_devices.json",
        "/storage/discovered_devices.json",
        "/tmp/discovered_devices.json",
    ];
    for c in candidates {
        let p = Path::new(c);
        if let Some(parent) = p.parent() {
            if parent.exists() {
                return p.to_path_buf();
            }
        }
    }
    PathBuf::from("/tmp/discovered_devices.json")
}

pub struct Scanner {
    pub known_devices: HashMap<String, DiscoveredDevice>,
    storage_path: PathBuf,
}

impl Scanner {
    pub fn new() -> Self {
        let storage_path = resolve_storage_path();
        let mut scanner = Self {
            known_devices: HashMap::new(),
            storage_path,
        };
        scanner.load();
        scanner
    }

    fn load(&mut self) {
        if self.storage_path.exists() {
            if let Ok(content) = fs::read_to_string(&self.storage_path) {
                if let Ok(devices) = serde_json::from_str::<HashMap<String, DiscoveredDevice>>(&content) {
                    println!(
                        "💾 [SCANNER] Loaded {} previously discovered device(s) from {}",
                        devices.len(),
                        self.storage_path.display()
                    );
                    self.known_devices = devices;
                }
            }
        }

        // Seed default bench instruments if not present, including historical N9340B records
        let now = now_secs();
        self.known_devices.entry("n9340b-cn09004321".to_string()).or_insert_with(|| {
            DiscoveredDevice {
                id: "n9340b-cn09004321".to_string(),
                ip: "192.168.1.188".to_string(),
                port: 111,
                protocol: "visa".to_string(),
                family: "Spectrum".to_string(),
                make: "Agilent".to_string(),
                model: "N9340B".to_string(),
                serial: "CN09004321".to_string(),
                firmware: "A.02.05".to_string(),
                raw_idn: "Agilent,N9340B,CN09004321,A.02.05".to_string(),
                resource: "TCPIP0::192.168.1.188::INSTR".to_string(),
                status: "offline".to_string(),
                is_online: false,
                first_seen: now,
                last_seen: now,
            }
        });

        self.known_devices.entry("n9340b-cn03480580".to_string()).or_insert_with(|| {
            DiscoveredDevice {
                id: "n9340b-cn03480580".to_string(),
                ip: "44.44.44.66".to_string(),
                port: 111,
                protocol: "visa".to_string(),
                family: "Spectrum".to_string(),
                make: "Keysight Technologies".to_string(),
                model: "N9340B".to_string(),
                serial: "CN03480580".to_string(),
                firmware: "A.02.07".to_string(),
                raw_idn: "Keysight Technologies,N9340B,CN03480580,A.02.07".to_string(),
                resource: "TCPIP0::44.44.44.66::INSTR".to_string(),
                status: "offline".to_string(),
                is_online: false,
                first_seen: now,
                last_seen: now,
            }
        });
    }

    fn save(&self) {
        if let Ok(data) = serde_json::to_string_pretty(&self.known_devices) {
            let _ = fs::write(&self.storage_path, data);
        }
    }

    /// Phase 1: Verify previously discovered devices
    pub fn check_known_devices(&mut self) -> Vec<ScannerEvent> {
        let mut events = Vec::new();
        let now = now_secs();

        for (_id, dev) in self.known_devices.iter_mut() {
            let is_responsive = probe_device_liveness(&dev.ip, dev.port, &dev.protocol);
            if is_responsive {
                dev.is_online = true;
                dev.status = "identified".to_string();
                dev.last_seen = now;
                println!(
                    "🔄 [DISCOVERY-CIRCLING] Known device verified ONLINE: {} {} ({}) at {}:{}",
                    dev.make, dev.model, dev.serial, dev.ip, dev.port
                );
                events.push(ScannerEvent::DeviceVerified(dev.clone()));
            } else if dev.is_online {
                dev.is_online = false;
                dev.status = "offline".to_string();
                println!(
                    "⚠️ [DISCOVERY-CIRCLING] Known device went OFFLINE: {} {} at {}:{}",
                    dev.make, dev.model, dev.ip, dev.port
                );
                events.push(ScannerEvent::DeviceOffline(dev.clone()));
            }
        }

        if !events.is_empty() {
            self.save();
        }

        events
    }

    fn reconcile_or_insert_device(
        &mut self,
        scpi: ScpiInfo,
        ip: &str,
        port: u16,
        resource: &str,
        now: u64,
    ) -> DiscoveredDevice {
        // Look for existing device with same serial (case-insensitive) or same model if offline
        let existing_key = self.known_devices.iter().find_map(|(k, d)| {
            if !scpi.serial.is_empty() && d.serial.eq_ignore_ascii_case(&scpi.serial) {
                Some(k.clone())
            } else if d.model.eq_ignore_ascii_case(&scpi.model) && !d.is_online {
                Some(k.clone())
            } else {
                None
            }
        });

        if let Some(old_key) = existing_key {
            let mut dev = self.known_devices.remove(&old_key).unwrap();
            println!(
                "🎯 [DISCOVERY-RECONCILE] Device relocated/updated: {} {} (Serial: {}) moved from {}:{} to {}:{}",
                dev.make, dev.model, dev.serial, dev.ip, dev.port, ip, port
            );
            dev.ip = ip.to_string();
            dev.port = port;
            dev.resource = resource.to_string();
            dev.status = "identified".to_string();
            dev.is_online = true;
            dev.last_seen = now;
            if !scpi.make.is_empty() && scpi.make != "Unknown" {
                dev.make = scpi.make;
            }
            if !scpi.model.is_empty() {
                dev.model = scpi.model;
            }
            if !scpi.serial.is_empty() {
                dev.serial = scpi.serial;
            }
            if !scpi.firmware.is_empty() {
                dev.firmware = scpi.firmware;
            }
            if !scpi.raw_idn.is_empty() {
                dev.raw_idn = scpi.raw_idn;
            }
            self.known_devices.insert(dev.id.clone(), dev.clone());
            dev
        } else {
            let id = format!(
                "{}-{}",
                scpi.model.to_lowercase().replace(' ', "-"),
                if !scpi.serial.is_empty() {
                    scpi.serial.to_lowercase().replace(' ', "-")
                } else {
                    ip.replace('.', "-")
                }
            );
            let dev = DiscoveredDevice {
                id: id.clone(),
                ip: ip.to_string(),
                port,
                protocol: "visa".to_string(),
                family: scpi.family,
                make: scpi.make,
                model: scpi.model,
                serial: scpi.serial,
                firmware: scpi.firmware,
                raw_idn: scpi.raw_idn,
                resource: resource.to_string(),
                status: "identified".to_string(),
                is_online: true,
                first_seen: now,
                last_seen: now,
            };
            println!(
                "🎯 [DISCOVERY-SCAN] NEW EQUIPMENT DISCOVERED: {} {} (Serial: {}) at {}:{}",
                dev.make, dev.model, dev.serial, dev.ip, dev.port
            );
            self.known_devices.insert(id, dev.clone());
            dev
        }
    }

    /// Phase 2: Full scan on things it does not know
    pub fn scan_unknown(&mut self) -> Vec<ScannerEvent> {
        let mut events = Vec::new();
        let now = now_secs();

        // 1. Gather candidate IPs from ARP table and multiple candidate subnets
        let mut candidate_ips = Vec::new();

        // From /proc/net/arp
        for (ip, _mac, _dev) in parse_arp_table() {
            if !is_ignored_ip(&ip) && !candidate_ips.contains(&ip) {
                candidate_ips.push(ip);
            }
        }

        // Subnet sweep: detect local subnet prefix from host interfaces + candidate subnets
        let mut prefixes = Vec::new();
        for host_ip in list_host_ips() {
            let octets = host_ip.octets();
            let prefix = format!("{}.{}.{}.", octets[0], octets[1], octets[2]);
            if !prefixes.contains(&prefix) {
                prefixes.push(prefix);
            }
        }

        // Standard instrument candidate subnets
        for default_sub in ["192.168.1.", "192.168.0.", "192.168.32."] {
            let s = default_sub.to_string();
            if !prefixes.contains(&s) {
                prefixes.push(s);
            }
        }

        // Subnets from known devices
        for dev in self.known_devices.values() {
            if let Ok(ip) = dev.ip.parse::<std::net::Ipv4Addr>() {
                let oct = ip.octets();
                let prefix = format!("{}.{}.{}.", oct[0], oct[1], oct[2]);
                if !prefixes.contains(&prefix) {
                    prefixes.push(prefix);
                }
            }
        }

        // Configurable subnets via environment
        if let Ok(env_subnets) = std::env::var("APK_DISCOVERY_SUBNETS") {
            for sub in env_subnets.split(',') {
                let s = sub.trim();
                if !s.is_empty() {
                    let p = if s.ends_with('.') { s.to_string() } else { format!("{}.", s) };
                    if !prefixes.contains(&p) {
                        prefixes.push(p);
                    }
                }
            }
        }

        // Active Raw IP Sweep across all candidate subnets to force Layer 2 ARP resolution
        for prefix in &prefixes {
            trigger_raw_arp_sweep(prefix);
        }
        thread::sleep(Duration::from_millis(60));

        let mut candidate_ips = Vec::new();

        // From /proc/net/arp (now actively populated by the raw IP sweep)
        for (ip, _mac, _dev) in parse_arp_table() {
            if !is_ignored_ip(&ip) && !candidate_ips.contains(&ip) {
                candidate_ips.push(ip);
            }
        }

        // Sweep instrument ports across all subnets
        for prefix in &prefixes {
            let open_ips = sweep_subnet_ports(prefix, &[5025, 5555, 80, 1024, 4880]);
            for ip in open_ips {
                if !is_ignored_ip(&ip) && !candidate_ips.contains(&ip) {
                    candidate_ips.push(ip);
                }
            }
        }

        // 2. Filter out already-known devices that are currently online
        let unknown_candidates: Vec<String> = candidate_ips
            .into_iter()
            .filter(|ip| {
                !self.known_devices.values().any(|d| d.ip == *ip && d.is_online)
            })
            .collect();

        if !unknown_candidates.is_empty() {
            println!(
                "🔍 [DISCOVERY-SWEEP] Sweeping {} candidate IP(s) across {} subnet(s)...",
                unknown_candidates.len(),
                prefixes.len()
            );
        }

        // 3. Probe unknown candidates
        for ip in unknown_candidates {
            // A. Check SCPI on port 5025 or 5555
            let mut scpi_found = probe_scpi(&ip, 5025);
            let mut scpi_port = 5025;
            if scpi_found.is_none() {
                scpi_found = probe_scpi(&ip, 5555);
                scpi_port = 5555;
            }
            if let Some(scpi) = scpi_found {
                let resource = format!("TCPIP0::{}::{}::SOCKET", ip, scpi_port);
                let dev = self.reconcile_or_insert_device(scpi, &ip, scpi_port, &resource, now);
                events.push(ScannerEvent::DeviceDiscovered(dev));
                continue;
            }

            // B. Check VXI-11 on UDP 111, TCP 111, or TCP 1024
            let vxi_port_opt = check_vxi11_udp(&ip)
                .or_else(|| check_vxi11_tcp(&ip))
                .or_else(|| {
                    let addr_str = format!("{}:1024", ip);
                    if let Ok(mut addrs) = addr_str.to_socket_addrs() {
                        if let Some(socket_addr) = addrs.next() {
                            if TcpStream::connect_timeout(&socket_addr, Duration::from_millis(200)).is_ok() {
                                return Some(1024);
                            }
                        }
                    }
                    None
                });

            if let Some(vxi_port) = vxi_port_opt {
                if let Some(scpi) = probe_vxi11(&ip, vxi_port) {
                    let resource = format!("TCPIP0::{}::INSTR", ip);
                    let dev = self.reconcile_or_insert_device(scpi, &ip, 111, &resource, now);
                    events.push(ScannerEvent::DeviceDiscovered(dev));
                    continue;
                }
            }

            // C. Check HTTP LXI on port 80
            if let Some(lxi) = probe_http_lxi(&ip, 80) {
                let resource = format!("TCPIP0::{}::INSTR", ip);
                let dev = self.reconcile_or_insert_device(lxi, &ip, 80, &resource, now);
                events.push(ScannerEvent::DeviceDiscovered(dev));
            }
        }

        if !events.is_empty() {
            self.save();
        }

        events
    }
}

fn probe_device_liveness(ip: &str, port: u16, protocol: &str) -> bool {
    if protocol == "visa" {
        if port == 111 || port == 1024 {
            // Safe VXI-11 check:
            // Query UDP 111 portmapper
            if let Some(vxi_port) = check_vxi11_udp(ip) {
                let addr_str = format!("{}:{}", ip, vxi_port);
                if let Ok(mut addrs) = addr_str.to_socket_addrs() {
                    if let Some(socket_addr) = addrs.next() {
                        return TcpStream::connect_timeout(&socket_addr, Duration::from_millis(400)).is_ok();
                    }
                }
                return true;
            }
            // Query TCP 111 portmapper
            if let Some(vxi_port) = check_vxi11_tcp(ip) {
                let addr_str = format!("{}:{}", ip, vxi_port);
                if let Ok(mut addrs) = addr_str.to_socket_addrs() {
                    if let Some(socket_addr) = addrs.next() {
                        return TcpStream::connect_timeout(&socket_addr, Duration::from_millis(400)).is_ok();
                    }
                }
                return true;
            }
            // If portmappers didn't reply, check TCP 1024 directly
            let addr_str = format!("{}:1024", ip);
            if let Ok(mut addrs) = addr_str.to_socket_addrs() {
                if let Some(socket_addr) = addrs.next() {
                    return TcpStream::connect_timeout(&socket_addr, Duration::from_millis(400)).is_ok();
                }
            }
            return false;
        } else if port == 5025 || port == 5555 {
            let addr_str = format!("{}:{}", ip, port);
            let Ok(mut addrs) = addr_str.to_socket_addrs() else { return false; };
            let Some(socket_addr) = addrs.next() else { return false; };
            let Ok(mut stream) = TcpStream::connect_timeout(&socket_addr, Duration::from_millis(600)) else { return false; };
            let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
            let _ = stream.set_write_timeout(Some(Duration::from_millis(800)));
            if stream.write_all(b"*IDN?\n").is_ok() {
                let mut buf = [0u8; 256];
                if let Ok(n) = stream.read(&mut buf) {
                    return n > 0;
                }
            }
            return false;
        }
    }

    let addr_str = format!("{}:{}", ip, port);
    let Ok(mut addrs) = addr_str.to_socket_addrs() else {
        return false;
    };
    let Some(socket_addr) = addrs.next() else {
        return false;
    };
    TcpStream::connect_timeout(&socket_addr, Duration::from_millis(600)).is_ok()
}

pub fn probe_scpi(ip: &str, port: u16) -> Option<ScpiInfo> {
    let addr_str = format!("{}:{}", ip, port);
    let socket_addr = addr_str.to_socket_addrs().ok()?.next()?;
    let mut stream = TcpStream::connect_timeout(&socket_addr, Duration::from_millis(400)).ok()?;
    stream.set_read_timeout(Some(Duration::from_millis(1000))).ok()?;
    stream.set_write_timeout(Some(Duration::from_millis(1000))).ok()?;

    stream.write_all(b"*IDN?\n").ok()?;
    let mut buf = [0u8; 1024];
    let n = stream.read(&mut buf).ok()?;
    if n == 0 {
        return None;
    }
    let raw = String::from_utf8_lossy(&buf[..n]).trim().to_string();
    if raw.is_empty() {
        return None;
    }

    let parts: Vec<&str> = raw.split(',').map(|s| s.trim()).collect();
    if parts.len() >= 2 {
        let make = parts[0].to_string();
        let model = parts[1].to_string();
        let serial = parts.get(2).unwrap_or(&"").to_string();
        let firmware = parts.get(3).unwrap_or(&"").to_string();
        let family = infer_family(&model, &make);
        Some(ScpiInfo {
            make,
            model,
            serial,
            firmware,
            raw_idn: raw,
            family,
        })
    } else {
        Some(ScpiInfo {
            make: "Unknown".to_string(),
            model: raw.clone(),
            serial: "".to_string(),
            firmware: "".to_string(),
            raw_idn: raw,
            family: "Instrument".to_string(),
        })
    }
}

pub fn probe_http_lxi(ip: &str, port: u16) -> Option<ScpiInfo> {
    let addr_str = format!("{}:{}", ip, port);
    let socket_addr = addr_str.to_socket_addrs().ok()?.next()?;
    let mut stream = TcpStream::connect_timeout(&socket_addr, Duration::from_millis(400)).ok()?;
    stream.set_read_timeout(Some(Duration::from_millis(800))).ok()?;
    stream.set_write_timeout(Some(Duration::from_millis(800))).ok()?;

    let req = format!(
        "GET / HTTP/1.0\r\nHost: {}\r\nUser-Agent: apk-discovery\r\nConnection: close\r\n\r\n",
        ip
    );
    stream.write_all(req.as_bytes()).ok()?;
    let mut buf = [0u8; 2048];
    let n = stream.read(&mut buf).ok()?;
    if n == 0 {
        return None;
    }
    let resp = String::from_utf8_lossy(&buf[..n]);

    if let Some(start) = resp.find("<title>") {
        if let Some(end) = resp[start..].find("</title>") {
            let title = resp[start + 7..start + end].trim();
            let title_lower = title.to_lowercase();
            if title_lower.contains("agilent")
                || title_lower.contains("keysight")
                || title_lower.contains("e5810")
                || title_lower.contains("lxi")
                || title_lower.contains("tektronix")
            {
                let make = if title.contains("Agilent") {
                    "Agilent Technologies"
                } else if title.contains("Keysight") {
                    "Keysight Technologies"
                } else if title.contains("Tektronix") {
                    "Tektronix"
                } else {
                    "Unknown"
                };

                let model = if title.contains("E5810") {
                    "E5810"
                } else {
                    title.split_whitespace().nth(1).unwrap_or("LXI-Device")
                };

                let serial = if let Some(p1) = title.find('(') {
                    if let Some(p2) = title[p1..].find(')') {
                        title[p1 + 1..p1 + p2].trim().replace('-', "")
                    } else {
                        "".to_string()
                    }
                } else {
                    "".to_string()
                };

                return Some(ScpiInfo {
                    make: make.to_string(),
                    model: model.to_string(),
                    serial,
                    firmware: "".to_string(),
                    raw_idn: title.to_string(),
                    family: infer_family(model, make),
                });
            }
        }
    }
    None
}

fn send_rpc_record(stream: &mut TcpStream, body: &[u8]) -> Result<(), std::io::Error> {
    let len = body.len() as u32;
    let header = (0x8000_0000u32 | len).to_be_bytes();
    stream.write_all(&header)?;
    stream.write_all(body)?;
    stream.flush()?;
    Ok(())
}

fn recv_rpc_record(stream: &mut TcpStream) -> Result<Vec<u8>, std::io::Error> {
    let mut header = [0u8; 4];
    stream.read_exact(&mut header)?;
    let hdr_val = u32::from_be_bytes(header);
    let len = (hdr_val & 0x7FFF_FFFF) as usize;
    if len > 65536 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "RPC record too large",
        ));
    }
    let mut body = vec![0u8; len];
    stream.read_exact(&mut body)?;
    Ok(body)
}

pub fn check_vxi11_udp(ip: &str) -> Option<u16> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.set_read_timeout(Some(Duration::from_millis(200))).ok()?;
    socket.set_write_timeout(Some(Duration::from_millis(200))).ok()?;

    // RPC PMAPPROC_GETPORT (prog=100000, vers=2, proc=3)
    // Querying for prog=395183 (DEVICE_CORE), vers=1, prot=6 (IPPROTO_TCP)
    let mut req = Vec::with_capacity(56);
    req.extend_from_slice(&0x12345678u32.to_be_bytes()); // XID
    req.extend_from_slice(&0u32.to_be_bytes());          // CALL
    req.extend_from_slice(&2u32.to_be_bytes());          // RPC vers 2
    req.extend_from_slice(&100000u32.to_be_bytes());     // PMAPPROG
    req.extend_from_slice(&2u32.to_be_bytes());          // PMAPVERS
    req.extend_from_slice(&3u32.to_be_bytes());          // PMAPPROC_GETPORT
    req.extend_from_slice(&0u32.to_be_bytes());          // auth null
    req.extend_from_slice(&0u32.to_be_bytes());
    req.extend_from_slice(&0u32.to_be_bytes());          // verf null
    req.extend_from_slice(&0u32.to_be_bytes());
    req.extend_from_slice(&395183u32.to_be_bytes());     // DEVICE_CORE
    req.extend_from_slice(&1u32.to_be_bytes());          // vers 1
    req.extend_from_slice(&6u32.to_be_bytes());          // IPPROTO_TCP
    req.extend_from_slice(&0u32.to_be_bytes());          // port 0

    let target = format!("{}:111", ip);
    socket.send_to(&req, &target).ok()?;

    let mut buf = [0u8; 512];
    let (len, _) = socket.recv_from(&mut buf).ok()?;
    if len >= 28 {
        let port = u32::from_be_bytes([buf[len - 4], buf[len - 3], buf[len - 2], buf[len - 1]]);
        if port > 0 && port < 65536 {
            return Some(port as u16);
        }
    }
    None
}

pub fn check_vxi11_tcp(ip: &str) -> Option<u16> {
    let addr_str = format!("{}:111", ip);
    let socket_addr = addr_str.to_socket_addrs().ok()?.next()?;
    let mut stream = TcpStream::connect_timeout(&socket_addr, Duration::from_millis(300)).ok()?;
    stream.set_read_timeout(Some(Duration::from_millis(500))).ok()?;
    stream.set_write_timeout(Some(Duration::from_millis(500))).ok()?;

    let mut req = Vec::with_capacity(56);
    req.extend_from_slice(&0x12345678u32.to_be_bytes()); // XID
    req.extend_from_slice(&0u32.to_be_bytes());          // CALL
    req.extend_from_slice(&2u32.to_be_bytes());          // RPC vers 2
    req.extend_from_slice(&100000u32.to_be_bytes());     // PMAPPROG
    req.extend_from_slice(&2u32.to_be_bytes());          // PMAPVERS
    req.extend_from_slice(&3u32.to_be_bytes());          // PMAPPROC_GETPORT
    req.extend_from_slice(&0u32.to_be_bytes());          // auth null
    req.extend_from_slice(&0u32.to_be_bytes());
    req.extend_from_slice(&0u32.to_be_bytes());          // verf null
    req.extend_from_slice(&0u32.to_be_bytes());
    req.extend_from_slice(&395183u32.to_be_bytes());     // DEVICE_CORE
    req.extend_from_slice(&1u32.to_be_bytes());          // vers 1
    req.extend_from_slice(&6u32.to_be_bytes());          // IPPROTO_TCP
    req.extend_from_slice(&0u32.to_be_bytes());          // port 0

    send_rpc_record(&mut stream, &req).ok()?;
    let resp = recv_rpc_record(&mut stream).ok()?;
    if resp.len() >= 28 {
        let port = u32::from_be_bytes([resp[resp.len() - 4], resp[resp.len() - 3], resp[resp.len() - 2], resp[resp.len() - 1]]);
        if port > 0 && port < 65536 {
            return Some(port as u16);
        }
    }
    None
}

/// Triggers active Layer 2 ARP resolution across a /24 subnet prefix
/// by sending non-blocking UDP discard probes to 1..254.
pub fn trigger_raw_arp_sweep(prefix: &str) {
    if let Ok(socket) = UdpSocket::bind("0.0.0.0:0") {
        let _ = socket.set_nonblocking(true);
        let dummy = [0u8; 1];
        for i in 1..255 {
            let target = format!("{}{}:9", prefix, i);
            let _ = socket.send_to(&dummy, &target);
        }
    }
}

pub fn probe_vxi11(ip: &str, port: u16) -> Option<ScpiInfo> {
    let addr_str = format!("{}:{}", ip, port);
    let socket_addr = addr_str.to_socket_addrs().ok()?.next()?;
    let mut stream = TcpStream::connect_timeout(&socket_addr, Duration::from_millis(800)).ok()?;
    stream.set_read_timeout(Some(Duration::from_millis(1500))).ok()?;
    stream.set_write_timeout(Some(Duration::from_millis(1500))).ok()?;

    // 1. CREATE_LINK ("inst0", proc 10)
    let mut create_req = Vec::new();
    create_req.extend_from_slice(&1u32.to_be_bytes()); // XID = 1
    create_req.extend_from_slice(&0u32.to_be_bytes()); // CALL
    create_req.extend_from_slice(&2u32.to_be_bytes()); // RPC vers 2
    create_req.extend_from_slice(&395183u32.to_be_bytes()); // DEVICE_CORE
    create_req.extend_from_slice(&1u32.to_be_bytes()); // vers 1
    create_req.extend_from_slice(&10u32.to_be_bytes()); // proc 10: CREATE_LINK
    create_req.extend_from_slice(&0u32.to_be_bytes()); // auth null
    create_req.extend_from_slice(&0u32.to_be_bytes());
    create_req.extend_from_slice(&0u32.to_be_bytes()); // verf null
    create_req.extend_from_slice(&0u32.to_be_bytes());
    // Args: clientId = 0, lockDevice = 0, lock_timeout = 2000, device = "inst0" (padded to 8 bytes)
    create_req.extend_from_slice(&0i32.to_be_bytes());
    create_req.extend_from_slice(&0u32.to_be_bytes());
    create_req.extend_from_slice(&2000u32.to_be_bytes());
    create_req.extend_from_slice(&5u32.to_be_bytes());
    create_req.extend_from_slice(b"inst0\0\0\0");

    send_rpc_record(&mut stream, &create_req).ok()?;
    let resp = recv_rpc_record(&mut stream).ok()?;
    if resp.len() < 28 {
        return None;
    }
    let verf_len = u32::from_be_bytes([resp[16], resp[17], resp[18], resp[19]]) as usize;
    let base = 20 + ((verf_len + 3) / 4) * 4;
    if resp.len() < base + 12 {
        return None;
    }
    let accept_stat = u32::from_be_bytes([resp[base], resp[base + 1], resp[base + 2], resp[base + 3]]);
    let err = i32::from_be_bytes([resp[base + 4], resp[base + 5], resp[base + 6], resp[base + 7]]);
    if accept_stat != 0 || err != 0 {
        return None;
    }
    let link_id = i32::from_be_bytes([resp[base + 8], resp[base + 9], resp[base + 10], resp[base + 11]]);

    let destroy_link = |stream: &mut TcpStream, link: i32| {
        let mut req = Vec::new();
        req.extend_from_slice(&4u32.to_be_bytes());
        req.extend_from_slice(&0u32.to_be_bytes());
        req.extend_from_slice(&2u32.to_be_bytes());
        req.extend_from_slice(&395183u32.to_be_bytes());
        req.extend_from_slice(&1u32.to_be_bytes());
        req.extend_from_slice(&23u32.to_be_bytes()); // proc 23: DESTROY_LINK
        req.extend_from_slice(&0u32.to_be_bytes());
        req.extend_from_slice(&0u32.to_be_bytes());
        req.extend_from_slice(&0u32.to_be_bytes());
        req.extend_from_slice(&0u32.to_be_bytes());
        req.extend_from_slice(&link.to_be_bytes());
        let _ = send_rpc_record(stream, &req);
    };

    // 2. DEVICE_WRITE (proc 11, *IDN?\n)
    let mut write_req = Vec::new();
    write_req.extend_from_slice(&2u32.to_be_bytes());
    write_req.extend_from_slice(&0u32.to_be_bytes());
    write_req.extend_from_slice(&2u32.to_be_bytes());
    write_req.extend_from_slice(&395183u32.to_be_bytes());
    write_req.extend_from_slice(&1u32.to_be_bytes());
    write_req.extend_from_slice(&11u32.to_be_bytes()); // proc 11: DEVICE_WRITE
    write_req.extend_from_slice(&0u32.to_be_bytes());
    write_req.extend_from_slice(&0u32.to_be_bytes());
    write_req.extend_from_slice(&0u32.to_be_bytes());
    write_req.extend_from_slice(&0u32.to_be_bytes());
    write_req.extend_from_slice(&link_id.to_be_bytes());
    write_req.extend_from_slice(&2000u32.to_be_bytes()); // io_timeout
    write_req.extend_from_slice(&2000u32.to_be_bytes()); // lock_timeout
    write_req.extend_from_slice(&8u32.to_be_bytes());    // flags = 8 (END)
    write_req.extend_from_slice(&6u32.to_be_bytes());    // data len = 6
    write_req.extend_from_slice(b"*IDN?\n\0\0");

    if send_rpc_record(&mut stream, &write_req).is_err() {
        destroy_link(&mut stream, link_id);
        return None;
    }
    let _ = recv_rpc_record(&mut stream); // Acknowledge write

    // 3. DEVICE_READ (proc 12)
    let mut read_req = Vec::new();
    read_req.extend_from_slice(&3u32.to_be_bytes());
    read_req.extend_from_slice(&0u32.to_be_bytes());
    read_req.extend_from_slice(&2u32.to_be_bytes());
    read_req.extend_from_slice(&395183u32.to_be_bytes());
    read_req.extend_from_slice(&1u32.to_be_bytes());
    read_req.extend_from_slice(&12u32.to_be_bytes()); // proc 12: DEVICE_READ
    read_req.extend_from_slice(&0u32.to_be_bytes());
    read_req.extend_from_slice(&0u32.to_be_bytes());
    read_req.extend_from_slice(&0u32.to_be_bytes());
    read_req.extend_from_slice(&0u32.to_be_bytes());
    read_req.extend_from_slice(&link_id.to_be_bytes());
    read_req.extend_from_slice(&1024u32.to_be_bytes()); // requestSize
    read_req.extend_from_slice(&2000u32.to_be_bytes()); // io_timeout
    read_req.extend_from_slice(&2000u32.to_be_bytes()); // lock_timeout
    read_req.extend_from_slice(&0u32.to_be_bytes());    // flags
    read_req.extend_from_slice(&10u32.to_be_bytes());   // termChar = '\n'

    if send_rpc_record(&mut stream, &read_req).is_err() {
        destroy_link(&mut stream, link_id);
        return None;
    }

    let read_resp = recv_rpc_record(&mut stream).ok()?;
    destroy_link(&mut stream, link_id);

    if read_resp.len() < 28 {
        return None;
    }
    let verf_len = u32::from_be_bytes([read_resp[16], read_resp[17], read_resp[18], read_resp[19]]) as usize;
    let base = 20 + ((verf_len + 3) / 4) * 4;
    if read_resp.len() < base + 16 {
        return None;
    }
    let accept_stat = u32::from_be_bytes([read_resp[base], read_resp[base + 1], read_resp[base + 2], read_resp[base + 3]]);
    let err = i32::from_be_bytes([read_resp[base + 4], read_resp[base + 5], read_resp[base + 6], read_resp[base + 7]]);
    if accept_stat != 0 || err != 0 {
        return None;
    }
    let data_len = u32::from_be_bytes([read_resp[base + 12], read_resp[base + 13], read_resp[base + 14], read_resp[base + 15]]) as usize;
    let data_start = base + 16;
    if read_resp.len() < data_start + data_len {
        return None;
    }

    let raw = String::from_utf8_lossy(&read_resp[data_start..data_start + data_len]).trim().to_string();
    if raw.is_empty() {
        return None;
    }

    let parts: Vec<&str> = raw.split(',').map(|s| s.trim()).collect();
    if parts.len() >= 2 {
        let make = parts[0].to_string();
        let model = parts[1].to_string();
        let serial = parts.get(2).unwrap_or(&"").to_string();
        let firmware = parts.get(3).unwrap_or(&"").to_string();
        let family = infer_family(&model, &make);
        Some(ScpiInfo {
            make,
            model,
            serial,
            firmware,
            raw_idn: raw,
            family,
        })
    } else {
        Some(ScpiInfo {
            make: "Unknown".to_string(),
            model: raw.clone(),
            serial: "".to_string(),
            firmware: "".to_string(),
            raw_idn: raw,
            family: "Instrument".to_string(),
        })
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

fn sweep_subnet_ports(prefix: &str, ports: &[u16]) -> Vec<String> {
    let mut handles = Vec::new();
    let responsive = Arc::new(Mutex::new(Vec::new()));

    // Chunk 1..254 into 20 worker threads
    let ips: Vec<String> = (1..255).map(|i| format!("{}{}", prefix, i)).collect();
    let chunk_size = (ips.len() + 19) / 20;

    for chunk in ips.chunks(chunk_size) {
        let chunk = chunk.to_vec();
        let responsive = Arc::clone(&responsive);
        let ports = ports.to_vec();

        let handle = thread::spawn(move || {
            for ip in chunk {
                // 1. Check UDP portmapper on port 111 (fast single packet)
                if check_vxi11_udp(&ip).is_some() {
                    let mut res = responsive.lock().unwrap();
                    if !res.contains(&ip) {
                        res.push(ip.clone());
                    }
                    continue;
                }

                // 2. Check TCP portmapper on port 111
                if check_vxi11_tcp(&ip).is_some() {
                    let mut res = responsive.lock().unwrap();
                    if !res.contains(&ip) {
                        res.push(ip.clone());
                    }
                    continue;
                }

                // 3. Check specified TCP ports
                for &port in &ports {
                    let addr_str = format!("{}:{}", ip, port);
                    if let Ok(mut addrs) = addr_str.to_socket_addrs() {
                        if let Some(socket_addr) = addrs.next() {
                            if TcpStream::connect_timeout(&socket_addr, Duration::from_millis(250)).is_ok() {
                                let mut res = responsive.lock().unwrap();
                                if !res.contains(&ip) {
                                    res.push(ip.clone());
                                }
                                break;
                            }
                        }
                    }
                }
            }
        });
        handles.push(handle);
    }

    for h in handles {
        let _ = h.join();
    }

    let res = responsive.lock().unwrap().clone();
    res
}

/// Spawns the continuous circling discovery loop.
pub fn start_circling_loop(
    tx: Sender<DiscoveryMsg>,
    interval_secs: u64,
    state: Arc<Mutex<crate::state::DiscoveryState>>,
    trigger_rx: Receiver<()>,
) {
    thread::Builder::new()
        .name("discovery-circler".to_string())
        .spawn(move || {
            let mut scanner = Scanner::new();
            println!(
                "🔄 [DISCOVERY-CIRCLER] Circling loop started! Interval: {}s",
                interval_secs
            );

            // Populate initial state from loaded cache
            {
                let mut st = state.lock().unwrap();
                st.devices = scanner.known_devices.clone();
            }

            loop {
                let start = Instant::now();

                {
                    let mut st = state.lock().unwrap();
                    st.sweep_in_progress = true;
                }

                // Phase 1: Verify previously discovered devices
                let verify_events = scanner.check_known_devices();
                for ev in verify_events {
                    let _ = tx.send(DiscoveryMsg::Scanner(ev));
                }

                // Phase 2: Sweep & scan unknown devices
                let scan_events = scanner.scan_unknown();
                for ev in scan_events {
                    let _ = tx.send(DiscoveryMsg::Scanner(ev));
                }

                let now = now_secs();
                {
                    let mut st = state.lock().unwrap();
                    st.devices = scanner.known_devices.clone();
                    st.sweep_in_progress = false;
                    st.last_sweep_at = Some(now);
                    st.sweep_count += 1;
                    st.update_network_info();
                }

                let elapsed = start.elapsed();
                let sleep_duration = if elapsed < Duration::from_secs(interval_secs) {
                    Duration::from_secs(interval_secs) - elapsed
                } else {
                    Duration::from_secs(1)
                };

                // Wait for interval OR immediate trigger from HTTP POST /api/scan
                let _ = trigger_rx.recv_timeout(sleep_duration);
            }
        })
        .expect("spawn discovery-circler");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_infer_family() {
        assert_eq!(infer_family("33220A", "Agilent"), "Generator");
        assert_eq!(infer_family("33250A", "Agilent"), "Generator");
        assert_eq!(infer_family("E5810", "Agilent"), "Gateway");
        assert_eq!(infer_family("34401A", "HP"), "Multimeter");
        assert_eq!(infer_family("DSO-X 2002A", "Keysight"), "Scope");
        assert_eq!(infer_family("E3631A", "Agilent"), "PowerSupply");
        assert_eq!(infer_family("N9340B", "Agilent"), "Spectrum");
        assert_eq!(infer_family("N9340B", "Keysight Technologies"), "Spectrum");
    }

    #[test]
    fn test_reconcile_relocated_device() {
        let mut scanner = Scanner {
            known_devices: HashMap::new(),
            storage_path: PathBuf::from("/tmp/test_storage.json"),
        };
        // Seed historical device with old IP
        let dev = DiscoveredDevice {
            id: "n9340b-cn09004321".to_string(),
            ip: "192.168.1.188".to_string(),
            port: 111,
            protocol: "visa".to_string(),
            family: "Spectrum".to_string(),
            make: "Agilent".to_string(),
            model: "N9340B".to_string(),
            serial: "CN09004321".to_string(),
            firmware: "A.02.05".to_string(),
            raw_idn: "Agilent,N9340B,CN09004321,A.02.05".to_string(),
            resource: "TCPIP0::192.168.1.188::INSTR".to_string(),
            status: "offline".to_string(),
            is_online: false,
            first_seen: 100,
            last_seen: 100,
        };
        scanner.known_devices.insert(dev.id.clone(), dev);

        // Simulate discovery of this device on a new IP (e.g. 44.44.44.66)
        let scpi = ScpiInfo {
            make: "Agilent".to_string(),
            model: "N9340B".to_string(),
            serial: "CN09004321".to_string(),
            firmware: "A.02.05".to_string(),
            raw_idn: "Agilent,N9340B,CN09004321,A.02.05".to_string(),
            family: "Spectrum".to_string(),
        };
        let updated = scanner.reconcile_or_insert_device(
            scpi,
            "44.44.44.66",
            111,
            "TCPIP0::44.44.44.66::INSTR",
            200,
        );

        assert_eq!(updated.ip, "44.44.44.66");
        assert_eq!(updated.resource, "TCPIP0::44.44.44.66::INSTR");
        assert!(updated.is_online);
        assert_eq!(updated.status, "identified");
        assert_eq!(updated.last_seen, 200);
        // Ensure known_devices was updated in place
        assert_eq!(scanner.known_devices.len(), 1);
        let in_map = scanner.known_devices.get("n9340b-cn09004321").unwrap();
        assert_eq!(in_map.ip, "44.44.44.66");
        assert!(in_map.is_online);
    }
}

