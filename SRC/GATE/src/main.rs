// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `apk-docker-gate` — the Docker socket, narrowed to what the discovery
//! engine's launcher does.
//!
//! WHY: the engine held `/var/run/docker.sock` itself, and that socket is
//! root on the host to whoever holds it — `POST /containers/create` with a
//! body of its choosing most of all, and the engine built those bodies from a
//! file on a volume it could write. Now the engine holds only this gate's
//! socket (`APK_DOCKER_GATE_SOCKET`, on a volume the two share) and the gate
//! alone holds the daemon's:
//!
//! ```text
//!   GET    /containers/<name>/json            inspect
//!   POST   /containers/<name>/start           start
//!   POST   /containers/<name>/stop?t=<n>      polite stop
//!   POST   /containers/<name>/kill?signal=<S> SIGKILL
//!   DELETE /containers/<name>?force=&v=       execute — the inspect is kept first
//!   POST   /apk/recreate/<name>               raise it again from what was kept
//!   GET    /apk/health                        the daemon answers /_ping
//! ```
//!
//! `<name>` must be `^(Plugin-|APK-|apk-)[A-Za-z0-9_.-]+$` and not the gate
//! itself; every other method, path, query or name is a 403. No request body
//! is accepted at all, so there is no create body to vet: the gate builds it
//! from the inspect it kept, on a volume only it mounts.

mod keep;
mod policy;
mod wire;

use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use policy::Decision;

struct Gate {
    upstream: PathBuf,
    snapshots: PathBuf,
}

fn env_path(key: &str, default: &str) -> PathBuf {
    PathBuf::from(std::env::var(key).ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| default.to_string()))
}

impl Gate {
    fn from_env() -> Self {
        Gate {
            upstream: env_path("APK_DOCKER_UPSTREAM", "/var/run/docker.sock"),
            snapshots: env_path("APK_GATE_SNAPSHOT_DIR", "/var/lib/apkaudio/gate"),
        }
    }

    /// Keep what Docker knows about `name`, just before it is removed.
    fn keep(&self, name: &str) {
        if let Some((200, body)) = wire::call(&self.upstream, "GET", &format!("/containers/{name}/json"), None) {
            let _ = std::fs::create_dir_all(&self.snapshots);
            if let Err(e) = std::fs::write(keep::snapshot_path(&self.snapshots, name), body) {
                eprintln!("⚠️ [GATE] could not keep {name}'s config: {e}");
            }
        }
    }

    /// Raise `name` from its kept inspect: (status, message) for the engine.
    fn recreate(&self, name: &str) -> (u16, String) {
        let Ok(text) = std::fs::read_to_string(keep::snapshot_path(&self.snapshots, name)) else {
            return (404, format!("no kept config for {name}"));
        };
        let Some(body) = serde_json::from_str::<serde_json::Value>(&text).ok().as_ref().and_then(keep::create_body_from_inspect)
        else {
            return (502, format!("the kept config for {name} is not an inspect"));
        };
        match wire::call(&self.upstream, "POST", &format!("/containers/create?name={name}"), Some(&body.to_string())) {
            Some((201, _)) => match wire::call(&self.upstream, "POST", &format!("/containers/{name}/start"), None) {
                Some((204 | 304, _)) => {
                    println!("♻️  [GATE] recreated {name} from its kept config");
                    (204, String::new())
                }
                other => (502, format!("created {name} but start answered {other:?}")),
            },
            Some((code, reply)) => (502, format!("create {name} answered {code}: {}", reply.trim())),
            None => (502, "the daemon did not answer".to_string()),
        }
    }

    fn serve(&self, mut client: UnixStream) {
        let _ = client.set_read_timeout(Some(Duration::from_secs(10)));
        let _ = client.set_write_timeout(Some(Duration::from_secs(10)));
        let Some(req) = wire::read_request(&mut client) else { return };
        if req.content_length > 0 {
            // Read it (up to 1 MiB) so the refusal arrives rather than a reset.
            let mut sink = std::io::Read::take(&mut client, req.content_length.min(1 << 20) as u64);
            let _ = std::io::copy(&mut sink, &mut std::io::sink());
            eprintln!("🚫 [GATE] refused {} {}: a request body ({} bytes)", req.method, req.target, req.content_length);
            return wire::reply(&mut client, 403, "the gate takes no request bodies");
        }
        match policy::decide(&req.method, &req.target) {
            Decision::Deny(why) => {
                eprintln!("🚫 [GATE] refused {why}");
                wire::reply(&mut client, 403, &format!("refused by apk-docker-gate: {why}"));
            }
            Decision::Health => match wire::call(&self.upstream, "GET", "/_ping", None) {
                Some((200, _)) => wire::reply(&mut client, 200, "OK"),
                other => wire::reply(&mut client, 503, &format!("the daemon did not answer /_ping: {other:?}")),
            },
            Decision::Recreate(name) => {
                let (status, message) = self.recreate(&name);
                if status == 204 {
                    let _ = std::io::Write::write_all(
                        &mut client,
                        b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                } else {
                    wire::reply(&mut client, status, &message);
                }
            }
            Decision::Forward { snapshot_first } => {
                if let Some(name) = snapshot_first {
                    self.keep(&name);
                }
                if !wire::forward(&self.upstream, &req.method, &req.target, &mut client) {
                    wire::reply(&mut client, 502, "the daemon did not answer");
                }
            }
        }
    }
}

/// Bind `path` fresh (a socket left by the last run is removed first), owner
/// and group only.
fn bind(path: &Path) -> std::io::Result<UnixListener> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660))?;
    Ok(listener)
}

