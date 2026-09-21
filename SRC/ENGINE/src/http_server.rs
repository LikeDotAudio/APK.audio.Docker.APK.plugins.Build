// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Lightweight embedded HTTP status server and JSON API for APK Discovery Engine.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::state::{iso_now, DiscoveryState};

const STATUS_HTML: &str = include_str!("status.html");

/// Start the HTTP server in a background thread.
pub fn start_http_server(
    state: Arc<Mutex<DiscoveryState>>,
    trigger_tx: Sender<()>,
    port: u16,
) {
    let bind_addr = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = match TcpListener::bind(bind_addr) {
        Ok(l) => {
            println!("🌐 [HTTP-STATUS] Discovery Status Dashboard listening on http://0.0.0.0:{port}/");
            l
        }
        Err(e) => {
            eprintln!("⚠️ [HTTP-STATUS] Failed to bind HTTP server on 0.0.0.0:{port}: {e}");
            return;
        }
    };

    thread::Builder::new()
        .name("discovery-http".to_string())
        .spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(client) => {
                        let state = Arc::clone(&state);
                        let trigger_tx = trigger_tx.clone();
                        thread::spawn(move || {
                            handle_client(client, state, trigger_tx);
                        });
                    }
                    Err(e) => {
                        eprintln!("⚠️ [HTTP-STATUS] Accept error: {e}");
                    }
                }
            }
        })
        .expect("spawn discovery-http");
}

fn handle_client(mut stream: TcpStream, state: Arc<Mutex<DiscoveryState>>, trigger_tx: Sender<()>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let mut buf = [0u8; 4096];
    let n = match stream.read(&mut buf) {
        Ok(n) if n > 0 => n,
        _ => return,
    };

    let req_str = String::from_utf8_lossy(&buf[..n]);
    let first_line = match req_str.lines().next() {
        Some(l) => l,
        None => return,
    };

    let parts: Vec<&str> = first_line.split_whitespace().collect();
    if parts.len() < 2 {
        return;
    }

    let method = parts[0];
    let full_path = parts[1];
    let path = full_path.split('?').next().unwrap_or("/");
    let query = full_path.split('?').nth(1).unwrap_or("");

    // Check Accept header
    let wants_json = req_str.lines().any(|l| {
        let l_lower = l.to_lowercase();
        l_lower.starts_with("accept:") && l_lower.contains("application/json")
    }) || query.contains("format=json");

    if method == "OPTIONS" {
        send_response(&mut stream, 204, "No Content", "text/plain", "");
        return;
    }

    match (method, path) {
        ("GET", "/") | ("GET", "/status") | ("GET", "/index.html") => {
            if wants_json {
                let json_data = {
                    let st = state.lock().unwrap();
                    st.status_snapshot_json().to_string()
                };
                send_response(&mut stream, 200, "OK", "application/json; charset=utf-8", &json_data);
            } else {
                send_response(&mut stream, 200, "OK", "text/html; charset=utf-8", STATUS_HTML);
            }
        }

        ("GET", "/api/status") => {
            let json_data = {
                let st = state.lock().unwrap();
                st.status_snapshot_json().to_string()
            };
            send_response(&mut stream, 200, "OK", "application/json; charset=utf-8", &json_data);
        }

        ("GET", "/api/devices") => {
            let json_data = {
                let st = state.lock().unwrap();
                let mut dev_list: Vec<_> = st.devices.values().cloned().collect();
                dev_list.sort_by(|a, b| b.last_seen.cmp(&a.last_seen));
                serde_json::to_string(&dev_list).unwrap_or_else(|_| "[]".to_string())
            };
            send_response(&mut stream, 200, "OK", "application/json; charset=utf-8", &json_data);
        }

        ("GET", "/api/looking-for") => {
            let json_data = {
                let st = state.lock().unwrap();
                serde_json::to_string(&st.get_what_looking_for()).unwrap_or_else(|_| "{}".to_string())
            };
            send_response(&mut stream, 200, "OK", "application/json; charset=utf-8", &json_data);
        }

        ("GET", "/api/deaths") | ("GET", "/api/graveyard") => {
            let json_data = {
                let st = state.lock().unwrap();
                serde_json::to_string(&st.deaths).unwrap_or_else(|_| "[]".to_string())
            };
            send_response(&mut stream, 200, "OK", "application/json; charset=utf-8", &json_data);
        }

        ("GET", "/api/events") => {
            let json_data = {
                let st = state.lock().unwrap();
                serde_json::to_string(&st.events).unwrap_or_else(|_| "[]".to_string())
            };
            send_response(&mut stream, 200, "OK", "application/json; charset=utf-8", &json_data);
        }

        ("POST", "/api/scan") | ("POST", "/api/sweep") => {
            let _ = trigger_tx.send(());
            let resp = serde_json::json!({
                "status": "sweep_triggered",
                "timestamp": iso_now(),
            });
            send_response(&mut stream, 200, "OK", "application/json; charset=utf-8", &resp.to_string());
        }

        _ => {
            let body = "{\"error\": \"Not Found\", \"code\": 404}";
            send_response(&mut stream, 404, "Not Found", "application/json; charset=utf-8", body);
        }
    }
}

