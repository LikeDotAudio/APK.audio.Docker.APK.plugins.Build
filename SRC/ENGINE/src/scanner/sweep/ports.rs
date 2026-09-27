// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The threaded /24 port sweep.

use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::scanner::vxi11::rpc::{check_vxi11_tcp, check_vxi11_udp};

pub(super) fn sweep_subnet_ports(prefix: &str, ports: &[u16]) -> Vec<String> {
    let mut handles = Vec::new();
    let responsive = Arc::new(Mutex::new(Vec::new()));

    // Chunk 1..254 into 50 concurrent worker threads
    let ips: Vec<String> = (1..255).map(|i| format!("{}{}", prefix, i)).collect();
    let chunk_size = (ips.len() + 49) / 50;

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
                            if TcpStream::connect_timeout(&socket_addr, Duration::from_millis(80)).is_ok() {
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