fn run(gate: Arc<Gate>, listener: UnixListener) {
    for client in listener.incoming().flatten() {
        let gate = Arc::clone(&gate);
        std::thread::spawn(move || gate.serve(client));
    }
}

/// `--health`: ask our own socket for `/apk/health`; exit 0 on 200.
fn health(socket: &Path) -> i32 {
    match wire::call(socket, "GET", "/apk/health", None) {
        Some((200, _)) => 0,
        _ => 1,
    }
}

fn main() {
    let socket = env_path("APK_DOCKER_GATE_SOCKET", "/run/apk-docker/docker.sock");
    if std::env::args().any(|a| a == "--health") {
        std::process::exit(health(&socket));
    }
    let gate = Arc::new(Gate::from_env());
    let listener = match bind(&socket) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("🛑 [GATE] could not listen on {}: {e}", socket.display());
            std::process::exit(1);
        }
    };
    println!(
        "🚪 [GATE] listening on {} for {} (kept configs in {})",
        socket.display(),
        gate.upstream.display(),
        gate.snapshots.display()
    );
    run(gate, listener);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::Mutex;

    /// A Docker that answers the handful of calls the gate makes, chunked
    /// like Docker 29, and records every request line it was sent.
    fn fake_daemon(path: PathBuf, seen: Arc<Mutex<Vec<String>>>) {
        let listener = bind(&path).unwrap();
        std::thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let req = wire::read_request(&mut s).unwrap();
                let mut body = vec![0u8; req.content_length];
                s.read_exact(&mut body).unwrap();
                seen.lock().unwrap().push(format!("{} {} {}", req.method, req.target, String::from_utf8_lossy(&body)));
                let (status, json) = match (req.method.as_str(), req.target.as_str()) {
                    ("GET", "/_ping") => (200, "OK".to_string()),
                    ("GET", t) if t.ends_with("/json") => (200, serde_json::json!({
                        "Config": {"Image": "apk-plugins:local", "Cmd": ["apk-ptp"]},
                        "HostConfig": {"NetworkMode": "host"}, "NetworkSettings": {"Networks": {"host": {}}}
                    }).to_string()),
                    ("POST", t) if t.starts_with("/containers/create") => (201, r#"{"Id":"abc"}"#.to_string()),
                    _ => (204, String::new()),
                };
                let chunked = if json.is_empty() { "0\r\n\r\n".to_string() } else { format!("{:x}\r\n{json}\r\n0\r\n\r\n", json.len()) };
                let _ = write!(s, "HTTP/1.1 {status} X\r\nTransfer-Encoding: chunked\r\n\r\n{chunked}");
            }
        });
    }

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("apk-gate-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_gate_forwards_refuses_keeps_and_recreates() {
        let dir = scratch("e2e");
        let seen = Arc::new(Mutex::new(Vec::new()));
        fake_daemon(dir.join("daemon.sock"), Arc::clone(&seen));
        let gate = Arc::new(Gate { upstream: dir.join("daemon.sock"), snapshots: dir.join("kept") });
        let socket = dir.join("gate.sock");
        let listener = bind(&socket).unwrap();
        std::thread::spawn(move || run(gate, listener));

        // Refused before the daemon hears of it.
        assert_eq!(wire::call(&socket, "GET", "/images/json", None).unwrap().0, 403);
        assert_eq!(wire::call(&socket, "POST", "/containers/create?name=Plugin-PTP", None).unwrap().0, 403);
        assert_eq!(wire::call(&socket, "POST", "/containers/Plugin-PTP/start", Some("{}")).unwrap().0, 403, "no bodies");
        assert!(seen.lock().unwrap().is_empty(), "{:?}", seen.lock().unwrap());

        // Forwarded, chunked answer intact.
        let (status, body) = wire::call(&socket, "GET", "/containers/Plugin-PTP/json", None).unwrap();
        assert_eq!(status, 200);
        assert!(body.contains("apk-plugins:local"));

        // No kept config yet: nothing to raise.
        assert_eq!(wire::call(&socket, "POST", "/apk/recreate/Plugin-PTP", None).unwrap().0, 404);
        // The execute keeps the inspect first…
        assert_eq!(wire::call(&socket, "DELETE", "/containers/Plugin-PTP?force=true&v=true", None).unwrap().0, 204);
        assert!(keep::snapshot_path(&dir.join("kept"), "Plugin-PTP").exists());
        // …so the recreate builds its own create body and starts it.
        assert_eq!(wire::call(&socket, "POST", "/apk/recreate/Plugin-PTP", None).unwrap().0, 204);
        let seen = seen.lock().unwrap().clone();
        let create = seen.iter().find(|l| l.starts_with("POST /containers/create?name=Plugin-PTP")).expect("a create");
        assert!(create.contains("apk-ptp") && create.contains("\"HostConfig\""), "{create}");
        assert!(seen.iter().any(|l| l.starts_with("POST /containers/Plugin-PTP/start")));

        assert_eq!(health(&socket), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
