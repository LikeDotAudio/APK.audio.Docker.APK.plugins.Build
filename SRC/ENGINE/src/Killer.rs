// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `Killer` — Merciless liveness sentinel, death reaper, and container executioner.
//!
//! Watches continuously for device failures, offline transitions, and protocol silence.
//! When a device dies or is powered off:
//! 1. Probes confirm the device has stopped answering (TCP connect refused/timeout, ICMP failure).
//! 2. Declares the death immediately — zero hesitation, zero multi-minute grace periods.
//! 3. Mercilessly unspins and blows up its Docker container (SIGKILL + force-remove).
//! 4. Shuts off any matching host processes (`pkill -9`).
//! 5. Erases all retained presence topics from the MQTT broker.
//! 6. Emits lifecycle notifications and updates discovery status telemetry.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::launcher::{Docker, Launcher};
use crate::reporter::Reporter;
use crate::state::{iso_now, now_secs, DeathRecord, DiscoveryState};

/// Maps protocol / plugin tokens to their associated Docker container names
/// and host process binary patterns.
pub fn container_name_for_service(service: &str) -> String {
    format!("Plugin-{}", service.to_uppercase().replace('-', "_"))
}

/// Known process binary names associated with plugins.
pub fn process_patterns_for_service(service: &str) -> Vec<String> {
    let s = service.to_lowercase();
    vec![
        format!("apk-{}", s),
        format!("{}-agent", s),
        format!("apkaudio-{}", s),
        format!("Plugin-{}", s.to_uppercase()),
    ]
}

