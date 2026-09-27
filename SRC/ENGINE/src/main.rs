// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `apk-discovery-engine` — Network device search, reporting, and dynamic plugin supervisor.

mod dante;
mod http_server;
#[path = "Killer.rs"]
pub mod killer;
mod launcher;
mod mdns;
mod net_utils;
mod ping;
mod ptp;
mod reporter;
mod sap;
mod serial;
mod visa_bus;
mod midi_bus;
mod ravenna_bus;
mod ptp_bus;
mod capture;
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
    /// Read back off the bus: the Dante controller's snapshots, routing and events.
    Dante(dante::DanteMsg),
    /// Read back off the bus: a host that answered Plugin-PING's echo.
    Ping(ping::PingSeen),
    /// Read back off the bus: a serial instrument the VISA agent identified.
    VisaBus(visa_bus::VisaBusMsg),
    /// Read back off the bus: a MIDI port attribute or presence document.
    MidiBus(midi_bus::MidiBusMsg),
    /// Read back off the bus: a RAVENNA stream field or presence document.
    RavennaBus(ravenna_bus::RavennaBusMsg),
    /// Read back off the bus: one attribute of a clock Plugin-PTP heard.
    PtpBus(ptp_bus::PtpLeaf),
    /// Read back off the bus: any plugin device-tree topic or presence doc,
    /// for the capture points (`capture.rs`). (topic, payload, retained)
    Capture(String, Vec<u8>, bool),
    /// One sysfs reading of this machine's USB bus and serial ports.
    Serial(serial::SerialScan),
    /// "Sweep Network Now" revoked all trust; the scanner has reset this many
    /// records. The VISA hunter is asked to do the same.
    TrustRevoked(usize),
    Tick,
}

/// Epoch seconds the broker connection last came up; 0 while it is down.
/// The idle reaper reads it: a plugin proves it is serving by what it says on
/// the bus, so with no bus every plugin looks idle — and on 2026-09-26 an
/// outage stopped RAVENNA and MIDI while both were serving.
static BUS_UP_SINCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// How long the bus must be back before quiet counts as idle again: time for
/// every plugin to reconnect and restate (RAVENNA's cycle is 30 s).
const BUS_GRACE_SECS: u64 = 120;

