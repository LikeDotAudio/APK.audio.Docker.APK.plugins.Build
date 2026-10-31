// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! One raw HTTP/1.1 request over the Docker socket, its body dechunked.
//!
//! ONLY ON A BARE HOST. In the stack the engine mounts no Docker socket at
//! all (Dockers golden rule, law 9: DockTor is the only holder), so the
//! socket path does not exist and [`docker_request`] asks DockTor over the
//! bus instead (bus.rs). Run bare on a host (`cargo run`), the daemon's own
//! socket is there and is used directly.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::OnceLock;
use std::time::Duration;

/// `APK_DOCKER_SOCKET`, else `/var/run/docker.sock`.
pub(super) fn docker_socket() -> &'static str {
    static PATH: OnceLock<String> = OnceLock::new();
    PATH.get_or_init(|| {
        std::env::var("APK_DOCKER_SOCKET")
            .ok()
            .filter(|p| !p.trim().is_empty())
            .unwrap_or_else(|| "/var/run/docker.sock".to_string())
    })
}

/// Which way Docker is reached from here, said once at start-up (audit
/// 2026-10-30): the stack's way is DockTor over the bus; the socket is the ONE
/// exception, for a bare-host `cargo run` where the daemon's socket exists.
pub(super) fn route() -> String {
    if std::path::Path::new(docker_socket()).exists() {
        format!("the Docker socket {} directly (bare-host run — the stack mounts none)", docker_socket())
    } else {
        "DockTor over the bus (no Docker socket here, as in the stack)".to_string()
    }
}

/// One Docker call: the socket when this process can see one, else DockTor
/// over the bus. `None` when nobody answered.
pub(super) fn docker_request(method: &str, path: &str) -> Option<(u16, String)> {
    if std::path::Path::new(docker_socket()).exists() {
        docker_socket_request(method, path, None)
    } else {
        super::bus::request(method, path)
    }
}

pub(super) fn docker_socket_request(method: &str, path: &str, body: Option<&str>) -> Option<(u16, String)> {
    let mut stream = UnixStream::connect(docker_socket()).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(4)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(4)));

    let content_len = body.map_or(0, |b| b.len());
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Length: {content_len}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{}",
        body.unwrap_or("")
    );
    stream.write_all(req.as_bytes()).ok()?;

    let mut resp = String::new();
    stream.read_to_string(&mut resp).ok()?;

    let status = resp
        .lines()
        .next()?
        .split_whitespace()
        .nth(1)?
        .parse::<u16>()
        .ok()?;

    let (head, body_part) = resp.split_once("\r\n\r\n").unwrap_or((resp.as_str(), ""));
    // ⚠️ DOCKER 29 CHUNKS ITS JSON. Read raw, the body began `1a47\r\n{"Id":…`,
    // serde refused it, and inspect_container() reported every live plugin as
    // "absent" — so the watchdog logged a death per tick, "relaunched" a
    // container that was already up, and never adopted the rest.
    let chunked = head.lines().any(|l| {
        let l = l.to_ascii_lowercase();
        l.starts_with("transfer-encoding:") && l.contains("chunked")
    });
    let body = if chunked { dechunk(body_part) } else { body_part.to_string() };
    Some((status, body))
}

/// An HTTP/1.1 chunked body, joined. Stops at the zero-size chunk, or at the
/// first malformed size line with whatever was read before it.
pub(super) fn dechunk(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some((size_line, after)) = rest.split_once("\r\n") {
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let size = match usize::from_str_radix(size_hex, 16) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_dechunk_joins_a_chunked_docker_body() {
        let raw = "5\r\n{\"Id\"\r\n7\r\n:\"abc\"}\r\n0\r\n\r\n";
        assert_eq!(dechunk(raw), "{\"Id\":\"abc\"}");
        assert_eq!(dechunk("0\r\n\r\n"), "");
    }
}
