// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `*IDN?` over a raw SCPI socket, and an LXI instrument's web-page title.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::scanner::idn::{device_family, ScpiInfo};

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
    if raw.is_empty() || ScpiInfo::is_not_an_identity(&raw) {
        return None;
    }

    Some(ScpiInfo::from_idn(raw))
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
                    family: device_family(model, make),
                });
            }
        }
    }
    None
}
