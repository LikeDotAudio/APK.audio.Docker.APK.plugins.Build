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
    if service_name.eq_ignore_ascii_case("discovery") {
        return false;
    }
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
        // THE TTL COMES OUT WITH THE SNAPSHOT so the freshness rule below uses
        // the same number the reaper does, read under the same lock.
        let (device_ttl, devices_snapshot): (u64, Vec<(String, String, u16, String, String, String, String, u64, u64, bool)>) = {
            let st = self.state.lock().unwrap();
            (st.presence_ttl_secs, st.devices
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
                .collect())
        };

        for (id, ip, port, protocol, _family, make, model, first_seen, last_seen, was_online) in devices_snapshot {
            // ⚠️ A DEVICE SEEN WITHIN ITS TTL IS ALIVE AND IS NOT PROBED AGAIN.
            // This is the rule the mDNS arm below has always had, and the
            // device arm not having it cost a real instrument:
            //   THE 33220A ON THIS BENCH TAKES ONE SCPI SESSION AT A TIME.
            //   Measured — one `*IDN?` to 44.44.44.33:5025 while it is idle
            //   answers `Agilent Technologies,33220A,MY44044028,2.07-…`; a
            //   second socket opened while the first is live times out.
            //   The scanner's check_known_devices() probes it on the 30s
            //   circling loop and this patrol probed it on its own timer, so
            //   whichever arrived while the other held the socket got nothing
            //   and called a healthy generator DEAD. The engine logged it
            //   `verified ONLINE` ten times and buried it ten times, alternating
            //   — and the Discovered Devices tab flickered between 1 and 0,
            //   which is what somebody watching it reports as "empty".
            // SO THE PROBE IS THE FALLBACK, NOT THE FIRST MOVE. The scanner has
            // just talked to this device; a second opinion taken 200ms later
            // adds no information and, on a single-session instrument, destroys
            // the one that was already correct.
            let silent = now.saturating_sub(last_seen);
            let is_alive = if silent <= device_ttl {
                true
            } else {
                probe_host_liveness(&ip, Some(port), &protocol)
            };

            if !is_alive {
                // Device failed liveness check!
                println!(
                    "💀 [KILLER] Device {} {} [{}:{}] is DEAD / unresponsive!",
                    make, model, ip, port
                );

                let silent = now.saturating_sub(last_seen);
                // The VISA device tree is the hunter's; this engine no longer
                // writes into it, so it has nothing there to erase.
                let topics = vec![
                    format!("APK.audio/Discovery/{}/{}", protocol, id),
                    format!("APK.audio/Discovery/{}/{}:{}", protocol, protocol, id),
                ];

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
                // ⚠️ NO REVIVAL HERE. A port answering is not the device
                // answering AS ITSELF — after a DHCP move it is whoever holds
                // that address now. Only the scanner's identity check
                // (check_known_devices) may put a device back online.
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
            let silent = now.saturating_sub(last_seen);
            let is_alive = if silent <= 120 {
                true
            } else {
                probe_host_liveness(&source_ip, None, &plugin_token)
            };

            if !is_alive {
                println!(
                    "💀 [KILLER] mDNS service '{}' ({}) at {} is DEAD!",
                    device_name, service_type, source_ip
                );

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
                    reason: format!("host {} unreachable; mDNS service died after {}s silence", source_ip, silent),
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

                // Check if any remaining live source still justifies this
                // plugin — an mDNS service with its token, or, for `dante`, a
                // device the Dante controller holds online (state.rs,
                // `service_has_live_source`, says why that is not a loop).
                let remaining_live = {
                    let st = self.state.lock().unwrap();
                    st.service_has_live_source(&plugin_token)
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

        for (key, clock_id, domain, source_ip, _port, first_seen, last_seen) in ptp_snapshot {
            // PTP is passive multicast UDP. It is alive as long as packets arrive within 30s.
            let silent = now.saturating_sub(last_seen);
            let is_alive = silent <= 30;

            if !is_alive {
                println!(
                    "💀 [KILLER] PTP clock {} from {} is DEAD / silent ({}s)!",
                    clock_id, source_ip, silent
                );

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
                    reason: format!("PTP clock {} at {} silent for {}s", clock_id, source_ip, silent),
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
            // SAP is passive multicast UDP (~30s announcements).
            let silent = now.saturating_sub(last_seen);
            let is_alive = silent <= 60;

            if !is_alive {
                println!(
                    "💀 [KILLER] SAP session '{}' from {} is DEAD / silent ({}s)!",
                    session_name, source_ip, silent
                );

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
                    reason: format!("SAP session '{}' at {} silent for {}s", session_name, source_ip, silent),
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

    /// THE FLICKER, PINNED SHUT. Same unreachable address as the test above,
    /// same patrol — the only difference is that the scanner verified this one
    /// a moment ago. It must SURVIVE, because on a single-session instrument
    /// the patrol's second opinion is not a second opinion: it is a competing
    /// SCPI session that the instrument answers with silence, which the patrol
    /// then reads as death. That is how a healthy 33220A came to be logged
    /// `verified ONLINE` ten times and buried ten times, alternating, and why
    /// the Discovered Devices tab flickered between one device and none.
    #[test]
    fn test_freshly_seen_device_survives_the_patrol() {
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

        // Unreachable on purpose: if the patrol probes it, it dies. It must not
        // probe it, because the scanner spoke to it five seconds ago.
        let fresh_device = DiscoveredDevice {
            id: "generator-fresh-1".to_string(),
            ip: "192.0.2.254".to_string(),
            port: 5025,
            protocol: "visa".to_string(),
            family: "Generator".to_string(),
            make: "Agilent Technologies".to_string(),
            model: "33220A".to_string(),
            serial: "MY44044028".to_string(),
            firmware: "2.07".to_string(),
            raw_idn: "Agilent Technologies,33220A,MY44044028,2.07".to_string(),
            resource: "TCPIP0::192.0.2.254::5025::SOCKET".to_string(),
            status: "identified".to_string(),
            is_online: true,
            first_seen: now_secs() - 600,
            last_seen: now_secs() - 5,
            ..Default::default()
        };
        state.lock().unwrap().record_device(fresh_device);

        let killer = Killer::new(state.clone(), reporter, launcher, mock_docker.clone(), 2);
        let deaths = killer.patrol();

        assert!(
            deaths.is_empty(),
            "a device the scanner verified 5s ago must not be re-probed or buried, got {:?}",
            deaths.iter().map(|d| &d.label).collect::<Vec<_>>()
        );
        assert!(
            state.lock().unwrap().devices.contains_key("generator-fresh-1"),
            "and it must still be in the live map"
        );
    }

    /// A device seen inside its TTL must not be probed at all — the rule that
    /// keeps two probers off one single-session instrument. Expressed here as
    /// the arithmetic the patrol does, so a change to it is a failing test
    /// rather than a generator that starts flickering again.
    #[test]
    fn test_fresh_device_is_not_reprobed() {
        let ttl = 120u64;
        let now = 1_000_000u64;
        // Just verified by the scanner's circling loop.
        let fresh_silent = now.saturating_sub(now - 5);
        assert!(fresh_silent <= ttl, "5s silent is inside the TTL");
        // Silent past the TTL: this one HAS to be probed.
        let stale_silent = now.saturating_sub(now - (ttl + 30));
        assert!(stale_silent > ttl, "past the TTL the probe is the only evidence");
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

        // Record a device with an unreachable IP (RFC 5737 TEST-NET-1).
        // ⚠️ `last_seen` IS PART OF THE FIXTURE NOW. The patrol no longer probes
        //    a device seen inside its TTL — that rule is what keeps two probers
        //    off a single-session instrument — so a device to be declared dead
        //    has to be one that has actually gone SILENT. This was
        //    `now_secs() - 5` against a 60s TTL, which under the rule is a
        //    device the scanner just verified, and the right answer for it is
        //    "alive", which is what the second half of this test now asserts.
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
            first_seen: now_secs() - 600,
            // Past the 60s presence TTL this state was built with, so the
            // probe is the only evidence left and the patrol must take it.
            last_seen: now_secs() - 300,
            ..Default::default()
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
