// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `apk-discovery-engine` — Network device search, reporting, and dynamic plugin supervisor.

mod http_server;
#[path = "Killer.rs"]
pub mod killer;
mod launcher;
mod mdns;
mod net_utils;
mod ptp;
mod reporter;
mod sap;
pub mod scanner;
pub mod state;

pub use killer::Killer;
use launcher::Launcher;
use mdns::MdnsDiscovered;
use ptp::PtpDiscovered;
use reporter::Reporter;
use sap::SapDiscovered;
use scanner::ScannerEvent;
use serde_json::json;
use state::DiscoveryState;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug)]
pub enum DiscoveryMsg {
    Ptp(PtpDiscovered),
    Sap(SapDiscovered),
    Mdns(MdnsDiscovered),
    Scanner(ScannerEvent),
    Tick,
}

pub fn update_health_stamp() {
    let path = std::env::var("APK_PLUGIN_HEALTH_FILE")
        .unwrap_or_else(|_| "/tmp/apk-plugin.alive".to_string());
    if let Ok(d) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        let _ = std::fs::write(&path, format!("{}", d.as_secs()));
    }
}

fn resolve_compose_file() -> PathBuf {
    if let Ok(p) = std::env::var("APK_COMPOSE_PATH") {
        let pb = PathBuf::from(p);
        if pb.exists() {
            return pb;
        }
    }

    if let Ok(mut cwd) = std::env::current_dir() {
        loop {
            let target = cwd.join("PODS/POD:THICK/discovery/Docker/docker-compose.yml");
            if target.exists() {
                return target;
            }
            let target_old = cwd.join("APK:PODS/POD:APK_THICK/APK:discovery/Docker/docker-compose.yml");
            if target_old.exists() {
                return target_old;
            }
            if !cwd.pop() {
                break;
            }
        }
    }

    let candidates = [
        "PODS/POD:THICK/discovery/Docker/docker-compose.yml",
        "APK:PODS/POD:APK_THICK/APK:discovery/Docker/docker-compose.yml",
        "../Docker/docker-compose.yml",
        "Docker/docker-compose.yml",
        "/etc/apkaudio/docker-compose.yml",
    ];

    for c in candidates {
        let p = Path::new(c);
        if p.exists() {
            return p.to_path_buf();
        }
    }

    PathBuf::from("PODS/POD:THICK/discovery/Docker/docker-compose.yml")
}

fn broker_address() -> (String, u16) {
    let host = std::env::var("MQTT_HOST")
        .ok()
        .filter(|h| !h.trim().is_empty())
        .unwrap_or_else(|| "127.0.0.1".to_string());
    let port = std::env::var("MQTT_PORT")
        .ok()
        .and_then(|p| p.trim().parse().ok())
        .unwrap_or(1883);
    (host, port)
}

