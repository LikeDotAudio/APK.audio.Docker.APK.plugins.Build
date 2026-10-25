// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! HTTP/1.1 over unix sockets, as little of it as the gate needs: read one
//! request head, answer it, and make the gate's own calls to the daemon.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

/// A request head is never longer than this; the engine's are ~120 bytes.
const MAX_HEAD: usize = 16 * 1024;

pub struct Request {
    pub method: String,
    pub target: String,
    pub content_length: usize,
}

/// Read one request head (the gate takes no bodies — see `serve`).
pub fn read_request(stream: &mut UnixStream) -> Option<Request> {
    let mut head = Vec::with_capacity(256);
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() >= MAX_HEAD || stream.read(&mut byte).ok()? == 0 {
            return None;
        }
        head.push(byte[0]);
    }
    let text = String::from_utf8_lossy(&head);
    let mut lines = text.lines();
    let mut first = lines.next()?.split_whitespace();
    let (method, target) = (first.next()?.to_string(), first.next()?.to_string());
    let content_length = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.trim().parse().ok())
        .unwrap_or(0);
    Some(Request { method, target, content_length })
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Status",
    }
}

/// Answer with `status` and a JSON `{"message": …}` (Docker's error shape).
pub fn reply(stream: &mut UnixStream, status: u16, message: &str) {
    let body = serde_json::json!({ "message": message }).to_string();
    let _ = write!(
        stream,
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        reason(status),
        body.len()
    );
}

fn connect(upstream: &Path) -> Option<UnixStream> {
    let stream = UnixStream::connect(upstream).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    Some(stream)
}

fn request_bytes(method: &str, target: &str, body: Option<&str>) -> String {
    let body = body.unwrap_or("");
    format!(
        "{method} {target} HTTP/1.1\r\nHost: docker\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// Pass one body-less request to the daemon and copy its whole answer back,
/// bytes as they come (chunked or not — the engine dechunks).
pub fn forward(upstream: &Path, method: &str, target: &str, client: &mut UnixStream) -> bool {
    let Some(mut daemon) = connect(upstream) else { return false };
    if daemon.write_all(request_bytes(method, target, None).as_bytes()).is_err() {
        return false;
    }
    std::io::copy(&mut daemon, client).is_ok()
}

/// One call of the gate's own: status and dechunked body.
pub fn call(upstream: &Path, method: &str, target: &str, body: Option<&str>) -> Option<(u16, String)> {
    let mut daemon = connect(upstream)?;
    daemon.write_all(request_bytes(method, target, body).as_bytes()).ok()?;
    let mut resp = String::new();
    daemon.read_to_string(&mut resp).ok()?;
    let status = resp.lines().next()?.split_whitespace().nth(1)?.parse().ok()?;
    let (head, rest) = resp.split_once("\r\n\r\n").unwrap_or((resp.as_str(), ""));
    let chunked = head.lines().any(|l| {
        let l = l.to_ascii_lowercase();
        l.starts_with("transfer-encoding:") && l.contains("chunked")
    });
    Some((status, if chunked { dechunk(rest) } else { rest.to_string() }))
}

/// An HTTP/1.1 chunked body, joined (Docker 29 chunks its JSON).
pub fn dechunk(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some((size_line, after)) = rest.split_once("\r\n") {
        let size = match usize::from_str_radix(size_line.split(';').next().unwrap_or("").trim(), 16) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        match after.get(..size) {
            Some(chunk) => out.push_str(chunk),
            None => {
                out.push_str(after);
                break;
            }
        }
        rest = after.get(size..).unwrap_or("").strip_prefix("\r\n").unwrap_or("");
    }
    out
}