/// Every ALSA raw-MIDI device the kernel has, from sysfs — `midiC4D0` is card
/// 4, device 0. What raises Plugin-MIDI for a USB keyboard, which never says
/// anything on mDNS. Read, never opened.
fn midi_devices_present() -> Vec<String> {
    let root = std::env::var("APK_SYS_SOUND").unwrap_or_else(|_| "/sys/class/sound".to_string());
    let mut found: Vec<String> = std::fs::read_dir(root)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| n.starts_with("midiC"))
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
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
    let subscriber = reporter.client_handle();
    let reporter = Arc::new(reporter);

    let (tx, rx): (Sender<DiscoveryMsg>, Receiver<DiscoveryMsg>) = channel();

    // THE CONNECTION IS NO LONGER ONLY DRAINED. The engine used to subscribe to
    // nothing; it now reads the Dante controller's branch back (see dante.rs).
    // Subscribing on EVERY ConnAck, not once: the session is clean, so a
    // reconnect forgets every subscription and would otherwise leave the
    // engine silently deaf to Dante until it restarted.
    let bus_tx = tx.clone();
    let bus_reporter = Arc::clone(&reporter);
    std::thread::Builder::new()
        .name("mqtt-connection".to_string())
        .spawn(move || {
            for notification in connection.iter() {
                match notification {
                    Ok(rumqttc::Event::Incoming(rumqttc::Packet::ConnAck(_))) => {
                        BUS_UP_SINCE.store(state::now_secs(), std::sync::atomic::Ordering::Relaxed);
                        // A broker that lost its retained store hears every
                        // status again on the next sighting, stamps unchanged.
                        bus_reporter.presence_reconnected();
                        // BLOCKING, ON ITS OWN THREAD. `try_subscribe` fails outright
                        // when the request queue is full — and right after a
                        // reconnect it is, with everything queued while the broker
                        // was down — which left the engine deaf to Dante and Ping
                        // until its next restart. `subscribe` waits for room; it
                        // cannot wait HERE, because this thread is the one that
                        // drains the queue.
                        let client = subscriber.clone();
                        std::thread::spawn(move || {
                            for topic in dante::SUBSCRIPTIONS.iter().copied().chain([ping::SUBSCRIPTION, visa_bus::SUBSCRIPTION]).chain(midi_bus::SUBSCRIPTIONS).chain(ravenna_bus::SUBSCRIPTIONS).chain([ptp_bus::SUBSCRIPTION]).chain(capture::SUBSCRIPTIONS) {
                                if let Err(e) = client.subscribe(topic, rumqttc::QoS::AtLeastOnce) {
                                    eprintln!("⚠️ [MQTT] could not subscribe to {topic}: {e}");
                                }
                            }
                        });
                        println!("📡 [MQTT] connected; reading the Dante controller's branch back");
                    }
                    Ok(rumqttc::Event::Incoming(rumqttc::Packet::Publish(p))) => {
                        // EVERY device-tree topic goes to the capture copy as
                        // well as to whichever reader below claims it.
                        if capture::wants(&p.topic) {
                            let _ = bus_tx.send(DiscoveryMsg::Capture(p.topic.to_string(), p.payload.to_vec(), p.retain));
                        }
                        if let Some(host) = ping::classify(&p.topic, &p.payload) {
                            let _ = bus_tx.send(DiscoveryMsg::Ping(host));
                            continue;
                        }
                        if let Some(msg) = visa_bus::classify(&p.topic, &p.payload) {
                            let _ = bus_tx.send(DiscoveryMsg::VisaBus(msg));
                            continue;
                        }
                        if let Some(msg) = midi_bus::classify(&p.topic, &p.payload) {
                            let _ = bus_tx.send(DiscoveryMsg::MidiBus(msg));
                            continue;
                        }
                        if let Some(msg) = ravenna_bus::classify(&p.topic, &p.payload) {
                            let _ = bus_tx.send(DiscoveryMsg::RavennaBus(msg));
                            continue;
                        }
                        if let Some(leaf) = ptp_bus::classify(&p.topic, &p.payload) {
                            let _ = bus_tx.send(DiscoveryMsg::PtpBus(leaf));
                            continue;
                        }
                        match dante::classify(&p.topic, &p.payload, p.retain) {
                            Some(msg) => {
                                let _ = bus_tx.send(DiscoveryMsg::Dante(msg));
                            }
                            None if p.topic.starts_with(dante::DANTE_ROOT) => {
                                eprintln!("⚠️ [DANTE] unreadable message on {} ({} bytes) — dropped", p.topic, p.payload.len());
                            }
                            None => {}
                        }
                    }
                    Ok(_) => {}
                    // rumqttc reconnects on the next poll; without a pause a
                    // broker that is down turns this loop into a spin.
                    Err(_) => {
                        BUS_UP_SINCE.store(0, std::sync::atomic::Ordering::Relaxed);
                        std::thread::sleep(Duration::from_secs(1))
                    }
                }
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

    let (trigger_tx, trigger_rx): (Sender<()>, Receiver<()>) = channel();

    // 1. Start HTTP status page server
    http_server::set_bus(reporter.client_handle());
    http_server::start_http_server(
        Arc::clone(&state),
        Arc::clone(&launcher),
        trigger_tx,
        http_port,
    );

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

    // 4b. Watch this machine's own serial ports and USB bus (sysfs, no /dev).
    let serial_interval = std::env::var("APK_SERIAL_SCAN_SECS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(2)
        .max(1);
    serial::start_watching(tx.clone(), DiscoveryMsg::Serial, Duration::from_secs(serial_interval));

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

                // ── 1. RECORD ALWAYS. The tally, the role and last_seen are
                // what the PTP tab and the liveness reaper read, and they must
                // see every packet.
                let update = {
                    let mut st = state.lock().unwrap();
                    st.record_ptp(&ptp)
                };

                // ── 2. ANNOUNCE ALMOST NEVER. A grandmaster sends eight Syncs a
                // second; two of them put 238 identical lines into a 100-entry
                // activity log between one sweep and the next, so the log of
                // what the engine was DOING held nothing but PTP and everything
                // else had already scrolled out of it. The packets are
                // ephemeral and their value is the aggregate — that the clock is
                // there, what role it plays, how many of each message it has
                // sent — all of which is on the clock entry and on the tab.
                // So: a new clock is news, a clock that changes role is news
                // (a follower that starts syncing has taken over a domain), and
                // the four hundred packets in between are a counter moving.
                if update.is_news() {
                    println!(
                        "🎯 [DISCOVERY] PTP clock {}: domain={}, clock={}, src={}:{} (first {})",
                        if update.is_new { "found" } else { "changed role" },
                        ptp.domain, ptp.clock_identity, ptp.source_ip, ptp.port, ptp.message_type
                    );
                    let mut st = state.lock().unwrap();
                    let role = st
                        .ptp_clocks
                        .get(&format!("{}:{}", ptp.clock_identity, ptp.domain))
                        .map(|c| c.role.clone())
                        .unwrap_or_else(|| "unknown".to_string());
                    st.add_event(
                        "ptp",
                        "ptp",
                        &format!(
                            "PTP clock {} on domain {} is the {} — {} from {}",
                            ptp.clock_identity, ptp.domain, role, ptp.message_type, ptp.source_ip
                        ),
                        json!({"clock": ptp.clock_identity, "domain": ptp.domain,
                               "role": role, "source": ptp.source_ip,
                               "event": if update.is_new { "found" } else { "role_changed" }}),
                    );
                }

                // ── 3. THE RETAINED DOC, ON A CLOCK OF ITS OWN. It says "this
                // exists" and rewriting it eight times a second says nothing a
                // rewrite every 30s does not — but it must keep being written,
                // because a retained topic is how anything not watching this
                // process knows the clock is still there.
                if update.presence_due {
                    reporter.report_presence("ptp", &device_id, Some(&ptp.source_ip));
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

            DiscoveryMsg::Serial(scan) => {
                let port_names: Vec<String> = scan.ports.iter().map(|p| p.name.clone()).collect();
                let changes = state.lock().unwrap().record_serial(scan);

                for p in &changes.plugged_ports {
                    println!("🔌 [SERIAL] port present: {}", state::serial_label(p));
                    reporter.report_presence(serial::SERVICE, &state::topic_segment(&state::serial_port_key(p)), None);
                }
                for d in &changes.plugged_usb {
                    reporter.report_presence("usb", &state::topic_segment(&d.key), None);
                }
                for rec in &changes.deaths {
                    println!("🔌 [SERIAL] unplugged: {}", rec.label);
                    reporter.report_death(rec);
                    if let Some(service) = &rec.orphaned_service {
                        if let Some(ev) = launcher.lock().unwrap().on_source_death(service, &format!("last serial port unplugged: {}", rec.label)) {
                            reporter.publish_lifecycle(&ev.service_name, &ev.container_name, ev.action, &ev.reason);
                            state.lock().unwrap().add_event(
                                "launcher",
                                &ev.service_name,
                                &format!("Executed container {} ({})", ev.container_name, ev.reason),
                                json!({"service": ev.service_name, "action": ev.action}),
                            );
                        }
                    }
                }

                // A PORT PRESENT IS THE TRAFFIC. Every scan that finds one keeps
                // Plugin-SERIAL_COM up (and raises it if it is not); a machine
                // with no ports never starts it.
                if !port_names.is_empty() {
                    let ev_opt = launcher
                        .lock()
                        .unwrap()
                        .on_traffic_seen(serial::SERVICE, &format!("serial port(s) present: {}", port_names.join(", ")));
                    if let Some(ev) = ev_opt {
                        reporter.publish_lifecycle(&ev.service_name, &ev.container_name, ev.action, &ev.reason);
                        let plugins = launcher.lock().unwrap().status_snapshot();
                        let mut st = state.lock().unwrap();
                        st.plugins = plugins;
                        st.add_event("launcher", serial::SERVICE, &format!("Auto-launched container {} triggered by {}", ev.container_name, ev.reason), json!({"service": ev.service_name, "action": ev.action}));
                    }
                }

                if !changes.is_empty() {
                    let counters = state.lock().unwrap().get_counters();
                    reporter.publish_counters(&counters);
                }
            }

            DiscoveryMsg::Ping(host) => {
                state.lock().unwrap().record_ping(host);
            }
            DiscoveryMsg::VisaBus(msg) => {
                state.lock().unwrap().record_visa_bus(msg);
            }
            DiscoveryMsg::MidiBus(msg) => {
                state.lock().unwrap().record_midi_bus(msg);
            }
            DiscoveryMsg::RavennaBus(msg) => {
                state.lock().unwrap().record_ravenna_bus(msg);
            }
            DiscoveryMsg::PtpBus(leaf) => {
                state.lock().unwrap().record_ptp_bus(leaf);
            }
            DiscoveryMsg::Capture(topic, payload, retained) => {
                let mut st = state.lock().unwrap();
                capture::record(&mut st.capture_tree, &topic, &payload, retained, state::now_secs());
            }

            DiscoveryMsg::Dante(msg) => {
                let outcome = {
                    let mut st = state.lock().unwrap();
                    st.record_dante(msg)
                };
                if let Some(details) = outcome.announce {
                    println!("🎛️  [DANTE] {}", details);
                }
                // A LIVE word from the controller about a device that is here
                // keeps Plugin-DANTE's idle timer honest — it is serving. It is
                // a TOUCH, never a launch: the words come from the plugin
                // itself, and a message that could start its own author would
                // let a stale publish resurrect a container the supervisor has
                // just buried. Launching stays with the wire (mDNS).
                if outcome.evidence {
                    launcher.lock().unwrap().touch("dante");
                }
                // The flow tree follows every snapshot and routing change;
                // the diff publishes only what changed and erases what went.
                let flow_pubs = state.lock().unwrap().dante_flow_publications();
                reporter.publish_dante_flows(&flow_pubs);
                let counters = state.lock().unwrap().get_counters();
                reporter.publish_counters(&counters);
            }

            DiscoveryMsg::TrustRevoked(_) => {
                // The whole bench re-verifies: the hunter revokes on its side.
                reporter.publish_visa_rescan();
            }

            DiscoveryMsg::Tick => {
                // Heartbeat & status
                reporter.publish_heartbeat();
                update_health_stamp();

                // Plugin-MIDI describing real hardware is serving: a TOUCH,
                // never a launch (see the Dante arm). Midi Through alone is
                // the kernel's loopback, always there, and is not a reason.
                if state.lock().unwrap().midi_hardware_present() {
                    launcher.lock().unwrap().touch("midi");
                }
                // Streams restated inside their TTL: Plugin-RAVENNA is serving.
                // mDNS says a steady device once, so the wire alone would let
                // the reaper stop it while the streams are still up.
                if state.lock().unwrap().ravenna_live_streams(state::now_secs()) > 0 {
                    launcher.lock().unwrap().touch("ravenna");
                }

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
                // A Dante death erased its flow topics above; the summary
                // (and any flow the death did not own) still has to follow.
                if deaths.iter().any(|d| d.kind == "dante") {
                    let flow_pubs = state.lock().unwrap().dante_flow_publications();
                    reporter.publish_dante_flows(&flow_pubs);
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

                // 3a. ALWAYS-ON LISTENERS. On an AES67 bench PTP and SAP are
                //     the two things worth hearing the instant they arrive, and
                //     a listener idled out cannot hear the packet that would
                //     have raised it. Refreshed every tick like traffic, so the
                //     reaper never takes them and a death still gets its grave.
                for service in std::env::var("APK_ALWAYS_ON_PLUGINS")
                    .unwrap_or_else(|_| "ptp,sap".to_string())
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let ev_opt = launcher.lock().unwrap().on_traffic_seen(service, "always on (APK_ALWAYS_ON_PLUGINS)");
                    if let Some(ev) = ev_opt {
                        reporter.publish_lifecycle(&ev.service_name, &ev.container_name, ev.action, &ev.reason);
                        state.lock().unwrap().add_event("launcher", service, &format!("Launched always-on container {}", ev.container_name), json!({"service": ev.service_name, "action": ev.action}));
                    }
                }

                // 3b. A MIDI device in the kernel is MIDI traffic: raise the
                //     bridge (or keep it up). A launch through the grave like
                //     any other wire; the plugin never raises itself.
                let midi = midi_devices_present();
                if !midi.is_empty() {
                    let ev_opt = launcher.lock().unwrap().on_traffic_seen("midi", &format!("ALSA MIDI device present: {}", midi.join(", ")));
                    if let Some(ev) = ev_opt {
                        reporter.publish_lifecycle(&ev.service_name, &ev.container_name, ev.action, &ev.reason);
                        state.lock().unwrap().add_event("launcher", "midi", &format!("Auto-launched container {} triggered by {}", ev.container_name, ev.reason), json!({"service": ev.service_name, "action": ev.action}));
                    }
                }

                // 4. Check for idle plugins to reap — quiet is not dead, so
                //    these are stopped politely and kept on disk.
                //    NOT WHILE THE BUS IS DOWN OR JUST BACK: quiet then is the
                //    broker's, not the plugin's.
                let bus_since = BUS_UP_SINCE.load(std::sync::atomic::Ordering::Relaxed);
                let bus_steady = bus_since != 0 && state::now_secs().saturating_sub(bus_since) >= BUS_GRACE_SECS;
                let stopped = if bus_steady { launcher.lock().unwrap().reap_idle() } else { Vec::new() };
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
