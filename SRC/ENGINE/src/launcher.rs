// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Dynamic container lifecycle manager for discovered network plugins.
//!
//! Two jobs, and the second one is the merciless half:
//!
//! 1. **Launch** — traffic for a service arrives, its container comes up.
//! 2. **Watchdog** — every tick the real Docker state of every container we
//!    believe is up is read back. A container that exited, vanished, went
//!    unhealthy or is stuck in a restart loop is *dead*: it is SIGKILLed and
//!    force-removed (no graceful stop, no half-running corpse left behind),
//!    and only relaunched once its grave period has passed and its trigger
//!    traffic is still live. Idle is not death — a quiet plugin is stopped
//!    politely by `reap_idle`; a broken one is blown up by `watchdog`.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

const DOCKER_SOCKET: &str = "/var/run/docker.sock";

/// How many restarts inside the watchdog's view before a container counts as
/// crash-looping rather than merely restarting.
const RESTART_LOOP_THRESHOLD: i64 = 3;


/// Everything the supervisor does to Docker, behind one seam.
///
/// The real implementation talks to `/var/run/docker.sock` (falling back to the
/// CLI); tests supply a fake, because a unit test that can `rm -f` a live
/// container is a unit test that will eventually do it.
pub trait Docker: Send + Sync {
    fn inspect(&self, container_name: &str) -> ContainerFacts;
    fn start(&self, compose_file: &Path, service_name: &str, container_name: &str) -> bool;
    /// SIGTERM with grace; container kept.
    fn stop(&self, container_name: &str) -> bool;
    /// SIGKILL then force-remove; nothing kept.
    fn execute(&self, container_name: &str) -> bool;
}

pub struct RealDocker;

impl Docker for RealDocker {
    fn inspect(&self, container_name: &str) -> ContainerFacts {
        inspect_container(container_name)
    }
    fn start(&self, compose_file: &Path, service_name: &str, container_name: &str) -> bool {
        start_container(compose_file, service_name, container_name)
    }
    fn stop(&self, container_name: &str) -> bool {
        stop_container(container_name)
    }
    fn execute(&self, container_name: &str) -> bool {
        execute_container(container_name)
    }
}

#[derive(Debug, Clone)]
pub struct LifecycleEvent {
    pub service_name: String,
    pub container_name: String,
    pub action: &'static str,
    pub reason: String,
}

/// What a hand-kick did — richer than a launch's `Option` so the dashboard can
/// say whether it started the plugin, found it already up, or could not.
pub enum KickOutcome {
    /// Started it just now; carries the lifecycle event to announce.
    Launched(LifecycleEvent),
    /// It was already running (adopted, not restarted).
    AlreadyRunning,
    /// `docker compose up` failed; carries the container name for the message.
    Failed(String),
    /// No such supervised service.
    Unknown,
}

/// What Docker actually says about a container, as opposed to what we hoped.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ContainerFacts {
    pub exists: bool,
    pub running: bool,
    /// created | running | paused | restarting | removing | exited | dead
    pub status: String,
    pub exit_code: i64,
    pub oom_killed: bool,
    pub error: String,
    pub restart_count: i64,
    /// none | starting | healthy | unhealthy
    pub health: String,
    pub finished_at: String,
}

impl ContainerFacts {
    fn gone() -> Self {
        Self {
            exists: false,
            running: false,
            status: "absent".to_string(),
            health: "none".to_string(),
            ..Default::default()
        }
    }

