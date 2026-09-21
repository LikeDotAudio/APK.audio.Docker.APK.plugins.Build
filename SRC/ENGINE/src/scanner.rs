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
use std::net::{TcpStream, ToSocketAddrs};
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
                dev.last_seen = now;
                println!(
                    "🔄 [DISCOVERY-CIRCLING] Known device verified ONLINE: {} {} ({}) at {}:{}",
                    dev.make, dev.model, dev.serial, dev.ip, dev.port
                );
                events.push(ScannerEvent::DeviceVerified(dev.clone()));
            } else if dev.is_online {
                dev.is_online = false;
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

    /// Phase 2: Full scan on things it does not know
    pub fn scan_unknown(&mut self) -> Vec<ScannerEvent> {
        let mut events = Vec::new();
        let now = now_secs();

        // 1. Gather candidate IPs from ARP table and local subnet
        let mut candidate_ips = Vec::new();

        // From /proc/net/arp
        for (ip, _mac, _dev) in parse_arp_table() {
            if !is_ignored_ip(&ip) && !candidate_ips.contains(&ip) {
                candidate_ips.push(ip);
            }
        }

        // Subnet sweep: detect local subnet prefix from host interfaces
        for host_ip in list_host_ips() {
            let octets = host_ip.octets();
            let prefix = format!("{}.{}.{}.", octets[0], octets[1], octets[2]);

            // Quick multi-threaded sweep of local /24 subnet for open instrument ports
            // Note: Port 111 (RPC portmapper) must NOT be probed with bare TCP connects
            // as it exhausts link state on E5810 gateways.
            let open_ips = sweep_subnet_ports(&prefix, &[5025, 80]);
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
                "🔍 [DISCOVERY-SWEEP] Sweeping {} unknown candidate IP(s)...",
                unknown_candidates.len()
            );
        }

        // 3. Probe unknown candidates
        for ip in unknown_candidates {
            // A. Check SCPI on port 5025
            if let Some(scpi) = probe_scpi(&ip, 5025) {
                let id = format!(
                    "{}-{}",
                    scpi.model.to_lowercase().replace(' ', "-"),
                    scpi.serial.to_lowercase().replace(' ', "-")
                );
                let resource = format!("TCPIP0::{}::5025::SOCKET", ip);

                let dev = DiscoveredDevice {
                    id: id.clone(),
                    ip: ip.clone(),
                    port: 5025,
                    protocol: "visa".to_string(),
                    family: scpi.family,
                    make: scpi.make,
                    model: scpi.model,
                    serial: scpi.serial,
                    firmware: scpi.firmware,
                    raw_idn: scpi.raw_idn,
                    resource,
                    status: "identified".to_string(),
                    is_online: true,
                    first_seen: now,
                    last_seen: now,
                };

                println!(
                    "🎯 [DISCOVERY-SCAN] NEW EQUIPMENT DISCOVERED (SCPI): {} {} (Serial: {}) at {}:5025",
                    dev.make, dev.model, dev.serial, dev.ip
                );

                self.known_devices.insert(id, dev.clone());
                events.push(ScannerEvent::DeviceDiscovered(dev));
                continue;
            }

            // B. Check VXI-11 / HTTP LXI on port 111 or 80
            if let Some(lxi) = probe_http_lxi(&ip, 80) {
                let id = format!(
                    "{}-{}",
                    lxi.model.to_lowercase().replace(' ', "-"),
                    lxi.serial.to_lowercase().replace(' ', "-")
                );
                let resource = format!("TCPIP0::{}::INSTR", ip);

                let dev = DiscoveredDevice {
                    id: id.clone(),
                    ip: ip.clone(),
                    port: 80,
                    protocol: "visa".to_string(),
                    family: lxi.family,
                    make: lxi.make,
                    model: lxi.model,
                    serial: lxi.serial,
                    firmware: lxi.firmware,
                    raw_idn: lxi.raw_idn,
                    resource,
                    status: "identified".to_string(),
                    is_online: true,
                    first_seen: now,
                    last_seen: now,
                };

                println!(
                    "🎯 [DISCOVERY-SCAN] NEW EQUIPMENT DISCOVERED (LXI): {} {} (Serial: {}) at {}:80",
                    dev.make, dev.model, dev.serial, dev.ip
                );

                self.known_devices.insert(id, dev.clone());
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
    let addr_str = format!("{}:{}", ip, port);
    let Ok(mut addrs) = addr_str.to_socket_addrs() else {
        return false;
    };
    let Some(socket_addr) = addrs.next() else {
        return false;
    };

    let Ok(mut stream) = TcpStream::connect_timeout(&socket_addr, Duration::from_millis(600)) else {
        return false;
    };

    if port == 5025 || protocol == "visa" {
        let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(800)));
        if stream.write_all(b"*IDN?\n").is_ok() {
            let mut buf = [0u8; 256];
            if let Ok(n) = stream.read(&mut buf) {
                return n > 0;
            }
        }
    }

    true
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
                for &port in &ports {
                    let addr_str = format!("{}:{}", ip, port);
                    if let Ok(mut addrs) = addr_str.to_socket_addrs() {
                        if let Some(socket_addr) = addrs.next() {
                            if TcpStream::connect_timeout(&socket_addr, Duration::from_millis(120)).is_ok() {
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
    }
}