/// Active liveness probe for a host IP, port, and protocol.
///
/// Returns `true` if the target is still alive and answering, `false` if dead.
pub fn probe_host_liveness(ip: &str, port: Option<u16>, protocol: &str) -> bool {
    let clean_ip = ip.trim();
    if clean_ip.is_empty() || clean_ip == "0.0.0.0" || crate::net_utils::is_ignored_ip(clean_ip) {
        return false;
    }

    // Special check for VXI-11 VISA instruments
    if protocol == "visa" || protocol == "scpi" {
        if crate::scanner::check_vxi11_udp(clean_ip).is_some() {
            return true;
        }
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

    // 3. Fallback ICMP ping probe (1 packet, 1 second deadline)
    if let Ok(output) = Command::new("ping")
        .args(["-c", "1", "-W", "1", clean_ip])
        .output()
    {
        if output.status.success() {
            return true;
        }
    }

    // All probes failed: target is confirmed DEAD
    false
}

/// Blow up a Docker container mercilessly (SIGKILL + force-remove).
pub fn blow_up_docker_container(docker: &dyn Docker, container_name: &str) -> bool {
    println!(
        "💥 [KILLER] Mercilessly blowing up Docker container '{}' (SIGKILL + force-remove)...",
        container_name
    );
    docker.execute(container_name)
}

/// Shut off matching host processes with SIGKILL (pkill -9).
pub fn shut_off_host_processes(service_name: &str) -> bool {
    let patterns = process_patterns_for_service(service_name);
    let mut terminated = false;

    for pat in &patterns {
        let res = Command::new("pkill")
            .args(["-9", "-f", pat])
            .output();
        if let Ok(out) = res {
            if out.status.success() {
                println!("🛑 [KILLER] Shut off host process matching '{}'", pat);
                terminated = true;
            }
        }
    }
    terminated
}

/// The Killer sentinel.
pub struct Killer {
    pub state: Arc<Mutex<DiscoveryState>>,
    pub reporter: Arc<Reporter>,
    pub launcher: Arc<Mutex<Launcher>>,
    pub docker: Arc<dyn Docker>,
    pub check_interval: Duration,
}

impl Killer {
    pub fn new(
        state: Arc<Mutex<DiscoveryState>>,
        reporter: Arc<Reporter>,
        launcher: Arc<Mutex<Launcher>>,
        docker: Arc<dyn Docker>,
        check_interval_secs: u64,
    ) -> Self {
        Self {
            state,
            reporter,
            launcher,
            docker,
            check_interval: Duration::from_secs(check_interval_secs.max(1)),
        }
    }

    /// Single patrol pass: actively monitors all known devices, mDNS services,
    /// PTP clocks, and SAP streams for failure or death.
    ///
    /// When anything dies:
    /// - Declares death immediately.
    /// - Erases MQTT presence topics.
    /// - Unspins and blows up its Docker container (SIGKILL + force-remove).
    /// - Shuts off the host process.
    /// - Publishes death and lifecycle telemetry.
    pub fn patrol(&self) -> Vec<DeathRecord> {
        let now = now_secs();
        let mut confirmed_deaths: Vec<DeathRecord> = Vec::new();

        // ── 1. Check actively probed devices (VISA, SCPI, LXI) ──────────────
        let devices_snapshot: Vec<(String, String, u16, String, String, String, String, u64, u64, bool)> = {
            let st = self.state.lock().unwrap();
            st.devices
                .values()
                .map(|d| (
                    d.id.clone(),
                    d.ip.clone(),
                    d.port,
                    d.protocol.clone(),
                    d.family.clone(),
                    d.make.clone(),
                    d.model.clone(),
                    d.first_seen,
                    d.last_seen,
                    d.is_online,
                ))
                .collect()
        };

        for (id, ip, port, protocol, family, make, model, first_seen, last_seen, was_online) in devices_snapshot {
            let is_alive = probe_host_liveness(&ip, Some(port), &protocol);

            if !is_alive {
                // Device failed liveness check!
                println!(
                    "💀 [KILLER] Device {} {} [{}:{}] is DEAD / unresponsive!",
                    make, model, ip, port
                );

                let silent = now.saturating_sub(last_seen);
                let mut topics = vec![
                    format!("APK.audio/Discovery/{}/{}", protocol, id),
                    format!("APK.audio/Discovery/{}/{}:{}", protocol, protocol, id),
                ];
                if protocol == "visa" && !model.is_empty() {
                    let base = format!(
                        "APK.audio/System/Protocols/visa/Device/{}/{}",
                        family, model
                    );
                    for leaf in ["resource", "raw_idn", "connected", "status"] {
                        topics.push(format!("{base}/{leaf}"));
                    }
                }

                let death_record = DeathRecord {
                    id: id.clone(),
                    kind: "device".to_string(),
                    protocol: protocol.clone(),
                    label: format!("{} {}", make, model).trim().to_string(),
                    ip: ip.clone(),
                    first_seen,
                    last_seen,
                    died_at: now,
                    iso_died: iso_now(),
                    silent_secs: silent,
                    reason: format!("liveness probe failed at {}:{}; device powered off or unreachable", ip, port),
                    topics,
                    orphaned_service: None,
                };

                // Erase from live state
                {
                    let mut st = self.state.lock().unwrap();
                    st.devices.remove(&id);
                    st.deaths_total += 1;
                    st.deaths.insert(0, death_record.clone());
                    if st.deaths.len() > 100 {
                        st.deaths.truncate(100);
                    }
                    st.add_event(
                        "death",
                        &protocol,
                        &format!("DEVICE DIED: {} {} [{}:{}] — container unspinning", make, model, ip, port),
                        serde_json::json!({
                            "action": "death",
                            "deviceId": id,
                            "ip": ip,
                            "port": port,
                        }),
                    );
                }

                // Erase retained topics immediately
                self.reporter.report_death(&death_record);

                // Unspin container & shut off process if no other live device uses this protocol
                let other_devices_live = {
                    let st = self.state.lock().unwrap();
                    st.devices.values().any(|d| d.protocol == protocol && d.is_online)
                };

                if !other_devices_live {
                    self.execute_death_for_service(&protocol, &format!("all {} devices are dead", protocol));
                }

                confirmed_deaths.push(death_record);
            } else if !was_online {
                // Device revived
                let mut st = self.state.lock().unwrap();
                if let Some(dev) = st.devices.get_mut(&id) {
                    dev.is_online = true;
                    dev.last_seen = now;
                }
            }
        }

        // ── 2. Check mDNS services ──────────────────────────────────────────
        let mdns_snapshot: Vec<(String, String, String, String, String, u64, u64)> = {
            let st = self.state.lock().unwrap();
            st.mdns_services
                .iter()
                .map(|(k, e)| (
                    k.clone(),
                    e.service_type.clone(),
                    e.plugin_token.clone(),
                    e.device_name.clone(),
                    e.source_ip.clone(),
                    e.first_seen,
                    e.last_seen,
                ))
                .collect()
        };

        for (key, service_type, plugin_token, device_name, source_ip, first_seen, last_seen) in mdns_snapshot {
            let is_alive = probe_host_liveness(&source_ip, None, &plugin_token);

            if !is_alive {
                println!(
                    "💀 [KILLER] mDNS service '{}' ({}) at {} is DEAD!",
                    device_name, service_type, source_ip
                );

                let silent = now.saturating_sub(last_seen);
                let death_record = DeathRecord {
                    id: key.clone(),
                    kind: "mdns".to_string(),
                    protocol: plugin_token.clone(),
                    label: format!("{} ({})", device_name, service_type),
                    ip: source_ip.clone(),
                    first_seen,
                    last_seen,
                    died_at: now,
                    iso_died: iso_now(),
                    silent_secs: silent,
                    reason: format!("host {} unreachable; mDNS service died", source_ip),
                    topics: vec![format!("APK.audio/Discovery/{}/{}", plugin_token, device_name)],
                    orphaned_service: None,
                };

                {
                    let mut st = self.state.lock().unwrap();
                    st.mdns_services.remove(&key);
                    st.deaths_total += 1;
                    st.deaths.insert(0, death_record.clone());
                    if st.deaths.len() > 100 {
                        st.deaths.truncate(100);
                    }
                    st.add_event(
                        "death",
                        &plugin_token,
                        &format!("mDNS DIED: {} [{}] — unspinning container", device_name, source_ip),
                        serde_json::json!({
                            "action": "death",
                            "service": service_type,
                            "ip": source_ip,
                        }),
                    );
                }

                self.reporter.report_death(&death_record);

                // Check if any remaining live mDNS service uses this plugin token
                let remaining_live = {
                    let st = self.state.lock().unwrap();
                    st.mdns_services.values().any(|e| e.plugin_token == plugin_token)
                };

                if !remaining_live {
                    self.execute_death_for_service(&plugin_token, &format!("mDNS source for {} died", plugin_token));
                }

                confirmed_deaths.push(death_record);
            }
        }

        // ── 3. Check PTP Clocks ─────────────────────────────────────────────
        let ptp_snapshot: Vec<(String, String, u8, String, u16, u64, u64)> = {
            let st = self.state.lock().unwrap();
            st.ptp_clocks
                .iter()
                .map(|(k, e)| (
                    k.clone(),
                    e.clock_identity.clone(),
                    e.domain,
                    e.source_ip.clone(),
                    e.port,
                    e.first_seen,
                    e.last_seen,
                ))
                .collect()
        };

        for (key, clock_id, domain, source_ip, port, first_seen, last_seen) in ptp_snapshot {
            let is_alive = probe_host_liveness(&source_ip, Some(port), "ptp")
                && (now.saturating_sub(last_seen) <= 15);

            if !is_alive {
                println!(
                    "💀 [KILLER] PTP clock {} from {} is DEAD / silent!",
                    clock_id, source_ip
                );

                let silent = now.saturating_sub(last_seen);
                let death_record = DeathRecord {
                    id: key.clone(),
                    kind: "ptp".to_string(),
                    protocol: "ptp".to_string(),
                    label: format!("clock {} (domain {})", clock_id, domain),
                    ip: source_ip.clone(),
                    first_seen,
                    last_seen,
                    died_at: now,
                    iso_died: iso_now(),
                    silent_secs: silent,
                    reason: format!("PTP clock {} at {} silent / unreachable", clock_id, source_ip),
                    topics: vec![format!("APK.audio/Discovery/ptp/ptp:{}", clock_id)],
                    orphaned_service: None,
                };

                {
                    let mut st = self.state.lock().unwrap();
                    st.ptp_clocks.remove(&key);
                    st.deaths_total += 1;
                    st.deaths.insert(0, death_record.clone());
                    if st.deaths.len() > 100 {
                        st.deaths.truncate(100);
                    }
                }

                self.reporter.report_death(&death_record);

                let no_ptp_left = {
                    let st = self.state.lock().unwrap();
                    st.ptp_clocks.is_empty()
                };
                if no_ptp_left {
                    self.execute_death_for_service("ptp", "all PTP clocks died");
                }

                confirmed_deaths.push(death_record);
            }
        }

        // ── 4. Check SAP Sessions ───────────────────────────────────────────
        let sap_snapshot: Vec<(String, String, String, u64, u64)> = {
            let st = self.state.lock().unwrap();
            st.sap_sessions
                .iter()
                .map(|(k, e)| (
                    k.clone(),
                    e.session_name.clone(),
                    e.source_ip.clone(),
                    e.first_seen,
                    e.last_seen,
                ))
                .collect()
        };

        for (key, session_name, source_ip, first_seen, last_seen) in sap_snapshot {
            let is_alive = probe_host_liveness(&source_ip, Some(9875), "sap")
                && (now.saturating_sub(last_seen) <= 45);

            if !is_alive {
                println!(
                    "💀 [KILLER] SAP session '{}' from {} is DEAD / silent!",
                    session_name, source_ip
                );

                let silent = now.saturating_sub(last_seen);
                let death_record = DeathRecord {
                    id: key.clone(),
                    kind: "sap".to_string(),
                    protocol: "sap".to_string(),
                    label: format!("session '{}'", session_name),
                    ip: source_ip.clone(),
                    first_seen,
                    last_seen,
                    died_at: now,
                    iso_died: iso_now(),
                    silent_secs: silent,
                    reason: format!("SAP session '{}' at {} silent / unreachable", session_name, source_ip),
                    topics: vec![format!("APK.audio/Discovery/sap/sap:{}", source_ip)],
                    orphaned_service: None,
                };

                {
                    let mut st = self.state.lock().unwrap();
                    st.sap_sessions.remove(&key);
                    st.deaths_total += 1;
                    st.deaths.insert(0, death_record.clone());
                    if st.deaths.len() > 100 {
                        st.deaths.truncate(100);
                    }
                }

                self.reporter.report_death(&death_record);

                let no_sap_left = {
                    let st = self.state.lock().unwrap();
                    st.sap_sessions.is_empty()
                };
                if no_sap_left {
                    self.execute_death_for_service("sap", "all SAP streams died");
                }

                confirmed_deaths.push(death_record);
            }
        }

        // If any deaths occurred, immediately update telemetry & MQTT counters
        if !confirmed_deaths.is_empty() {
            let plugins = self.launcher.lock().unwrap().status_snapshot();
            let counters = {
                let mut st = self.state.lock().unwrap();
                st.plugins = plugins;
                st.get_counters()
            };
            self.reporter.publish_counters(&counters);
        }

        crate::update_health_stamp();
        confirmed_deaths
    }

    /// Unspins and blows up Docker containers and shuts off host processes for a service.
    pub fn execute_death_for_service(&self, service_name: &str, reason: &str) {
        let container_name = container_name_for_service(service_name);
        println!(
            "💣 [KILLER] Unspinning and blowing up '{}' (container: {}) — reason: {}",
            service_name, container_name, reason
        );

        // 1. Unspin and execute Docker container via Launcher supervisor
        let ev_opt = {
            let mut l = self.launcher.lock().unwrap();
            l.on_source_death(service_name, reason)
        };

        if let Some(ev) = ev_opt {
            self.reporter.publish_lifecycle(
                &ev.service_name,
                &ev.container_name,
                ev.action,
                &ev.reason,
            );
        } else {
            // Direct execution fallback if not registered in Launcher
            blow_up_docker_container(&*self.docker, &container_name);
            self.reporter.publish_lifecycle(
                service_name,
                &container_name,
                "executed",
                &format!("{reason}; container SIGKILLed and removed"),
            );
        }

        // 2. Shut off any associated host processes mercilessly
        shut_off_host_processes(service_name);

        // 3. Record death event in state
        let plugins = self.launcher.lock().unwrap().status_snapshot();
        {
            let mut st = self.state.lock().unwrap();
            st.plugins = plugins;
            st.add_event(
                "death",
                service_name,
                &format!("💥 BLOWN UP: Container {} unspun and killed ({})", container_name, reason),
                serde_json::json!({
                    "action": "killed",
                    "service": service_name,
                    "container": container_name,
                    "reason": reason,
                }),
            );
        }
    }

    /// Start the active killer sentinel thread.
    pub fn start_sentinel(self: Arc<Self>) {
        let interval = self.check_interval;
        println!(
            "💀 [KILLER] Active death & failure sentinel started! Probing every {}s",
            interval.as_secs()
        );

        thread::Builder::new()
            .name("discovery-killer".to_string())
            .spawn(move || {
                loop {
                    thread::sleep(interval);
                    self.patrol();
                }
            })
            .expect("spawn discovery-killer");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher::ContainerFacts;
    use crate::scanner::DiscoveredDevice;
    use std::path::PathBuf;

    #[derive(Default)]
    struct MockDocker {
        executed: Mutex<Vec<String>>,
    }

    impl Docker for MockDocker {
        fn inspect(&self, _name: &str) -> ContainerFacts {
            ContainerFacts {
                exists: true,
                running: true,
                status: "running".to_string(),
                health: "healthy".to_string(),
                ..Default::default()
            }
        }
        fn start(&self, _compose_file: &std::path::Path, _service_name: &str, _container_name: &str) -> bool {
            true
        }
        fn stop(&self, _container_name: &str) -> bool {
            true
        }
        fn execute(&self, container_name: &str) -> bool {
            self.executed.lock().unwrap().push(container_name.to_string());
            true
        }
    }

    #[test]
    fn test_container_name_for_service() {
        assert_eq!(container_name_for_service("ptp"), "Plugin-PTP");
        assert_eq!(container_name_for_service("dante"), "Plugin-DANTE");
        assert_eq!(container_name_for_service("appletv"), "Plugin-APPLETV");
        assert_eq!(container_name_for_service("visa"), "Plugin-VISA");
    }

    #[test]
    fn test_process_patterns_for_service() {
        let pats = process_patterns_for_service("dante");
        assert!(pats.contains(&"apk-dante".to_string()));
        assert!(pats.contains(&"dante-agent".to_string()));
    }

    #[test]
    fn test_probe_host_liveness_invalid_ip() {
        assert!(!probe_host_liveness("0.0.0.0", None, "visa"));
        assert!(!probe_host_liveness("", None, "visa"));
        assert!(!probe_host_liveness("127.0.0.1", None, "visa"));
    }

    #[test]
    fn test_execute_death_for_service_blows_up_docker() {
        let mock_docker = Arc::new(MockDocker::default());
        let (reporter, _conn) = Reporter::new("127.0.0.1", 1883);
        let reporter = Arc::new(reporter);
        let launcher = Arc::new(Mutex::new(Launcher::with_docker(
            PathBuf::from("docker-compose.yml"),
            300,
            60,
            mock_docker.clone(),
        )));
        let state = Arc::new(Mutex::new(DiscoveryState::new(
            8120,
            "127.0.0.1".to_string(),
            1883,
            30,
            300,
            60,
            "compose.yml".to_string(),
        )));

        let killer = Killer::new(
            state.clone(),
            reporter,
            launcher,
            mock_docker.clone(),
            2,
        );

        killer.execute_death_for_service("ptp", "all clocks dead");

        let executed = mock_docker.executed.lock().unwrap().clone();
        assert!(executed.contains(&"Plugin-PTP".to_string()));

        let st = state.lock().unwrap();
        assert!(st.events.iter().any(|e| e.category == "death" && e.protocol == "ptp"));
    }

    #[test]
    fn test_patrol_detects_dead_device_and_unspins() {
        let mock_docker = Arc::new(MockDocker::default());
        let (reporter, _conn) = Reporter::new("127.0.0.1", 1883);
        let reporter = Arc::new(reporter);
        let launcher = Arc::new(Mutex::new(Launcher::with_docker(
            PathBuf::from("docker-compose.yml"),
            300,
            60,
            mock_docker.clone(),
        )));
        let state = Arc::new(Mutex::new(DiscoveryState::new(
            8120,
            "127.0.0.1".to_string(),
            1883,
            30,
            300,
            60,
            "compose.yml".to_string(),
        )));

        // Record a device with an unreachable IP (RFC 5737 TEST-NET-1)
        let dead_device = DiscoveredDevice {
            id: "scope-dead-1".to_string(),
            ip: "192.0.2.254".to_string(),
            port: 5025,
            protocol: "visa".to_string(),
            family: "Scope".to_string(),
            make: "DeadMake".to_string(),
            model: "DeadModel".to_string(),
            serial: "SN0000".to_string(),
            firmware: "1.0".to_string(),
            raw_idn: "Dead".to_string(),
            resource: "TCPIP0::192.0.2.254::5025::SOCKET".to_string(),
            status: "identified".to_string(),
            is_online: true,
            first_seen: now_secs() - 10,
            last_seen: now_secs() - 5,
        };
        state.lock().unwrap().record_device(dead_device);

        let killer = Killer::new(
            state.clone(),
            reporter,
            launcher,
            mock_docker.clone(),
            2,
        );

        let deaths = killer.patrol();
        assert_eq!(deaths.len(), 1);
        assert_eq!(deaths[0].id, "scope-dead-1");
        assert_eq!(deaths[0].protocol, "visa");

        // The device is removed from state.devices
        assert!(!state.lock().unwrap().devices.contains_key("scope-dead-1"));
        // Docker container was executed
        let executed = mock_docker.executed.lock().unwrap().clone();
        assert!(executed.contains(&"Plugin-VISA".to_string()));
    }
}
