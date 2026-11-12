// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The live-socket test of the whole server, end to end.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use super::context::Ctx;
use super::server;
use crate::launcher::Launcher;
use crate::state::DiscoveryState;
use std::sync::mpsc::channel;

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
            ..Default::default()
        });
    }

    // Bind on OS-allocated port
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
    let port = listener.local_addr().unwrap().port();

    // A launcher the GET tests never reach into — the kick route is not
    // exercised here, so a bare supervisor with a dummy compose is enough.
    let launcher = Arc::new(Mutex::new(Launcher::with_grave(
        std::path::PathBuf::from("/nonexistent/docker-compose.yml"),
        300,
        30,
    )));
    let ctx = Ctx { state: Arc::clone(&state), launcher, trigger_tx: trigger_tx.clone() };
    thread::spawn(move || server::serve(listener, ctx));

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

    // 3b. GET /api/dante — the shape, even before the controller speaks.
    let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect GET /api/dante");
    stream.write_all(b"GET /api/dante HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
    let mut resp = String::new();
    stream.read_to_string(&mut resp).unwrap();
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "got: {resp}");
    let body = resp.split("\r\n\r\n").nth(1).unwrap_or("");
    let v: serde_json::Value = serde_json::from_str(body).expect("json");
    assert!(v["devices"].is_array());
    assert!(v["routing"].is_array());
    assert_eq!(v["routing_source"], "none");
    assert_eq!(v["controller"]["container"], "Plugin-DANTE");
    assert!(v["flows"].is_array(), "flows ride on /api/dante too");

    // 3c. GET /api/dante/flows — every flow, channels nested; empty here.
    let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect GET /api/dante/flows");
    stream.write_all(b"GET /api/dante/flows HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
    let mut resp = String::new();
    stream.read_to_string(&mut resp).unwrap();
    assert!(resp.starts_with("HTTP/1.1 200 OK"), "got: {resp}");
    let body = resp.split("\r\n\r\n").nth(1).unwrap_or("");
    let v: serde_json::Value = serde_json::from_str(body).expect("json");
    assert_eq!(v, serde_json::json!([]));

    // 4. Test POST /api/scan (Trigger sweep)
    let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect POST /api/scan");
    stream.write_all(b"POST /api/scan HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
    let mut resp = String::new();
    stream.read_to_string(&mut resp).unwrap();
    assert!(resp.starts_with("HTTP/1.1 200 OK"));
    assert!(resp.contains("sweep_triggered"));
    assert!(trigger_rx.try_recv().is_ok());
    // AND IT REVOKED ALL TRUST: nothing is online until it answers again,
    // and the circling loop is told to reset the scanner and the hunter.
    {
        let st = state.lock().unwrap();
        assert!(st.revoke_pending, "the circling loop must pick the revocation up");
        assert!(st.devices.values().all(|d| !d.is_online));
        assert_eq!(st.get_counters().online_devices, 0);
        assert!(st.events.iter().any(|e| e.summary.starts_with("trust revoked for")));
    }

    // 5. POST /api/resurrect with an id nothing has died under. 404 AND a
    //    sentence: a page can be looking at a graveyard another tab has
    //    already emptied, and "not found" is the honest answer to that.
    let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect POST /api/resurrect");
    stream
        .write_all(
            b"POST /api/resurrect HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: 18\r\nConnection: close\r\n\r\n{\"id\": \"nothing\"}",
        )
        .unwrap();
    let mut resp = String::new();
    stream.read_to_string(&mut resp).unwrap();
    assert!(resp.starts_with("HTTP/1.1 404 Not Found"), "got: {resp}");
    assert!(resp.contains("\"resurrected\":false"));
    assert!(resp.contains("graveyard"));
    // NOTHING WAS SWEPT. A sweep is only for a row that actually came back.
    assert!(trigger_rx.try_recv().is_err());

    // 6. …and with no id at all, which is a 400 rather than a probe of "".
    let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect POST /api/resurrect bare");
    stream
        .write_all(b"POST /api/resurrect HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut resp = String::new();
    stream.read_to_string(&mut resp).unwrap();
    assert!(resp.starts_with("HTTP/1.1 400 Bad Request"), "got: {resp}");

    // 7. POST /api/visa/refresh — an id no instrument has is a 404 with a
    //    sentence, and a serial instrument is never probed from here: it
    //    is handed to the VISA agent, which this test server has no bus to
    //    reach, so it says 503 rather than claiming it was passed on.
    let post = |body: &str| {
        let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect POST /api/visa/refresh");
        stream
            .write_all(format!(
                "POST /api/visa/refresh HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            ).as_bytes())
            .unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        resp
    };
    let resp = post(r#"{"id": "nothing"}"#);
    assert!(resp.starts_with("HTTP/1.1 404 Not Found"), "got: {resp}");
    assert!(resp.contains("no instrument with id"));
    {
        // Proven NOW: a record whose proof is long past is not an instrument
        // on the table any more (state/wires/reported.rs).
        let t = "APK.audio/Discovery/visa/visa:ASRL-dev-ttyUSB0::INSTR";
        let rec = r#"{"schemaVersion":1,"protocol":"visa","deviceId":"visa:ASRL-dev-ttyUSB0::INSTR","deviceClass":"DMM",
            "make":"HEWLETT-PACKARD","model":"34401A","address":"ASRL/dev/ttyUSB0::INSTR","rawIdn":"HEWLETT-PACKARD,34401A,0,11-5-3",
            "status":"identified","firstSeen":"2026-10-31T10:00:00.000Z","lastSeen":"2026-10-31T10:00:00.000Z",
            "extra":{"visa":{"resource":"ASRL/dev/ttyUSB0::INSTR","port":"/dev/ttyUSB0","usbSerial":"EGCQb2A8J14"}}}"#;
        let proof = format!(r#"{{"verifiedAt":"{}","by":"visa"}}"#,
            apkaudio_contracts::time::iso_from_unix_ms(crate::state::now_secs() as i64 * 1000));
        let mut st = state.lock().unwrap();
        st.agents.pulse("visa", crate::state::now_secs());
        let _ = st.record_discovery(crate::discovery_bus::classify(&format!("{t}/record"), rec.as_bytes()).unwrap());
        let _ = st.record_discovery(crate::discovery_bus::classify(&format!("{t}/verified"), proof.as_bytes()).unwrap());
    }
    let resp = post(r#"{"id": "usb:EGCQb2A8J14"}"#);
    assert!(resp.starts_with("HTTP/1.1 503 Service Unavailable"), "got: {resp}");
    assert!(resp.contains("no bus connection"));

    // 8. POST /api/visa/ear-proof — the card's Yes / No for a listen-only
    //    unit. Nothing asked: 404. A bad answer: 400. An earlier ask: 409.
    //    The open ask, with no bus here: 503, never claimed as said.
    let ear = |body: &str| {
        let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connect POST /api/visa/ear-proof");
        stream
            .write_all(format!(
                "POST /api/visa/ear-proof HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            ).as_bytes())
            .unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        resp
    };
    let r3235 = "TCPIP0::44.44.44.222::gpib7,10::INSTR";
    let resp = ear(&format!(r#"{{"resource": "{r3235}", "heard": "yes"}}"#));
    assert!(resp.starts_with("HTTP/1.1 404 Not Found"), "got: {resp}");
    {
        let doc = serde_json::json!({"resource": "TCPIP::44.44.44.222::gpib7,10::INSTR", "status": "declared",
            "ear_check": {"asked_at": 100, "command": "OPEN 000-999", "question": "Did you hear it?"}});
        let mut st = state.lock().unwrap();
        crate::capture::record(&mut st.capture_tree, "APK.audio/System/Protocols/visa/Device/Router/3235/Dev710",
                               doc.to_string().as_bytes(), true, 1);
    }
    let resp = ear(&format!(r#"{{"resource": "{r3235}", "heard": "maybe"}}"#));
    assert!(resp.starts_with("HTTP/1.1 400 Bad Request"), "got: {resp}");
    let resp = ear(&format!(r#"{{"resource": "{r3235}", "heard": "yes", "asked_at": "99"}}"#));
    assert!(resp.starts_with("HTTP/1.1 409 Conflict") && resp.contains("stale"), "got: {resp}");
    let resp = ear(&format!(r#"{{"resource": "{r3235}", "heard": "yes", "asked_at": "100"}}"#));
    assert!(resp.starts_with("HTTP/1.1 503 Service Unavailable") && resp.contains("no bus connection"), "got: {resp}");
}
