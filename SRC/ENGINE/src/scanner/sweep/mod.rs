// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Phase 2: gathering candidate addresses and probing the unknown ones.

mod ports;

use std::net::{TcpStream, ToSocketAddrs};
use std::thread;
use std::time::Duration;

use crate::net_utils::{is_ignored_ip, list_host_ips, read_arp_macs};
use crate::state::now_secs;

use super::arp::parse_arp_table;
use super::device::ScannerEvent;
use super::gpib::walk::enumerate_gpib_bus;
use super::probe::tcp_idn::{probe_http_lxi, probe_scpi};
use super::store::Scanner;
use super::vxi11::link::{probe_vxi11_outcome, LinkOutcome};
use super::vxi11::rpc::{check_vxi11_tcp, check_vxi11_udp};
use ports::sweep_subnet_ports;

impl Scanner {
    /// Phase 2: Full scan on things it does not know.
    ///
    /// `heard` is every address PLUGIN.PING has had an answer from within
    /// PING_TTL_SECS (the engine's `ping_hosts`): the hosts that are up, as
    /// found by the one container that holds NET_RAW for it (see arp.rs).
    pub fn scan_unknown(&mut self, heard: &[String]) -> Vec<ScannerEvent> {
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

        // The configured /24s beyond the host's own (config.ini [sweep]).
        for p in super::subnets::configured() {
            if !prefixes.contains(p) {
                prefixes.push(p.clone());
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

        // Configurable subnets or explicit IPs via environment
        let mut explicit_ips = Vec::new();
        if let Ok(env_subnets) = std::env::var("APK_DISCOVERY_SUBNETS") {
            for sub in env_subnets.split(',') {
                let s = sub.trim();
                if !s.is_empty() {
                    if let Ok(_ip) = s.parse::<std::net::Ipv4Addr>() {
                        explicit_ips.push(s.to_string());
                    } else {
                        let p = if s.ends_with('.') { s.to_string() } else { format!("{}.", s) };
                        if !prefixes.contains(&p) {
                            prefixes.push(p);
                        }
                    }
                }
            }
        }

        // Every host PLUGIN.PING has heard from (see the doc comment).
        for ip in heard {
            if !is_ignored_ip(ip) && !candidate_ips.contains(ip) {
                candidate_ips.push(ip.clone());
            }
        }

        // Sweep instrument ports across all subnets (including VXI-11 portmapper 111).
        // ⚠️ ONE THREAD PER SUBNET, BECAUSE THIS LOOP USED TO BE SERIAL AND THAT
        //    IS WHY THE FIRST SWEEP NEVER FINISHED. The arithmetic, measured on
        //    this bench: eleven prefixes (today's count) × 254 addresses, and an address that
        //    answers NOTHING costs the full set of timeouts — 200ms on the UDP
        //    portmapper, 300ms connect plus 500ms read on the TCP one, then six
        //    TCP ports at 80ms — about 1.5s. sweep_subnet_ports spreads 254
        //    addresses over 50 threads, so six per thread, so ~9s for ONE
        //    prefix. Serially that is ~98s a pass against a 30s interval, and
        //    `st.devices` is only written when a pass ENDS: the Discovered
        //    Devices tab therefore sat at 0 not because devices were lost but
        //    because the first pass had not finished yet.
        //    Concurrently it is the slowest prefix, not their sum — ~9s.
        // WHY NOT DROP THE SUBNETS INSTEAD: ten of the eleven are not on any
        // interface of this host, and that is deliberate — a bench is not only
        // what its NICs are numbered for, and 192.168.32. holds gear that
        // announces here. Narrowing the list would trade a cost problem for a
        // coverage one. The list is config.ini's `[sweep] candidate_subnets`;
        // widen it there, or with APK_DISCOVERY_SUBNETS at run time.
        // THREAD COUNT IS BOUNDED BY THE PREFIX LIST, which is a handful of
        // entries; each spawns the same 50 workers it always did, and every one
        // of them spends its life blocked on a socket timeout rather than
        // running.
        {
            let sweep_ports = [111u16, 1024, 5025, 5555, 80, 4880];
            let mut sweepers = Vec::with_capacity(prefixes.len());
            for prefix in &prefixes {
                let prefix = prefix.clone();
                let ports = sweep_ports.to_vec();
                sweepers.push(thread::spawn(move || sweep_subnet_ports(&prefix, &ports)));
            }
            // Joined in order, so the candidate list keeps the prefix ordering
            // it had when this was a for-loop — the probe phase below walks it
            // in order and a reordering would silently change which of two
            // addresses for one instrument is identified first.
            for sweeper in sweepers {
                let open_ips = match sweeper.join() {
                    Ok(ips) => ips,
                    // A panicked sweeper loses ITS subnet, not the sweep. The
                    // alternative is one bad interface taking the whole pass
                    // down, which on a discovery engine reads as "no devices".
                    Err(_) => {
                        println!("⚠️ [DISCOVERY-SWEEP] a subnet sweeper panicked; its subnet is skipped this pass");
                        Vec::new()
                    }
                };
                for ip in open_ips {
                    if !is_ignored_ip(&ip) && !candidate_ips.contains(&ip) {
                        candidate_ips.push(ip);
                    }
                }
            }
        }

        // Add explicit IPs and known devices' IPs so they are always evaluated
        for ip in explicit_ips {
            if !is_ignored_ip(&ip) && !candidate_ips.contains(&ip) {
                candidate_ips.push(ip);
            }
        }
        for dev in self.known_devices.values() {
            if !is_ignored_ip(&dev.ip) && !candidate_ips.contains(&dev.ip) {
                candidate_ips.push(dev.ip.clone());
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

        // 3. Probe unknown candidates. The MAC now at each address is stamped
        // on what answers there — the roster keys boxes by it.
        let arp = read_arp_macs();
        for ip in unknown_candidates {
            let mac = arp.get(&ip).cloned().unwrap_or_default();
            // A. Check SCPI on port 5025 or 5555
            let mut scpi_found = probe_scpi(&ip, 5025);
            let mut scpi_port = 5025;
            if scpi_found.is_none() {
                scpi_found = probe_scpi(&ip, 5555);
                scpi_port = 5555;
            }
            if let Some(scpi) = scpi_found {
                let resource = format!("TCPIP0::{}::{}::SOCKET", ip, scpi_port);
                let dev = self.reconcile_or_insert_device(scpi, &ip, scpi_port, &resource, &mac, now);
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
                // Said out loud because the two outcomes below are the
                // difference between "an instrument" and "a gateway with a
                // bench behind it", and when the bus walk finds nothing this
                // line is the only evidence the endpoint was even tried.
                println!("🔌 [VXI-11] endpoint at {}:{} — asking for inst0", ip, vxi_port);
                let refused: Option<i32> = match probe_vxi11_outcome(&ip, vxi_port) {
                    LinkOutcome::Answered(scpi) => {
                        let resource = format!("TCPIP0::{}::INSTR", ip);
                        let dev = self.reconcile_or_insert_device(scpi, &ip, 111, &resource, &mac, now);
                        events.push(ScannerEvent::DeviceDiscovered(dev));
                        continue;
                    }
                    LinkOutcome::Refused(code) => Some(code),
                    // ⚠️ SILENCE IS NOT A GATEWAY. No reply to CREATE_LINK (or
                    //    a link that opened and then said nothing) is a box
                    //    that could not answer this time — not one that told
                    //    us it has a bus behind it. Walking it would only add
                    //    links to a device already failing to carry one (the
                    //    N9340B on a flooded 10 Mbit port, 2026-11-12).
                    LinkOutcome::Silent => {
                        println!(
                            "🔌 [VXI-11] {}:{} did not answer for inst0 (no reply, not a refusal) — not walked as a gateway",
                            ip, vxi_port
                        );
                        None
                    }
                };

                // ── `inst0` DID NOT ANSWER, WHICH IS WHAT A GATEWAY LOOKS LIKE.
                // An instrument that IS the LAN endpoint answers above and this
                // never runs. A LAN/GPIB gateway refuses `inst0` — it is not an
                // instrument — and carries its instruments on a bus behind it.
                // That refusal used to end the probe, and every instrument
                // behind every gateway on this bench was invisible for it.
                // Each one found is a device in its OWN right, at its own VISA
                // resource, reconciled by serial like any other: two 34401As
                // that both report serial `0` stay two devices because their
                // resources differ.
                if let Some(code) = refused {
                    println!(
                        "🔌 [VXI-11] {}:{} refused inst0 (VXI-11 error {}) — that is what a LAN/GPIB gateway does. Walking its bus…",
                        ip, vxi_port, code
                    );
                    for (resource, info) in enumerate_gpib_bus(&ip, vxi_port) {
                        let dev = self.reconcile_or_insert_device(info, &ip, vxi_port, &resource, &mac, now);
                        events.push(ScannerEvent::DeviceDiscovered(dev));
                    }
                }
            }

            // C. Check HTTP LXI on port 80
            if let Some(lxi) = probe_http_lxi(&ip, 80) {
                let resource = format!("TCPIP0::{}::INSTR", ip);
                let dev = self.reconcile_or_insert_device(lxi, &ip, 80, &resource, &mac, now);
                events.push(ScannerEvent::DeviceDiscovered(dev));
            }
        }

        if !events.is_empty() {
            self.save();
        }

        events
    }
}