    /// A container Docker is still holding on to, but which is no longer doing
    /// its job. Anything true here earns a SIGKILL and a force-remove.
    pub fn death_reason(&self) -> Option<String> {
        if !self.exists {
            return Some("container vanished from Docker".to_string());
        }
        match self.status.as_str() {
            "exited" => Some(format!(
                "container exited (code {}{}{})",
                self.exit_code,
                if self.oom_killed { ", OOM-killed" } else { "" },
                if self.error.is_empty() {
                    String::new()
                } else {
                    format!(", {}", self.error)
                }
            )),
            "dead" => Some("container in dead state".to_string()),
            "paused" => Some("container paused — not serving".to_string()),
            "removing" => Some("container being removed".to_string()),
            "restarting" if self.restart_count >= RESTART_LOOP_THRESHOLD => Some(format!(
                "restart loop ({} restarts)",
                self.restart_count
            )),
            _ if self.health == "unhealthy" => {
                Some(format!("healthcheck unhealthy ({} restarts)", self.restart_count))
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginStatusSnapshot {
    pub service_name: String,
    pub container_name: String,
    pub is_active: bool,
    pub last_seen_secs_ago: Option<u64>,
    pub uptime_secs: Option<u64>,
    /// Docker's own word on the container, refreshed every watchdog pass.
    pub docker_status: String,
    pub health: String,
    pub restart_count: i64,
    pub exit_code: i64,
    /// How many times this plugin has been killed for being dead.
    pub deaths: u64,
    pub last_death_reason: Option<String>,
    /// Seconds left before a killed plugin may be launched again.
    pub grave_secs_remaining: Option<u64>,
}

#[derive(Debug)]
pub struct PluginTarget {
    pub service_name: String,
    pub container_name: String,
    pub is_active: bool,
    pub last_seen: Option<Instant>,
    pub launched_at: Option<Instant>,
    pub facts: ContainerFacts,
    pub deaths: u64,
    pub last_death_reason: Option<String>,
    /// Set when a container is executed; no relaunch until this passes.
    pub grave_until: Option<Instant>,
}

pub struct Launcher {
    plugins: HashMap<String, PluginTarget>,
    compose_path: PathBuf,
    inactivity_timeout: Duration,
    grave_period: Duration,
    docker: Arc<dyn Docker>,
}

impl Launcher {
    pub fn with_grave(compose_path: PathBuf, inactivity_secs: u64, grave_secs: u64) -> Self {
        Self::with_docker(compose_path, inactivity_secs, grave_secs, Arc::new(RealDocker))
    }

    pub fn with_docker(
        compose_path: PathBuf,
        inactivity_secs: u64,
        grave_secs: u64,
        docker: Arc<dyn Docker>,
    ) -> Self {
        let mut launcher = Self {
            plugins: HashMap::new(),
            compose_path,
            inactivity_timeout: Duration::from_secs(inactivity_secs),
            grave_period: Duration::from_secs(grave_secs),
            docker,
        };

        // Register default plugins
        launcher.register("ptp", "Plugin-PTP");
        launcher.register("sap", "Plugin-SAP");
        launcher.register("dante", "Plugin-DANTE");
        launcher.register("ravenna", "Plugin-RAVENNA");
        launcher.register("nmos", "Plugin-NMOS");
        launcher.register("aes70", "Plugin-AES70");
        launcher.register("appletv", "Plugin-APPLETV");
        launcher.register("chromecast", "Plugin-CHROMECAST");
        launcher.register("printers", "Plugin-PRINTERS");
        launcher.register("midi", "Plugin-MIDI");
        launcher.register("osc", "Plugin-OSC");
        launcher.register("playstation", "Plugin-PLAYSTATION");
        launcher.register("milan", "Plugin-MILAN");
        // Raised by the engine's own sysfs watch (serial.rs), not the LAN: a
        // real serial port present on this machine is its traffic.
        launcher.register("serial_com", "Plugin-SERIAL_COM");
        // NOT PING either: it is an always-on sweep that no wire "touches", and
        // this launcher stops a registered plugin that goes untouched.
        // NOT VISA. It has no container of its own yet — it runs inside the
        // orchestrator in Node-BareMetal (APK:plugin:VISA's README, PLAN-3316.01
        // step 6.5) — so a `Plugin-VISA` target could only ever read "absent",
        // which the page showed as VISA being down while seven instruments were
        // answering. Nor may it point at Node-BareMetal: this launcher STOPS an
        // idle plugin, and idling out the orchestrator takes the bench with it.
        // Register it here the day it gets its own compose service.

        launcher
    }

    pub fn docker(&self) -> Arc<dyn Docker> {
        Arc::clone(&self.docker)
    }

    pub fn register(&mut self, service_name: &str, container_name: &str) {
        let facts = self.docker.inspect(container_name);
        let is_running = facts.running;
        self.plugins.insert(
            service_name.to_string(),
            PluginTarget {
                service_name: service_name.to_string(),
                container_name: container_name.to_string(),
                is_active: is_running,
                last_seen: if is_running { Some(Instant::now()) } else { None },
                launched_at: if is_running { Some(Instant::now()) } else { None },
                facts,
                deaths: 0,
                last_death_reason: None,
                grave_until: None,
            },
        );
    }

    pub fn status_snapshot(&self) -> Vec<PluginStatusSnapshot> {
        let now = Instant::now();
        let mut list = Vec::new();
        for target in self.plugins.values() {
            let last_seen_secs_ago = target.last_seen.map(|t| now.duration_since(t).as_secs());
            let uptime_secs = if target.is_active {
                target.launched_at.map(|t| now.duration_since(t).as_secs())
            } else {
                None
            };
            let grave_secs_remaining = target.grave_until.and_then(|g| {
                if g > now {
                    Some(g.duration_since(now).as_secs())
                } else {
                    None
                }
            });
            list.push(PluginStatusSnapshot {
                service_name: target.service_name.clone(),
                container_name: target.container_name.clone(),
                is_active: target.is_active,
                last_seen_secs_ago,
                uptime_secs,
                docker_status: target.facts.status.clone(),
                health: target.facts.health.clone(),
                restart_count: target.facts.restart_count,
                exit_code: target.facts.exit_code,
                deaths: target.deaths,
                last_death_reason: target.last_death_reason.clone(),
                grave_secs_remaining,
            });
        }
        list.sort_by(|a, b| a.service_name.cmp(&b.service_name));
        list
    }

    /// Invoked whenever network traffic or a device is discovered for this service.
    pub fn on_traffic_seen(&mut self, service_name: &str, detail: &str) -> Option<LifecycleEvent> {
        let docker = Arc::clone(&self.docker);
        let compose_path = self.compose_path.clone();
        let target = self.plugins.get_mut(service_name)?;

        target.last_seen = Some(Instant::now());

        if target.is_active {
            return None;
        }

        // Still in its grave — a plugin we just executed does not come straight back.
        if let Some(until) = target.grave_until {
            if Instant::now() < until {
                return None;
            }
            target.grave_until = None;
        }

        // Someone else already has it up: adopt rather than fight over it.
        let facts = docker.inspect(&target.container_name);
        target.facts = facts.clone();
        if facts.running {
            target.is_active = true;
            target.launched_at = Some(Instant::now());
            return None;
        }

        println!(
            "🚀 [LAUNCHER] Auto-launching plugin '{}' (container: {}) triggered by: {}",
            target.service_name, target.container_name, detail
        );

        if docker.start(&compose_path, &target.service_name, &target.container_name) {
            target.is_active = true;
            target.launched_at = Some(Instant::now());
            target.facts = docker.inspect(&target.container_name);
            return Some(LifecycleEvent {
                service_name: target.service_name.clone(),
                container_name: target.container_name.clone(),
                action: "launched",
                reason: detail.to_string(),
            });
        }

        eprintln!("🛑 [LAUNCHER] Failed to start plugin '{}'", target.service_name);
        target.grave_until = Some(Instant::now() + self.grave_period);
        None
    }

    /// KICK a plugin alive by hand — the dashboard's override of the supervisor.
    ///
    /// `on_traffic_seen` only launches when the wire proves a plugin is wanted,
    /// and even then not while it is in its grave. A kick is a person saying "I
    /// want it up NOW": it ignores the traffic requirement AND clears the grave,
    /// because the human is the trigger. It still ADOPTS a container someone
    /// else already started rather than fighting for it, and it still cannot
    /// invent a service it was never told about. The idle timer is reset so a
    /// kicked plugin is not reaped on the next sweep for having seen no traffic.
    pub fn kick(&mut self, service_name: &str) -> KickOutcome {
        let docker = Arc::clone(&self.docker);
        let compose_path = self.compose_path.clone();
        let Some(target) = self.plugins.get_mut(service_name) else {
            return KickOutcome::Unknown;
        };

        // A human is the trigger: the idle clock restarts and the grave is lifted.
        target.last_seen = Some(Instant::now());
        target.grave_until = None;

        let facts = docker.inspect(&target.container_name);
        target.facts = facts.clone();
        if facts.running {
            target.is_active = true;
            target.launched_at = Some(Instant::now());
            return KickOutcome::AlreadyRunning;
        }

        println!(
            "👢 [LAUNCHER] Kick — starting plugin '{}' (container: {}) by hand",
            target.service_name, target.container_name
        );
        if docker.start(&compose_path, &target.service_name, &target.container_name) {
            target.is_active = true;
            target.launched_at = Some(Instant::now());
            target.facts = docker.inspect(&target.container_name);
            return KickOutcome::Launched(LifecycleEvent {
                service_name: target.service_name.clone(),
                container_name: target.container_name.clone(),
                action: "kicked",
                reason: "kicked alive from the dashboard".to_string(),
            });
        }
        // A failed hand-start does NOT re-bury it: the person may fix the image
        // and kick again, and a grave here would refuse that second kick.
        eprintln!("🛑 [LAUNCHER] Kick failed to start plugin '{}'", target.service_name);
        KickOutcome::Failed(target.container_name.clone())
    }

    /// Refresh a RUNNING plugin's idle timer without any power to start it.
    ///
    /// For evidence that comes from the plugin itself — the Dante controller's
    /// own reports on the bus. That evidence proves the plugin is serving, so
    /// it must not be idled out; it must never LAUNCH anything, because a
    /// plugin that could start itself by talking would make the grave period
    /// meaningless. Returns whether the timer moved.
    pub fn touch(&mut self, service_name: &str) -> bool {
        match self.plugins.get_mut(service_name) {
            Some(target) if target.is_active => {
                target.last_seen = Some(Instant::now());
                true
            }
            _ => false,
        }
    }

    /// Read back what Docker really thinks of every plugin we believe is up, and
    /// execute the ones that are dead. Runs every tick.
    ///
    /// A dead container is SIGKILLed and force-removed — never left sitting in
    /// `exited` where `docker ps -a` still lists a corpse and the next launch
    /// would resurrect stale state. If the traffic that justified the plugin is
    /// still live and the grave period has passed, it is rebuilt from scratch.
    pub fn watchdog(&mut self) -> Vec<LifecycleEvent> {
        let mut events = Vec::new();
        let now = Instant::now();
        let inactivity = self.inactivity_timeout;
        let grave_period = self.grave_period;
        let compose_path = self.compose_path.clone();
        let docker = Arc::clone(&self.docker);

        for target in self.plugins.values_mut() {
            let facts = docker.inspect(&target.container_name);
            let was_active = target.is_active;
            target.facts = facts.clone();

            // Not ours yet, but running — adopt it so the dashboard tells the truth.
            if !was_active {
                if facts.running && facts.health != "unhealthy" {
                    target.is_active = true;
                    target.launched_at = Some(Instant::now());
                    // Give it the full inactivity window to justify itself,
                    // otherwise an adopted container would never be reaped.
                    target.last_seen.get_or_insert_with(Instant::now);
                    events.push(LifecycleEvent {
                        service_name: target.service_name.clone(),
                        container_name: target.container_name.clone(),
                        action: "adopted",
                        reason: "container found already running".to_string(),
                    });
                }
                continue;
            }

            let reason = match facts.death_reason() {
                Some(r) => r,
                None => continue,
            };

            println!(
                "💀 [WATCHDOG] Plugin '{}' is DEAD: {} — executing container {}",
                target.service_name, reason, target.container_name
            );

            // A container that already vanished needs no execution.
            let blown_up = !facts.exists || docker.execute(&target.container_name);
            target.is_active = false;
            target.deaths += 1;
            target.last_death_reason = Some(reason.clone());
            target.launched_at = None;
            target.grave_until = Some(now + grave_period);
            target.facts = ContainerFacts::gone();

            events.push(LifecycleEvent {
                service_name: target.service_name.clone(),
                container_name: target.container_name.clone(),
                action: "died",
                reason: if blown_up {
                    format!("{reason}; container SIGKILLed and removed")
                } else {
                    format!("{reason}; container could not be removed")
                },
            });

            // The wire is still busy — whatever it was serving still needs serving.
            // A crash loop stays buried for the grave period; everything else comes
            // straight back, because the traffic that asked for it has not stopped.
            let traffic_live = target
                .last_seen
                .map(|t| now.duration_since(t) <= inactivity)
                .unwrap_or(false);
            let crash_loop = reason.starts_with("restart loop") || reason.starts_with("healthcheck");

            if traffic_live && !crash_loop {
                if docker.start(&compose_path, &target.service_name, &target.container_name) {
                    target.is_active = true;
                    target.launched_at = Some(Instant::now());
                    target.grave_until = None;
                    target.facts = docker.inspect(&target.container_name);
                    events.push(LifecycleEvent {
                        service_name: target.service_name.clone(),
                        container_name: target.container_name.clone(),
                        action: "relaunched",
                        reason: format!("rebuilt after death: {reason}"),
                    });
                }
            }
        }

        events
    }

    /// The source this plugin exists for has died on the wire. There is nothing
    /// left for it to talk to, so it goes now — not in `inactivity_secs`.
    pub fn on_source_death(&mut self, service_name: &str, reason: &str) -> Option<LifecycleEvent> {
        let grave_period = self.grave_period;
        let docker = Arc::clone(&self.docker);
        let target = self.plugins.get_mut(service_name)?;

        // Forget the traffic that justified it, so nothing relaunches it.
        target.last_seen = None;

        if !target.is_active && !docker.inspect(&target.container_name).exists {
            target.facts = ContainerFacts::gone();
            return None;
        }

        println!(
            "💀 [LAUNCHER] Source for plugin '{}' died ({reason}) — executing container {}",
            target.service_name, target.container_name
        );

        let blown_up = docker.execute(&target.container_name);
        target.is_active = false;
        target.launched_at = None;
        target.grave_until = Some(Instant::now() + grave_period);
        target.facts = ContainerFacts::gone();

        Some(LifecycleEvent {
            service_name: target.service_name.clone(),
            container_name: target.container_name.clone(),
            action: "executed",
            reason: if blown_up {
                format!("{reason}; container SIGKILLed and removed")
            } else {
                format!("{reason}; container could not be removed")
            },
        })
    }

    /// Periodically check and stop plugins that have seen no traffic past the
    /// inactivity window. Idle is not death: these are stopped politely and kept.
    pub fn reap_idle(&mut self) -> Vec<LifecycleEvent> {
        let mut stopped = Vec::new();
        let now = Instant::now();
        let timeout = self.inactivity_timeout;
        let docker = Arc::clone(&self.docker);

        for target in self.plugins.values_mut() {
            if !target.is_active {
                continue;
            }
            if let Some(last) = target.last_seen {
                if now.duration_since(last) > timeout {
                    println!(
                        "⏳ [LAUNCHER] Plugin '{}' quiet for >{}s; stopping container {} to free resources",
                        target.service_name,
                        timeout.as_secs(),
                        target.container_name
                    );

                    let ok = docker.stop(&target.container_name);
                    target.is_active = false;
                    target.launched_at = None;
                    target.facts = docker.inspect(&target.container_name);
                    if ok {
                        stopped.push(LifecycleEvent {
                            service_name: target.service_name.clone(),
                            container_name: target.container_name.clone(),
                            action: "stopped",
                            reason: format!("inactivity > {}s", timeout.as_secs()),
                        });
                    }
                }
            }
        }
        stopped
    }
}

fn docker_socket_request(method: &str, path: &str, body: Option<&str>) -> Option<(u16, String)> {
    let mut stream = UnixStream::connect(DOCKER_SOCKET).ok()?;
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
fn dechunk(raw: &str) -> String {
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

fn name_candidates(container_name: &str) -> [String; 2] {
    [container_name.to_string(), container_name.to_uppercase()]
}

/// Ask Docker what it really knows about a container. Never lies by omission:
/// a container Docker has never heard of comes back as `ContainerFacts::gone()`.
pub fn inspect_container(container_name: &str) -> ContainerFacts {
    // 1. Docker Unix socket — the authoritative, no-fork path.
    if Path::new(DOCKER_SOCKET).exists() {
        let mut socket_answered = false;
        for name in name_candidates(container_name) {
            if let Some((status, body)) =
                docker_socket_request("GET", &format!("/containers/{name}/json"), None)
            {
                socket_answered = true;
                if status == 200 {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(&body) {
                        return facts_from_inspect(&val);
                    }
                }
            }
        }
        // The daemon answered and does not have it. That is an answer, not a
        // failure — do not fork the CLI to ask the same daemon again. The
        // watchdog inspects every plugin on every tick, so a fallback here
        // would mean dozens of processes a minute for containers we already
        // know are gone.
        if socket_answered {
            return ContainerFacts::gone();
        }
    }

    // 2. CLI fallback, only when the socket is missing or unreachable.
    for name in name_candidates(container_name) {
        let out = Command::new("docker")
            .args([
                "inspect",
                "-f",
                "{{.State.Status}}|{{.State.Running}}|{{.State.ExitCode}}|{{.State.OOMKilled}}|{{.RestartCount}}|{{if .State.Health}}{{.State.Health.Status}}{{else}}none{{end}}|{{.State.FinishedAt}}|{{.State.Error}}",
                &name,
            ])
            .output();
        if let Ok(res) = out {
            if !res.status.success() {
                continue;
            }
            let text = String::from_utf8_lossy(&res.stdout).trim().to_string();
            let f: Vec<&str> = text.split('|').collect();
            if f.len() >= 8 {
                return ContainerFacts {
                    exists: true,
                    running: f[1] == "true",
                    status: f[0].to_string(),
                    exit_code: f[2].parse().unwrap_or(0),
                    oom_killed: f[3] == "true",
                    error: f[7].to_string(),
                    restart_count: f[4].parse().unwrap_or(0),
                    health: f[5].to_string(),
                    finished_at: f[6].to_string(),
                };
            }
        }
    }

    ContainerFacts::gone()
}

fn facts_from_inspect(val: &serde_json::Value) -> ContainerFacts {
    let state = val.pointer("/State");
    let get_str = |ptr: &str| -> String {
        state
            .and_then(|s| s.pointer(ptr))
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string()
    };
    ContainerFacts {
        exists: true,
        running: state
            .and_then(|s| s.pointer("/Running"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        status: {
            let s = get_str("/Status");
            if s.is_empty() { "unknown".to_string() } else { s }
        },
        exit_code: state
            .and_then(|s| s.pointer("/ExitCode"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        oom_killed: state
            .and_then(|s| s.pointer("/OOMKilled"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        error: get_str("/Error"),
        restart_count: val
            .pointer("/RestartCount")
            .and_then(|v| v.as_i64())
            .unwrap_or(0),
        health: {
            let h = get_str("/Health/Status");
            if h.is_empty() { "none".to_string() } else { h }
        },
        finished_at: get_str("/FinishedAt"),
    }
}

pub fn start_container(compose_file: &Path, service_name: &str, container_name: &str) -> bool {
    // 1. If container exists, try starting it over socket
    if Path::new(DOCKER_SOCKET).exists() {
        if let Some((status, _)) =
            docker_socket_request("POST", &format!("/containers/{container_name}/start"), None)
        {
            if status == 204 || status == 304 {
                return true;
            }
        }
    }

    // 2. Use docker compose up -d
    let compose_str = compose_file.to_string_lossy().to_string();
    let res = Command::new("docker")
        .args(["compose", "-f", &compose_str, "up", "-d", service_name])
        .status();

    match res {
        Ok(code) if code.success() => true,
        _ => {
            // 3. Last resort: docker start
            let start_res = Command::new("docker").args(["start", container_name]).status();
            matches!(start_res, Ok(c) if c.success())
        }
    }
}

/// The polite exit: SIGTERM, five seconds of grace, container kept on disk.
/// Used for plugins that have merely gone quiet.
pub fn stop_container(container_name: &str) -> bool {
    if Path::new(DOCKER_SOCKET).exists() {
        if let Some((status, _)) =
            docker_socket_request("POST", &format!("/containers/{container_name}/stop?t=5"), None)
        {
            if status == 204 || status == 304 {
                return true;
            }
        }
    }

    let res = Command::new("docker")
        .args(["stop", "-t", "5", container_name])
        .status();
    matches!(res, Ok(c) if c.success())
}

/// The merciless exit: SIGKILL, then force-remove with its anonymous volumes.
/// No grace period, no corpse in `docker ps -a`, no stale state to resurrect.
/// Returns true once Docker no longer has the container at all.
pub fn execute_container(container_name: &str) -> bool {
    if Path::new(DOCKER_SOCKET).exists() {
        for name in name_candidates(container_name) {
            // SIGKILL first — a running-but-broken container does not get to
            // negotiate its own shutdown. 409 simply means it was not running.
            let _ = docker_socket_request(
                "POST",
                &format!("/containers/{name}/kill?signal=SIGKILL"),
                None,
            );
            if let Some((status, _)) =
                docker_socket_request("DELETE", &format!("/containers/{name}?force=true&v=true"), None)
            {
                // 204 removed, 404 already gone — either way the daemon has
                // answered and nothing is left to kill under this name.
                if status == 204 || status == 404 {
                    return !inspect_container(container_name).exists;
                }
            }
        }
    }

    for name in name_candidates(container_name) {
        let _ = Command::new("docker").args(["kill", "-s", "KILL", &name]).status();
        let res = Command::new("docker").args(["rm", "-f", "-v", &name]).status();
        if matches!(res, Ok(c) if c.success()) {
            return true;
        }
    }

    !inspect_container(container_name).exists
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// A Docker that exists only in memory. Records what was done to it so a
    /// test can assert the supervisor killed exactly what it claimed to kill.
    #[derive(Default)]
    struct FakeDocker {
        containers: Mutex<HashMap<String, ContainerFacts>>,
        executed: Mutex<Vec<String>>,
        stopped: Mutex<Vec<String>>,
        started: Mutex<Vec<String>>,
    }

    impl FakeDocker {
        fn running(&self, name: &str) {
            self.set(
                name,
                ContainerFacts {
                    exists: true,
                    running: true,
                    status: "running".to_string(),
                    health: "healthy".to_string(),
                    ..Default::default()
                },
            );
        }
        fn set(&self, name: &str, facts: ContainerFacts) {
            self.containers.lock().unwrap().insert(name.to_string(), facts);
        }
        fn executed(&self) -> Vec<String> {
            self.executed.lock().unwrap().clone()
        }
        fn started(&self) -> Vec<String> {
            self.started.lock().unwrap().clone()
        }
        fn stopped(&self) -> Vec<String> {
            self.stopped.lock().unwrap().clone()
        }
    }

    impl Docker for Arc<FakeDocker> {
        fn inspect(&self, container_name: &str) -> ContainerFacts {
            self.containers
                .lock()
                .unwrap()
                .get(container_name)
                .cloned()
                .unwrap_or_else(ContainerFacts::gone)
        }
        fn start(&self, _compose: &Path, _service: &str, container_name: &str) -> bool {
            self.started.lock().unwrap().push(container_name.to_string());
            self.running(container_name);
            true
        }
        fn stop(&self, container_name: &str) -> bool {
            self.stopped.lock().unwrap().push(container_name.to_string());
            self.set(
                container_name,
                ContainerFacts {
                    exists: true,
                    running: false,
                    status: "exited".to_string(),
                    health: "none".to_string(),
                    ..Default::default()
                },
            );
            true
        }
        fn execute(&self, container_name: &str) -> bool {
            self.executed.lock().unwrap().push(container_name.to_string());
            self.containers.lock().unwrap().remove(container_name);
            true
        }
    }

    fn fake_launcher(inactivity: u64, grave: u64) -> (Launcher, Arc<FakeDocker>) {
        let docker = Arc::new(FakeDocker::default());
        let launcher = Launcher::with_docker(
            PathBuf::from("docker-compose.yml"),
            inactivity,
            grave,
            Arc::new(Arc::clone(&docker)),
        );
        (launcher, docker)
    }

    #[test]
    fn test_launcher_registry() {
        let (launcher, _docker) = fake_launcher(300, 60);
        assert!(launcher.plugins.contains_key("ptp"));
        assert!(launcher.plugins.contains_key("sap"));
        assert!(launcher.plugins.contains_key("dante"));
        assert!(launcher.plugins.contains_key("aes70"));
    }

    #[test]
    fn test_traffic_launches_then_idle_stops_politely() {
        let (mut launcher, docker) = fake_launcher(1, 60);

        let ev = launcher
            .on_traffic_seen("ptp", "PTP packet from 192.168.1.5")
            .expect("first sighting launches the plugin");
        assert_eq!(ev.action, "launched");
        assert_eq!(docker.started(), vec!["Plugin-PTP".to_string()]);

        // Quiet, not dead: stopped with grace, and not force-removed.
        launcher.plugins.get_mut("ptp").unwrap().last_seen =
            Some(Instant::now() - Duration::from_secs(5));
        let stopped = launcher.reap_idle();
        assert_eq!(stopped.len(), 1);
        assert_eq!(stopped[0].action, "stopped");
        assert_eq!(docker.stopped(), vec!["Plugin-PTP".to_string()]);
        assert!(docker.executed().is_empty(), "idle plugins are not executed");
        assert!(!launcher.plugins.get("ptp").unwrap().is_active);
    }

    #[test]
    fn test_death_reason_classifies_docker_state() {
        // Healthy and running is not a death.
        let alive = ContainerFacts {
            exists: true,
            running: true,
            status: "running".to_string(),
            health: "healthy".to_string(),
            ..Default::default()
        };
        assert!(alive.death_reason().is_none());

        // A container that is gone is dead.
        assert!(ContainerFacts::gone().death_reason().is_some());

        // Non-zero exit is dead, and the code is carried in the reason.
        let exited = ContainerFacts {
            exists: true,
            running: false,
            status: "exited".to_string(),
            exit_code: 137,
            health: "none".to_string(),
            ..Default::default()
        };
        let reason = exited.death_reason().expect("exited is a death");
        assert!(reason.contains("137"), "reason carries exit code: {reason}");

        // Exit 0 is still a death — a plugin that returns has stopped serving.
        let clean_exit = ContainerFacts {
            exists: true,
            status: "exited".to_string(),
            health: "none".to_string(),
            ..Default::default()
        };
        assert!(clean_exit.death_reason().is_some());

        // Unhealthy while running is a death.
        let sick = ContainerFacts {
            exists: true,
            running: true,
            status: "running".to_string(),
            health: "unhealthy".to_string(),
            restart_count: 2,
            ..Default::default()
        };
        assert!(sick.death_reason().unwrap().contains("unhealthy"));

        // One restart is a hiccup; a loop is a death.
        let hiccup = ContainerFacts {
            exists: true,
            status: "restarting".to_string(),
            health: "none".to_string(),
            restart_count: 1,
            ..Default::default()
        };
        assert!(hiccup.death_reason().is_none());
        let looping = ContainerFacts {
            exists: true,
            status: "restarting".to_string(),
            health: "none".to_string(),
            restart_count: RESTART_LOOP_THRESHOLD,
            ..Default::default()
        };
        assert!(looping.death_reason().unwrap().contains("restart loop"));
    }

    #[test]
    fn test_watchdog_executes_an_exited_container_and_rebuilds_it() {
        let (mut launcher, docker) = fake_launcher(300, 60);
        launcher.on_traffic_seen("sap", "SAP session from 192.168.1.30");
        assert!(launcher.plugins.get("sap").unwrap().is_active);

        // The container falls over while the wire stays busy.
        docker.set(
            "Plugin-SAP",
            ContainerFacts {
                exists: true,
                running: false,
                status: "exited".to_string(),
                exit_code: 1,
                health: "none".to_string(),
                ..Default::default()
            },
        );

        let events = launcher.watchdog();
        let death = events
            .iter()
            .find(|e| e.service_name == "sap" && e.action == "died")
            .expect("watchdog notices the exit");
        assert!(death.reason.contains("code 1"));
        assert!(death.reason.contains("SIGKILLed and removed"));
        assert_eq!(docker.executed(), vec!["Plugin-SAP".to_string()]);

        // Traffic is still live, so it comes straight back.
        assert!(events.iter().any(|e| e.action == "relaunched"));
        let target = launcher.plugins.get("sap").unwrap();
        assert!(target.is_active);
        assert_eq!(target.deaths, 1);
        assert!(target.grave_until.is_none());
    }

    #[test]
    fn test_watchdog_buries_a_crash_looping_container_instead_of_rebuilding_it() {
        let (mut launcher, docker) = fake_launcher(300, 60);
        launcher.on_traffic_seen("nmos", "mDNS _nmos-node from 192.168.1.9");

        docker.set(
            "Plugin-NMOS",
            ContainerFacts {
                exists: true,
                running: false,
                status: "restarting".to_string(),
                health: "none".to_string(),
                restart_count: RESTART_LOOP_THRESHOLD + 2,
                ..Default::default()
            },
        );

        let events = launcher.watchdog();
        assert!(events.iter().any(|e| e.action == "died"));
        assert_eq!(docker.executed(), vec!["Plugin-NMOS".to_string()]);
        assert!(
            !events.iter().any(|e| e.action == "relaunched"),
            "a crash loop is not answered by relaunching into the same loop"
        );

        let target = launcher.plugins.get("nmos").unwrap();
        assert!(!target.is_active);
        assert!(target.grave_until.is_some());

        // And traffic inside the grave period does not resurrect it.
        assert!(launcher.on_traffic_seen("nmos", "more mDNS").is_none());
        assert_eq!(docker.started().len(), 1, "no second start while buried");
    }

    #[test]
    fn test_watchdog_does_not_relaunch_when_the_traffic_has_stopped_too() {
        let (mut launcher, docker) = fake_launcher(300, 60);
        launcher.on_traffic_seen("milan", "Milan stream seen");
        // Container vanished, and nothing has been heard on the wire in ages.
        docker.containers.lock().unwrap().remove("Plugin-MILAN");
        launcher.plugins.get_mut("milan").unwrap().last_seen =
            Some(Instant::now() - Duration::from_secs(10_000));

        let events = launcher.watchdog();
        let death = events
            .iter()
            .find(|e| e.service_name == "milan" && e.action == "died")
            .expect("a vanished container is a death");
        assert!(death.reason.contains("vanished"));
        assert!(
            docker.executed().is_empty(),
            "nothing to execute — Docker had already lost it"
        );
        assert!(!events.iter().any(|e| e.action == "relaunched"));
    }

    #[test]
    fn test_watchdog_adopts_a_container_someone_else_started() {
        let (mut launcher, docker) = fake_launcher(300, 60);
        docker.running("Plugin-OSC");

        let events = launcher.watchdog();
        let adopted = events
            .iter()
            .find(|e| e.service_name == "osc")
            .expect("a running container we did not start is adopted");
        assert_eq!(adopted.action, "adopted");
        assert!(launcher.plugins.get("osc").unwrap().is_active);
        assert!(docker.executed().is_empty());
    }

    /// The Dante controller's own reports keep it from idling out, and can
    /// never start it — not while it is buried, not when it is merely stopped.
    #[test]
    fn test_touch_keeps_a_running_plugin_but_never_launches_one() {
        let (mut launcher, docker) = fake_launcher(1, 60);
        assert!(!launcher.touch("dante"), "not running: nothing to keep alive");
        assert!(docker.started().is_empty(), "and a touch launched nothing");
        assert!(launcher.plugins.get("dante").unwrap().last_seen.is_none());

        launcher.on_traffic_seen("dante", "mDNS _audinate from 192.168.1.21");
        launcher.plugins.get_mut("dante").unwrap().last_seen =
            Some(Instant::now() - Duration::from_secs(5));
        assert!(launcher.touch("dante"));
        assert!(launcher.reap_idle().is_empty(), "touched inside the window, so not idle");

        launcher.on_source_death("dante", "last source reported gone");
        assert!(!launcher.touch("dante"), "a buried plugin is not touched back to life");
        assert_eq!(docker.started().len(), 1);
    }

    #[test]
    fn test_source_death_executes_the_plugin_and_blocks_relaunch() {
        let (mut launcher, docker) = fake_launcher(300, 60);
        launcher.on_traffic_seen("dante", "mDNS _audinate from 192.168.1.21");
        assert!(launcher.plugins.get("dante").unwrap().is_active);

        let ev = launcher
            .on_source_death("dante", "last _audinate service aged out")
            .expect("an active plugin whose source died is executed");
        assert_eq!(ev.action, "executed");
        assert!(ev.reason.contains("aged out"));
        assert_eq!(docker.executed(), vec!["Plugin-DANTE".to_string()]);
        assert!(docker.stopped().is_empty(), "a source death is not a polite stop");

        let target = launcher.plugins.get("dante").unwrap();
        assert!(!target.is_active);
        assert!(target.last_seen.is_none(), "the trigger traffic is forgotten");
        assert!(target.grave_until.is_some(), "buried for the grave period");

        // Traffic arriving inside the grave period does not resurrect it.
        assert!(launcher.on_traffic_seen("dante", "late mDNS echo").is_none());
        assert!(!launcher.plugins.get("dante").unwrap().is_active);
        assert_eq!(docker.started().len(), 1);
    }

    #[test]
    fn test_source_death_of_a_plugin_that_is_already_gone_is_a_no_op() {
        let (mut launcher, docker) = fake_launcher(300, 60);
        assert!(launcher.on_source_death("printers", "no printers left").is_none());
        assert!(docker.executed().is_empty());
    }

    #[test]
    fn test_dechunk_joins_a_chunked_docker_body() {
        let raw = "5\r\n{\"Id\"\r\n7\r\n:\"abc\"}\r\n0\r\n\r\n";
        assert_eq!(dechunk(raw), "{\"Id\":\"abc\"}");
        assert_eq!(dechunk("0\r\n\r\n"), "");
    }

    #[test]
    fn test_status_snapshot_carries_liveness_columns() {
        let (mut launcher, docker) = fake_launcher(300, 60);
        docker.set(
            "Plugin-PTP",
            ContainerFacts {
                exists: true,
                running: true,
                status: "running".to_string(),
                health: "healthy".to_string(),
                restart_count: 4,
                ..Default::default()
            },
        );
        launcher.on_traffic_seen("ptp", "PTP packet");
        if let Some(target) = launcher.plugins.get_mut("ptp") {
            target.deaths = 2;
            target.last_death_reason = Some("container exited (code 1)".to_string());
            target.grave_until = Some(Instant::now() + Duration::from_secs(30));
        }

        let snap = launcher.status_snapshot();
        let ptp = snap.iter().find(|p| p.service_name == "ptp").unwrap();
        assert_eq!(ptp.docker_status, "running");
        assert_eq!(ptp.health, "healthy");
        assert_eq!(ptp.restart_count, 4);
        assert_eq!(ptp.deaths, 2);
        assert!(ptp.last_death_reason.is_some());
        assert!(ptp.grave_secs_remaining.unwrap() <= 30);
    }
}