fn main() {
    println!("🔍 ========================================================");
    println!("🔍 Starting APK Discovery Engine");
    println!("🔍 Network device search, reporting, & plugin auto-launcher");
    println!("🔍 ========================================================");

    let (host, port) = broker_address();
    let compose_file = resolve_compose_file();
    println!("📁 Compose file: {}", compose_file.display());
    println!("📡 Broker: {}:{}", host, port);

    let inactivity_secs = std::env::var("APK_INACTIVITY_SECS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(300);
    println!("⏱️  Plugin inactivity reap timeout: {}s", inactivity_secs);

    // How long a discovered thing may stay silent before it is declared dead,
    // erased from the retained tree, and its plugin container executed.
    let presence_ttl_secs = std::env::var("APK_PRESENCE_TTL_SECS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(120);
    // How long an executed container stays in the ground before traffic may
    // raise it again — the brake that keeps a crash loop from thrashing Docker.
    let grave_secs = std::env::var("APK_PLUGIN_GRAVE_SECS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(60);
    println!("💀 Presence TTL (death after silence): {}s", presence_ttl_secs);
    println!("⚰️  Plugin grave period after an execution: {}s", grave_secs);

    let http_port = std::env::var("APK_DISCOVERY_HTTP_PORT")
        .ok()
        .and_then(|p| p.trim().parse().ok())
        .unwrap_or(8120);

    let circling_interval = std::env::var("APK_DISCOVERY_INTERVAL_SECS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(30);
    println!("⏱️  Active discovery circling interval: {}s", circling_interval);

    let (reporter, mut connection) = Reporter::new(&host, port);
    let reporter = Arc::new(reporter);

    // Keep MQTT connection alive in a background thread
    std::thread::Builder::new()
        .name("mqtt-connection".to_string())
        .spawn(move || {
            for _ in connection.iter() {
                // Keep pumping packets
            }
        })
        .expect("spawn mqtt conn thread");

    let launcher = Arc::new(Mutex::new(Launcher::with_grave(
        compose_file.clone(),
        inactivity_secs,
        grave_secs,
    )));

    // Initialize shared state store
    let state = Arc::new(Mutex::new(DiscoveryState::new(
        http_port,
        host,
        port,
        circling_interval,
        inactivity_secs,
        presence_ttl_secs,
        compose_file.to_string_lossy().to_string(),
    )));

    // Populate initial plugin states
    {
        let mut st = state.lock().unwrap();
        st.plugins = launcher.lock().unwrap().status_snapshot();
    }

    let (tx, rx): (Sender<DiscoveryMsg>, Receiver<DiscoveryMsg>) = channel();
    let (trigger_tx, trigger_rx): (Sender<()>, Receiver<()>) = channel();

    // 1. Start HTTP status page server
    http_server::start_http_server(Arc::clone(&state), trigger_tx, http_port);

    // 2. Start PTP sniffer
    let ptp_tx = tx.clone();
    let (ptp_sub_tx, ptp_sub_rx) = channel();
    ptp::start_sniffing(ptp_sub_tx);
    std::thread::Builder::new()
        .name("ptp-bridge".to_string())
        .spawn(move || {
            while let Ok(msg) = ptp_sub_rx.recv() {
                let _ = ptp_tx.send(DiscoveryMsg::Ptp(msg));
            }
        })
        .expect("spawn ptp bridge");

    // 3. Start SAP sniffer
    let sap_tx = tx.clone();
    let (sap_sub_tx, sap_sub_rx) = channel();
    sap::start_sniffing(sap_sub_tx);
    std::thread::Builder::new()
        .name("sap-bridge".to_string())
        .spawn(move || {
            while let Ok(msg) = sap_sub_rx.recv() {
                let _ = sap_tx.send(DiscoveryMsg::Sap(msg));
            }
        })
        .expect("spawn sap bridge");

    // 4. Start mDNS sniffer
    let mdns_tx = tx.clone();
    let (mdns_sub_tx, mdns_sub_rx) = channel();
    mdns::start_sniffing(mdns_sub_tx);
    std::thread::Builder::new()
        .name("mdns-bridge".to_string())
        .spawn(move || {
            while let Ok(msg) = mdns_sub_rx.recv() {
                let _ = mdns_tx.send(DiscoveryMsg::Mdns(msg));
            }
        })
        .expect("spawn mdns bridge");

    // 5. Start continuous 30-second circling loop for known and unknown devices
    scanner::start_circling_loop(tx.clone(), circling_interval, Arc::clone(&state), trigger_rx);

    // 6. Start periodic ticker for lifecycle supervision & heartbeats
    let tick_tx = tx.clone();
    std::thread::Builder::new()
        .name("discovery-ticker".to_string())
        .spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(10));
                let _ = tick_tx.send(DiscoveryMsg::Tick);
            }
        })
        .expect("spawn ticker");

    // 7. Start Merciless Killer Sentinel (active device liveness watchdog & container executioner)
    let killer_interval = std::env::var("APK_KILLER_INTERVAL_SECS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(2);
    let docker = launcher.lock().unwrap().docker();
    let killer = Arc::new(Killer::new(
        Arc::clone(&state),
        Arc::clone(&reporter),
        Arc::clone(&launcher),
        docker,
        killer_interval,
    ));
    killer.start_sentinel();

    reporter.publish_heartbeat();
    let initial_counters = state.lock().unwrap().get_counters();
    reporter.publish_counters(&initial_counters);
    update_health_stamp();

    // Main event coordinator loop
    while let Ok(msg) = rx.recv() {
        match msg {
            DiscoveryMsg::Scanner(scanner_event) => {
                match scanner_event {
                    ScannerEvent::DeviceDiscovered(dev) => {
                        reporter.report_device(&dev);
                        let mut st = state.lock().unwrap();
                        st.record_device(dev.clone());
                        st.add_event(
                            "scanner",
                            &dev.protocol,
                            &format!("Device Discovered ({}): {} {} [Serial: {} at {}:{}]", dev.family, dev.make, dev.model, dev.serial, dev.ip, dev.port),
                            json!({"action": "discovered", "deviceId": dev.id, "ip": dev.ip, "port": dev.port}),
                        );
                    }
                    ScannerEvent::DeviceVerified(dev) => {
                        reporter.report_device(&dev);
                        let mut st = state.lock().unwrap();
                        st.record_device(dev.clone());
                        st.add_event(
                            "scanner",
                            &dev.protocol,
                            &format!("Device Verified Online: {} {} [{}:{}]", dev.make, dev.model, dev.ip, dev.port),
                            json!({"action": "verified", "deviceId": dev.id, "ip": dev.ip, "port": dev.port}),
                        );
                    }
                    ScannerEvent::DeviceOffline(dev) => {
                        reporter.report_device(&dev);
                        let mut st = state.lock().unwrap();
                        st.record_device(dev.clone());
                        st.add_event(
                            "scanner",
                            &dev.protocol,
                            &format!("Device went Offline: {} {} [{}:{}]", dev.make, dev.model, dev.ip, dev.port),
                            json!({"action": "offline", "deviceId": dev.id, "ip": dev.ip, "port": dev.port}),
                        );
                    }
                }
                let counters = state.lock().unwrap().get_counters();
                reporter.publish_counters(&counters);
            }

            DiscoveryMsg::Ptp(ptp) => {
                let device_id = format!("ptp:{}", ptp.clock_identity);
                println!(
                    "🎯 [DISCOVERY] PTP packet seen: domain={}, msg={}, clock={}, src={}:{}",
                    ptp.domain, ptp.message_type, ptp.clock_identity, ptp.source_ip, ptp.port
                );

                // 1. Report Presence to MQTT (retained status document)
                reporter.report_presence("ptp", &device_id, Some(&ptp.source_ip));

                // 2. Publish live discovery event
                reporter.publish_event(
                    "ptp",
                    json!({
                        "protocol": "ptp",
                        "clockIdentity": ptp.clock_identity,
                        "domain": ptp.domain,
                        "messageType": ptp.message_type,
                        "version": ptp.version,
                        "sourceIp": ptp.source_ip,
                        "port": ptp.port,
                        "sequenceId": ptp.sequence_id,
                    }),
                );

                // 3. Update in shared status state
                {
                    let mut st = state.lock().unwrap();
                    st.record_ptp(&ptp);
                    st.add_event(
                        "ptp",
                        "ptp",
                        &format!("PTP {} packet (Domain {}, Clock {}) from {}:{}", ptp.message_type, ptp.domain, ptp.clock_identity, ptp.source_ip, ptp.port),
                        json!({"clock": ptp.clock_identity, "domain": ptp.domain, "type": ptp.message_type, "source": ptp.source_ip}),
                    );
                }

                // 4. Auto-launch PTP plugin container if not running!
                let ev_opt = launcher.lock().unwrap().on_traffic_seen("ptp", &format!("PTP packet from {}", ptp.source_ip));
                if let Some(ev) = ev_opt {
                    reporter.publish_lifecycle(&ev.service_name, &ev.container_name, ev.action, &ev.reason);
                    let plugins = launcher.lock().unwrap().status_snapshot();
                    let mut st = state.lock().unwrap();
                    st.plugins = plugins;
                    st.add_event("launcher", "ptp", &format!("Auto-launched container {} triggered by {}", ev.container_name, ev.reason), json!({"service": ev.service_name, "action": ev.action}));
                }

                let counters = state.lock().unwrap().get_counters();
                reporter.publish_counters(&counters);
            }

            DiscoveryMsg::Sap(sap) => {
                let device_id = format!("sap:{}", sap.source_ip);
                println!(
                    "🎯 [DISCOVERY] SAP stream seen: '{}', src={}",
                    sap.session_name, sap.source_ip
                );

                reporter.report_presence("sap", &device_id, Some(&sap.source_ip));
                reporter.publish_event(
                    "sap",
                    json!({
                        "protocol": "sap",
                        "sessionName": sap.session_name,
                        "sourceIp": sap.source_ip,
                    }),
                );

                {
                    let mut st = state.lock().unwrap();
                    st.record_sap(&sap);
                    st.add_event(
                        "sap",
                        "sap",
                        &format!("SAP AES67/Ravenna session '{}' seen from {}", sap.session_name, sap.source_ip),
                        json!({"session": sap.session_name, "source": sap.source_ip}),
                    );
                }

                let ev_opt = launcher.lock().unwrap().on_traffic_seen("sap", &format!("SAP session '{}' from {}", sap.session_name, sap.source_ip));
                if let Some(ev) = ev_opt {
                    reporter.publish_lifecycle(&ev.service_name, &ev.container_name, ev.action, &ev.reason);
                    let plugins = launcher.lock().unwrap().status_snapshot();
                    let mut st = state.lock().unwrap();
                    st.plugins = plugins;
                    st.add_event("launcher", "sap", &format!("Auto-launched container {} triggered by {}", ev.container_name, ev.reason), json!({"service": ev.service_name, "action": ev.action}));
                }

                let counters = state.lock().unwrap().get_counters();
                reporter.publish_counters(&counters);
            }

            DiscoveryMsg::Mdns(mdns) => {
                println!(
                    "🎯 [DISCOVERY] mDNS service seen: type='{}', proto='{}', device='{}', src={}",
                    mdns.service_type, mdns.plugin_token, mdns.device_name, mdns.source_ip
                );

                reporter.report_presence(&mdns.plugin_token, &mdns.device_name, Some(&mdns.source_ip));
                reporter.publish_event(
                    &mdns.plugin_token,
                    json!({
                        "protocol": mdns.plugin_token,
                        "serviceType": mdns.service_type,
                        "deviceName": mdns.device_name,
                        "sourceIp": mdns.source_ip,
                    }),
                );

                {
                    let mut st = state.lock().unwrap();
                    st.record_mdns(&mdns);
                    st.add_event(
                        "mdns",
                        &mdns.plugin_token,
                        &format!("mDNS service '{}' ({}) discovered from {}", mdns.device_name, mdns.service_type, mdns.source_ip),
                        json!({"device": mdns.device_name, "service": mdns.service_type, "source": mdns.source_ip, "plugin": mdns.plugin_token}),
                    );
                }

                let ev_opt = launcher.lock().unwrap().on_traffic_seen(
                    &mdns.plugin_token,
                    &format!("mDNS service {} from {}", mdns.service_type, mdns.source_ip),
                );
                if let Some(ev) = ev_opt {
                    reporter.publish_lifecycle(&ev.service_name, &ev.container_name, ev.action, &ev.reason);
                    let plugins = launcher.lock().unwrap().status_snapshot();
                    let mut st = state.lock().unwrap();
                    st.plugins = plugins;
                    st.add_event("launcher", &mdns.plugin_token, &format!("Auto-launched container {} triggered by {}", ev.container_name, ev.reason), json!({"service": ev.service_name, "action": ev.action}));
                }

                let counters = state.lock().unwrap().get_counters();
                reporter.publish_counters(&counters);
            }

            DiscoveryMsg::Tick => {
                // Heartbeat & status
                reporter.publish_heartbeat();
                update_health_stamp();

                // 1. Execute everything that has stopped answering. Each death
                //    erases the corpse's retained topics from the broker, so the
                //    tree only ever describes what is actually on the wire.
                let deaths = {
                    let mut st = state.lock().unwrap();
                    st.reap_dead()
                };
                for rec in &deaths {
                    println!(
                        "💀 [REAPER] {} {} [{}] silent {}s — dead, erasing {} retained topic(s)",
                        rec.kind,
                        rec.label,
                        rec.ip,
                        rec.silent_secs,
                        rec.topics.len()
                    );
                    reporter.report_death(rec);
                }

                // 2. A plugin whose last source just died has nothing left to
                //    serve: blow the container up now rather than waiting out
                //    the idle timer.
                for rec in &deaths {
                    if let Some(service) = &rec.orphaned_service {
                        let ev_opt = launcher.lock().unwrap().on_source_death(
                            service,
                            &format!("last {} source died: {}", rec.kind, rec.label),
                        );
                        if let Some(ev) = ev_opt {
                            reporter.publish_lifecycle(
                                &ev.service_name,
                                &ev.container_name,
                                ev.action,
                                &ev.reason,
                            );
                            let mut st = state.lock().unwrap();
                            st.add_event(
                                "launcher",
                                &ev.service_name,
                                &format!("Executed container {} ({})", ev.container_name, ev.reason),
                                json!({"service": ev.service_name, "action": ev.action}),
                            );
                        }
                    }
                }

                // 3. Read back what Docker really thinks of every plugin we
                //    believe is running, and execute the dead ones.
                let watchdog_events = launcher.lock().unwrap().watchdog();
                for ev in watchdog_events {
                    reporter.publish_lifecycle(
                        &ev.service_name,
                        &ev.container_name,
                        ev.action,
                        &ev.reason,
                    );
                    let mut st = state.lock().unwrap();
                    st.add_event(
                        if ev.action == "died" { "death" } else { "launcher" },
                        &ev.service_name,
                        &format!("Container {} {} ({})", ev.container_name, ev.action, ev.reason),
                        json!({"service": ev.service_name, "action": ev.action, "container": ev.container_name}),
                    );
                }

                // 4. Check for idle plugins to reap — quiet is not dead, so
                //    these are stopped politely and kept on disk.
                let stopped = launcher.lock().unwrap().reap_idle();
                for ev in stopped {
                    reporter.publish_lifecycle(&ev.service_name, &ev.container_name, ev.action, &ev.reason);
                    let mut st = state.lock().unwrap();
                    st.add_event("launcher", &ev.service_name, &format!("Idle container {} stopped ({})", ev.container_name, ev.reason), json!({"service": ev.service_name, "action": ev.action}));
                }

                // Update state snapshots & publish counters
                let plugins = launcher.lock().unwrap().status_snapshot();
                let counters = {
                    let mut st = state.lock().unwrap();
                    st.plugins = plugins;
                    st.update_network_info();
                    st.get_counters()
                };
                reporter.publish_counters(&counters);
            }
        }
    }
}