fn send_response(
    stream: &mut TcpStream,
    status_code: u16,
    status_text: &str,
    content_type: &str,
    body: &str,
) {
    let content_len = body.len();
    let resp = format!(
        "HTTP/1.1 {status_code} {status_text}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {content_len}\r\n\
         Connection: close\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
         Access-Control-Allow-Headers: Content-Type, Accept\r\n\
         \r\n\
         {body}"
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn test_html_template_contains_key_elements() {
        assert!(STATUS_HTML.contains("APK.audio"));
        assert!(STATUS_HTML.contains("Discovery Engine Status"));
        assert!(STATUS_HTML.contains("Discovered Devices (Found)"));
        assert!(STATUS_HTML.contains("What It Is Looking For"));
        assert!(STATUS_HTML.contains("Supervised Plugins"));
        assert!(STATUS_HTML.contains("Wire Listeners (mDNS / PTP / SAP)"));
        assert!(STATUS_HTML.contains("Sweep Network Now"));
        assert!(STATUS_HTML.contains("Graveyard (Died)"));
        assert!(STATUS_HTML.contains("livenessCell"));
    }

    #[test]
    fn test_what_looking_for_json() {
        let (_tx, _rx) = channel::<()>();
        let state = Arc::new(Mutex::new(DiscoveryState::new(
            8120,
            "127.0.0.1".to_string(),
            1883,
            30,
            300,
            120,
            "docker-compose.yml".to_string(),
        )));
        let st = state.lock().unwrap();
        let looking = st.get_what_looking_for();
        assert_eq!(looking.active_circler.interval_secs, 30);
        assert!(looking.active_circler.probed_ports.iter().any(|p| p.port == 5025));
        assert!(looking.passive_sniffers.iter().any(|s| s.protocol == "ptp"));
        assert!(looking.supervised_plugins.iter().any(|p| p.service_name == "dante"));
    }

    #[test]
    fn test_live_http_server_endpoints() {
        let (trigger_tx, trigger_rx) = channel::<()>();
        let state = Arc::new(Mutex::new(DiscoveryState::new(
            0,
            "127.0.0.1".to_string(),
            1883,
            30,
            300,
            120,
            "docker-compose.yml".to_string(),
        )));

        // Add a dummy device to state
        {
            let mut st = state.lock().unwrap();
            st.record_device(crate::scanner::DiscoveredDevice {
                id: "test-scope-1".to_string(),
                ip: "192.168.1.100".to_string(),
                port: 5025,
                protocol: "visa".to_string(),
                family: "Scope".to_string(),
                make: "Keysight".to_string(),
                model: "DSO-X 2002A".to_string(),
                serial: "MY12345678".to_string(),
                firmware: "02.41".to_string(),
                raw_idn: "KEYSIGHT TECHNOLOGIES,DSO-X 2002A,MY12345678,02.41".to_string(),
                resource: "TCPIP0::192.168.1.100::5025::SOCKET".to_string(),
                status: "identified".to_string(),
                is_online: true,
                first_seen: 1000,
                last_seen: 2000,
            });
        }

        // Bind on OS-allocated port
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
        let port = listener.local_addr().unwrap().port();

        let s_clone = Arc::clone(&state);
        let t_clone = trigger_tx.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                if let Ok(client) = stream {
                    let st = Arc::clone(&s_clone);
                    let tt = t_clone.clone();
                    thread::spawn(move || {
                        handle_client(client, st, tt);
                    });
                }
            }
        });

        // 1. Test GET / (HTML)
        let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect GET /");
        stream.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK"));
        assert!(resp.contains("Content-Type: text/html"));
        assert!(resp.contains("Discovery Engine Status"));

        // 2. Test GET /api/status (JSON)
        let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect GET /api/status");
        stream.write_all(b"GET /api/status HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK"));
        assert!(resp.contains("Content-Type: application/json"));
        assert!(resp.contains("DSO-X 2002A"));
        assert!(resp.contains("what_looking_for"));

        // 3. Test GET /api/deaths (graveyard, empty until something dies)
        let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect GET /api/deaths");
        stream.write_all(b"GET /api/deaths HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK"));
        assert!(resp.trim_end().ends_with("[]"));

        // 4. Test POST /api/scan (Trigger sweep)
        let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect POST /api/scan");
        stream.write_all(b"POST /api/scan HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK"));
        assert!(resp.contains("sweep_triggered"));
        assert!(trigger_rx.try_recv().is_ok());
    }
}
