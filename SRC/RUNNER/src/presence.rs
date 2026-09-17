// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Presence — every discovery plugin's devices as a STATUS, retained at
//! `APK.audio/Discovery/{protocol}/{deviceId}`. PLAN-3318.01.
//!
//! Owns: the per-device state, the one expiry tick for the whole process, the
//! read-back of this plugin's own retained documents on connect, and the rule
//! about when a sighting is worth a write. Must not: know how a hunter finds
//! anything. A hunter calls [`seen`] on every sighting and [`gone`] when its
//! protocol says a device left, and that is all it knows about this file.
//!
//! THE OWNER'S RULE, revised 2026-09-17: none of the discovery information goes
//! in the database, only its status. The document is exactly three keys —
//!
//! ```text
//!   { lastOnline, lastOffline, lastDiscovered }      RFC 3339 or null
//!
//!   new, or back after inactive   → lastOnline = now,  lastDiscovered = now
//!   not seen for inactive_after   → lastOffline = last sighting + inactive_after,
//!                                   lastDiscovered = the last sighting
//!   the protocol says it departed → lastOffline = now, lastDiscovered = the last sighting
//!   seen again while active       → nothing
//!   an identity field changed     → nothing — identity is not on this topic
//! ```
//!
//! — so the bus, and the SQL capture of the bus, hold exactly the moments a
//! device appeared or vanished. `lastDiscovered` is the real last sighting and
//! it is still silent: it is stamped only inside a transition write. `active` /
//! `inactive` lives in this file's memory and never on the wire; a reader
//! derives it (online ⇔ `lastOnline` later than `lastOffline`), which is
//! [`discovery_presence::is_online`]. Make, model, address and the rest stay on
//! the hunter's own `System/Protocols/{proto}/Device/…` topics.
//!
//! ONE TIMER PER PROCESS, NOT PER DEVICE. [`start`] spawns one thread that
//! wakes every [`TICK`] (≥ 5 s) and walks the table. A bench with 150 devices
//! is one wake-up every five seconds, not 150 timers, and a device's expiry is
//! stamped at `last sighting + inactive_after` rather than at the tick that
//! noticed it — so the tick's coarseness is in WHEN it is said, never in WHAT.
//!
//! TWO KINDS OF PLUGIN. One re-sights a live device on a clock — ADP every few
//! seconds, a PTP flush, a registry poll, a console sweep — and declares
//! `presence_inactive_after_s`. The other hears a device once and then only
//! hears it LEAVE: mdns-sd emits `ServiceResolved` when a record is new or
//! changed and `ServiceRemoved` on a goodbye or a lapsed TTL, never on a steady
//! refresh. A clock would expire every steady mDNS device, so those plugins
//! declare `0` (departures only) and call [`gone`].
//!
//! RESTART KEEPS THE TIMESTAMPS. On every connect the tracker subscribes to its
//! own protocols' retained documents and holds every write for [`READBACK`].
//! When the window closes it reconciles: a device the broker already holds as
//! online and the hunter has sighted again keeps every stamp and writes nothing;
//! one the broker holds as offline is a real return and says so; and a retained
//! online device nobody has sighted is adopted with the connect as its clock —
//! it expires on `inactive_after` (or [`ADOPT_GRACE`] for a departures-only
//! plugin, which will never hear it leave) if it really has gone, instead of
//! every device flapping offline→online on boot. The same pass on a RECONNECT
//! refills a broker that lost its retained store and writes nothing to one that
//! did not.
//!
//! A SEPARATE SESSION. The tracker has its own client rather than borrowing the
//! runner's config session, so `apkaudio-playstation` — which is not built on
//! [`crate::serve`] — starts it with the same one call, and a retained replay
//! of a few hundred documents never sits in front of a `selftest_run`.
//!
//! THE JOIN FOR THE DISCOVERED MIRROR. A presence document has no identity, so
//! nothing in it says which table row it is about. A hunter that still writes a
//! `System/Protocols/{proto}/Device/…` subtree passes that prefix to [`seen`],
//! and this file writes `{prefix}/presence_topic` = the Discovery topic once per
//! device per process — under `Device/`, which the capture refuses, so the link
//! costs the database nothing. The mirror reads status through it. A hunter
//! that retracts a row calls [`unlink`] so the link does not outlive it.
//!
//! AN ID THAT WAS NEVER A DEVICE. A hunter keyed MAC-then-name says a box under
//! its name until the neighbour cache answers, then under its MAC. The name id
//! did not go offline — it was the same box — so [`retire`] retracts its
//! document instead of leaving it online for ever, and re-links its rows.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use apkaudio_contracts::device_publish::{Publication, Sighting};
use apkaudio_contracts::discovery_presence::{self, DiscoveryPresence};
use apkaudio_contracts::time::iso_from_unix_ms;
use rumqttc::{Client, Event, MqttOptions, Packet, QoS};
use serde_json::Value;

/// How often the one expiry thread wakes. The plan's floor is five seconds;
/// nothing a person reads is sharper than that, and nothing expires faster.
pub const TICK: Duration = Duration::from_secs(5);

/// How long writes are held after a connect while the broker replays this
/// plugin's retained documents. A replay is one burst on a local broker —
/// milliseconds for hundreds of topics — so three seconds is generous, and the
/// first tick after it (≤ 5 s later) is when the reconciliation is said.
pub const READBACK: Duration = Duration::from_secs(3);

/// How long a retained-online device nobody has sighted since a boot is given
/// before it is said offline, for a plugin with no clock of its own. An mDNS
/// browse resolves everything answering within seconds of starting; two
/// minutes is the margin for a slow responder, not a guess at a lease.
pub const ADOPT_GRACE: Duration = Duration::from_secs(120);

/// The `config.ini` key naming the `{protocol}` levels this plugin writes.
pub const KEY_PROTOCOLS: &str = "presence_protocols";
/// The `config.ini` key: seconds without a sighting before a device is offline.
/// `0` (or absent) means this plugin's protocol announces departures itself
/// and nothing expires on a clock.
pub const KEY_INACTIVE_AFTER: &str = "presence_inactive_after_s";

/// The leaf under a hunter's `Device/…` prefix that names its presence topic.
pub const LINK_LEAF: &str = "presence_topic";

/// One device as this process last said it, or will say it.
#[derive(Debug, Clone)]
struct Entry {
    topic: String,
    /// The tracker's own state. Never published.
    online: bool,
    /// The document as it stands — what has been said, or is about to be.
    doc: DiscoveryPresence,
    /// The real last sighting in THIS process. `None` for a device adopted off
    /// the broker and not heard from since.
    last_seen_ms: Option<i64>,
    /// What the expiry clock counts from: the last sighting, or the adoption.
    clock_ms: i64,
    /// Sighted during a boot read-back and not yet reconciled with what the
    /// broker holds, so its stamps are provisional.
    settled: bool,
}

impl Entry {
    fn adopted(&self) -> bool {
        self.last_seen_ms.is_none()
    }
}

/// The state machine, with the clock and the client left outside it so the
/// tests can drive both. [`seen`], [`gone`] and the tick are this plus a mutex.
#[derive(Debug)]
pub struct Tracker {
    /// Keyed by the D2 device id, which is what a departure carries.
    entries: BTreeMap<String, Entry>,
    /// `None`: departures only — the protocol says when a device leaves.
    inactive_after_ms: Option<i64>,
    /// `Some` while a read-back window is open: topic → the retained document.
    readback: Option<BTreeMap<String, DiscoveryPresence>>,
    /// Retained bodies under this plugin's protocols that are NOT presence — a
    /// v1 `DeviceRecord` or the state/since draft, each carrying identity the
    /// owner's rule keeps out of this tree. Retracted when the window closes.
    legacy: BTreeSet<String>,
    /// Topics [`Tracker::retire`]d while a window was open: retracted when it
    /// closes, never adopted off the broker's replay.
    retired: BTreeSet<String>,
}

fn stamp(ms: i64) -> Option<String> {
    Some(iso_from_unix_ms(ms))
}

fn set(field: &mut Option<impl std::str::FromStr>, ms: Option<i64>) {
    if let Some(ms) = ms {
        *field = stamp(ms).and_then(|s| s.parse().ok());
    }
}

fn empty() -> DiscoveryPresence {
    DiscoveryPresence { last_discovered: None, last_offline: None, last_online: None }
}

impl Tracker {
    pub fn new(inactive_after: Option<Duration>) -> Self {
        Self {
            entries: BTreeMap::new(),
            inactive_after_ms: inactive_after.filter(|d| !d.is_zero()).map(|d| d.as_millis() as i64),
            readback: None,
            legacy: BTreeSet::new(),
            retired: BTreeSet::new(),
        }
    }

    /// A tracker already inside its first read-back window — the state a
    /// process is in from boot until the broker has replayed what it holds.
    pub fn booting(inactive_after: Option<Duration>) -> Self {
        let mut t = Self::new(inactive_after);
        t.begin_readback();
        t
    }

    /// A hunter saw this device. `Some` only when that is a transition
    /// (new, or back after offline), and never while a read-back is open.
    pub fn seen(&mut self, sighting: &Sighting, now_ms: i64) -> Result<Option<Publication>, String> {
        let device_id = sighting.device_id();
        let holding = self.readback.is_some();
        let entry = match self.entries.get_mut(&device_id) {
            Some(e) => e,
            None => {
                let topic = sighting.topic().map_err(|e| e.to_string())?;
                self.entries.entry(device_id.clone()).or_insert(Entry {
                    topic,
                    online: false,
                    doc: empty(),
                    last_seen_ms: None,
                    clock_ms: now_ms,
                    // Outside a window there is nothing to reconcile with.
                    settled: !holding,
                })
            }
        };
        entry.last_seen_ms = Some(now_ms);
        entry.clock_ms = now_ms;
        if entry.online {
            return Ok(None);
        }
        entry.online = true;
        set(&mut entry.doc.last_online, Some(now_ms));
        set(&mut entry.doc.last_discovered, Some(now_ms));
        if holding {
            return Ok(None);
        }
        Ok(Some(publication(&entry.topic, &entry.doc)))
    }

    /// The protocol said the device left (an mDNS goodbye or lapse, ADP
    /// departing, a stream withdrawn). Offline since now, once.
    pub fn gone(&mut self, device_id: &str, now_ms: i64) -> Option<Publication> {
        self.deactivate(device_id, now_ms)
    }

    /// This id was never a device of its own: the hunter now knows the same
    /// box by a better one (a hostname, until the MAC is known). Forgotten, and
    /// its retained document retracted — not said offline, because nothing
    /// left. Held until a read-back window closes, so the replay cannot bring
    /// it back as an adopted device.
    pub fn retire(&mut self, device_id: &str) -> Option<Publication> {
        let entry = self.entries.remove(device_id)?;
        if self.readback.is_some() {
            self.retired.insert(entry.topic);
            return None;
        }
        Some(Publication { topic: entry.topic, payload: String::new() })
    }

    /// The tick: every online device past its clock, offline since the moment
    /// it crossed the line.
    pub fn expire(&mut self, now_ms: i64) -> Vec<Publication> {
        if self.readback.is_some() {
            return Vec::new();
        }
        let grace = ADOPT_GRACE.as_millis() as i64;
        let due: Vec<(String, i64)> = self
            .entries
            .iter()
            .filter(|(_, e)| e.online)
            .filter_map(|(id, e)| {
                let limit = match (self.inactive_after_ms, e.adopted()) {
                    (Some(after), _) => after,
                    (None, true) => grace,
                    (None, false) => return None,
                };
                (now_ms - e.clock_ms > limit).then(|| (id.clone(), e.clock_ms + limit))
            })
            .collect();
        due.into_iter().filter_map(|(id, at)| self.deactivate(&id, at)).collect()
    }

    /// Open a read-back window: hold writes, collect what the broker retains.
    pub fn begin_readback(&mut self) {
        self.readback = Some(BTreeMap::new());
        self.legacy.clear();
    }

    /// One retained document off the broker. Ignored outside a window and for
    /// anything that is not a presence document.
    pub fn restore(&mut self, topic: &str, payload: &[u8]) {
        let Some(held) = self.readback.as_mut() else {
            return;
        };
        match discovery_presence::parse(payload) {
            Some(doc) => {
                held.insert(topic.to_string(), doc);
                self.legacy.remove(topic);
            }
            None => {
                held.remove(topic);
                if payload.is_empty() {
                    self.legacy.remove(topic);
                } else {
                    self.legacy.insert(topic.to_string());
                }
            }
        }
    }

    pub fn reading_back(&self) -> bool {
        self.readback.is_some()
    }

    /// Close the window and say whatever differs from what the broker holds.
    pub fn finish_readback(&mut self, now_ms: i64) -> Vec<Publication> {
        let Some(mut held) = self.readback.take() else {
            return Vec::new();
        };
        let mut out = Vec::new();

        // Retired inside the window: retracted if the broker holds them, and
        // never adopted below.
        for topic in std::mem::take(&mut self.retired) {
            if held.remove(&topic).is_some() || self.legacy.remove(&topic) {
                out.push(Publication { topic, payload: String::new() });
            }
        }

        for entry in self.entries.values_mut() {
            let retained = held.remove(&entry.topic);
            if !entry.settled {
                entry.settled = true;
                if let Some(prior) = &retained {
                    if entry.online && discovery_presence::is_online(prior) {
                        // It never left, as far as anyone recorded: keep every
                        // stamp the broker holds. This is the no-flap case.
                        entry.doc = prior.clone();
                    } else {
                        // A real return (or a departure heard inside the
                        // window): carry the half of the history this process
                        // did not live through.
                        if entry.online {
                            entry.doc.last_offline = prior.last_offline.clone();
                        } else {
                            entry.doc.last_online = prior.last_online.clone();
                            if entry.last_seen_ms.is_none() {
                                entry.doc.last_discovered = prior.last_discovered.clone();
                            }
                        }
                    }
                }
            }
            self.legacy.remove(&entry.topic);
            if retained.as_ref() != Some(&entry.doc) {
                out.push(publication(&entry.topic, &entry.doc));
            }
        }

        // An older document nobody has sighted since: identity with no status
        // this process can vouch for. Emptied, once, rather than left captured.
        for topic in std::mem::take(&mut self.legacy) {
            out.push(Publication { topic, payload: String::new() });
        }

        // Documents the broker holds that nobody here has sighted: adopt them,
        // with the connect as their clock.
        for (topic, doc) in held {
            let Some(device_id) = topic.rsplit('/').next().map(str::to_string) else {
                continue;
            };
            let online = discovery_presence::is_online(&doc);
            self.entries.insert(
                device_id,
                Entry { topic, online, doc, last_seen_ms: None, clock_ms: now_ms, settled: true },
            );
        }
        out
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// `(online, offline)` — what the tick prints when something moved.
    pub fn counts(&self) -> (usize, usize) {
        let online = self.entries.values().filter(|e| e.online).count();
        (online, self.entries.len() - online)
    }

    fn deactivate(&mut self, device_id: &str, at_ms: i64) -> Option<Publication> {
        let holding = self.readback.is_some();
        let entry = self.entries.get_mut(device_id)?;
        if !entry.online {
            return None;
        }
        entry.online = false;
        set(&mut entry.doc.last_offline, Some(at_ms));
        // The real last sighting, if this process had one; an adopted device
        // keeps the sighting the broker already recorded.
        set(&mut entry.doc.last_discovered, entry.last_seen_ms);
        if holding {
            return None;
        }
        Some(publication(&entry.topic, &entry.doc))
    }
}

fn publication(topic: &str, doc: &DiscoveryPresence) -> Publication {
    Publication {
        topic: topic.to_string(),
        // Serialised with its nulls: the body is always all three keys.
        payload: serde_json::to_string(doc).unwrap_or_default(),
    }
}

// ── The process-wide handle ────────────────────────────────────────────────

struct Shared {
    tracker: Tracker,
    client: Option<Client>,
    protocols: Vec<String>,
    connected_at: Option<Instant>,
    token: String,
    /// `{hunter detail prefix: presence topic}`, and which have been written.
    links: BTreeMap<String, String>,
    linked: BTreeSet<String>,
    warned_unstarted: bool,
}

static SHARED: OnceLock<Mutex<Shared>> = OnceLock::new();

fn shared() -> &'static Mutex<Shared> {
    SHARED.get_or_init(|| {
        Mutex::new(Shared {
            tracker: Tracker::booting(None),
            client: None,
            protocols: Vec::new(),
            connected_at: None,
            token: String::new(),
            links: BTreeMap::new(),
            linked: BTreeSet::new(),
            warned_unstarted: false,
        })
    })
}

fn with<R>(f: impl FnOnce(&mut Shared) -> R) -> R {
    let mut guard = shared().lock().unwrap_or_else(|e| e.into_inner());
    f(&mut guard)
}

/// Publish OUTSIDE the lock, blocking. `try_publish` drops on a full queue,
/// and a first boot says every device at once; blocking under the lock would
/// deadlock against the session thread, which takes the lock to read back.
fn say(client: Option<Client>, publications: Vec<Publication>) {
    let Some(client) = client else {
        return;
    };
    for p in publications {
        let _ = client.publish(p.topic, QoS::AtLeastOnce, true, p.payload);
    }
}

/// The links not yet written, once the read-back is over.
fn unsaid_links(s: &mut Shared) -> Vec<Publication> {
    if s.tracker.reading_back() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (detail, topic) in &s.links {
        if s.linked.insert(detail.clone()) {
            out.push(Publication { topic: format!("{detail}/{LINK_LEAF}"), payload: topic.clone() });
        }
    }
    out
}

fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or_default()
}

/// A hunter saw a device. Cheap to call on every announcement: a device that
/// is already online costs a map lookup and writes nothing.
///
/// `detail_topic` is the hunter's own `System/Protocols/{proto}/Device/…`
/// prefix for this device when it still writes one — the Discovered mirror
/// joins its rows to presence through it. The identity in `sighting` is used
/// for the device id and the topic, and nothing of it is published.
pub fn seen(sighting: &Sighting, detail_topic: Option<&str>) {
    let (client, out) = with(|s| {
        if s.client.is_none() && !s.warned_unstarted {
            s.warned_unstarted = true;
            eprintln!(
                "   ⚠️  presence: {} sighted but the tracker was never started — declare {KEY_PROTOCOLS} in config.ini",
                sighting.protocol
            );
        }
        let mut out = Vec::new();
        match s.tracker.seen(sighting, now_ms()) {
            Ok(Some(p)) => {
                println!("🟢 [{}] {} online", s.token, p.topic);
                out.push(p);
            }
            Ok(None) => {}
            Err(e) => eprintln!("   ⚠️  [{}] {} not tracked for presence: {e}", s.token, sighting.address),
        }
        if let (Some(detail), Ok(topic)) = (detail_topic, sighting.topic()) {
            if s.links.get(detail) != Some(&topic) {
                s.linked.remove(detail);
                s.links.insert(detail.to_string(), topic);
            }
            out.extend(unsaid_links(s));
        }
        (s.client.clone(), out)
    });
    say(client, out);
}

/// The protocol said this device left. `device_id` is the D2 id —
/// [`Sighting::device_id`] — which a departure can carry without a sighting.
pub fn gone(device_id: &str) {
    let (client, out) = with(|s| {
        let p = s.tracker.gone(device_id, now_ms());
        if let Some(p) = &p {
            println!("⚪ [{}] {} offline (departed)", s.token, p.topic);
        }
        (s.client.clone(), p.into_iter().collect::<Vec<_>>())
    });
    say(client, out);
}

/// The hunter knew one box by `old_id` and now knows it as `by` — the id moved
/// from a name to the MAC once the neighbour cache answered. The old document
/// is retracted rather than left saying online for ever (a departures-only
/// plugin would never expire it), and every row linked to it is re-linked to
/// the new one. A no-op when `old_id` is `by`'s own id.
pub fn retire(old_id: &str, by: &Sighting) {
    let Ok(new_topic) = by.topic() else {
        return;
    };
    if by.device_id() == old_id {
        return;
    }
    let (client, out) = with(|s| {
        let mut out = Vec::new();
        if let Some(p) = s.tracker.retire(old_id) {
            println!("♻️  [{}] {} retired — now {new_topic}", s.token, p.topic);
            out.push(p);
        }
        let old_topic = apkaudio_contracts::topics::discovery(&by.protocol, old_id).ok();
        for (detail, topic) in s.links.iter_mut() {
            if old_topic.as_ref() == Some(topic) {
                *topic = new_topic.clone();
                s.linked.remove(detail);
            }
        }
        out.extend(unsaid_links(s));
        (s.client.clone(), out)
    });
    say(client, out);
}

/// The hunter retracted the row at `detail_topic`: retract its link too, so a
/// vanished service does not leave a `presence_topic` leaf behind on its own.
pub fn unlink(detail_topic: &str) {
    let (client, out) = with(|s| {
        let had = s.links.remove(detail_topic).is_some();
        let said = s.linked.remove(detail_topic);
        let out = if had && said {
            vec![Publication { topic: format!("{detail_topic}/{LINK_LEAF}"), payload: String::new() }]
        } else {
            Vec::new()
        };
        (s.client.clone(), out)
    });
    say(client, out);
}

/// Read `presence_protocols` and `presence_inactive_after_s` out of a plugin's
/// config section. `None` when the plugin declares no protocols — it reports
/// no devices, and gets no session.
pub fn settings_from_config(config: &Value, token: &str) -> Option<(Vec<String>, Option<Duration>)> {
    let section = config
        .as_object()?
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(token))
        .map(|(_, s)| s)?;
    let protocols: Vec<String> = section
        .get(KEY_PROTOCOLS)?
        .as_str()?
        .split(',')
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect();
    if protocols.is_empty() {
        return None;
    }
    let after = section
        .get(KEY_INACTIVE_AFTER)
        .and_then(Value::as_str)
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(Duration::from_secs)
        .filter(|d| !d.is_zero());
    Some((protocols, after))
}

/// Start the presence session and the one expiry tick for this process.
///
/// Called by [`crate::serve_group`] for a plugin whose `config.ini` declares
/// `presence_protocols`, and directly by a plugin not built on the runner.
/// Idempotent: a second call does nothing.
pub fn start(token: &str, host: &str, port: u16, protocols: Vec<String>, inactive_after: Option<Duration>) {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_err() {
        return;
    }

    let mut options = MqttOptions::new(format!("apk-presence-{token}-{}", std::process::id()), host, port);
    options.set_keep_alive(Duration::from_secs(30));
    if let Some((username, password)) = apkaudio_contracts::broker_auth::credentials() {
        options.set_credentials(username, password);
    }
    let (client, mut connection) = Client::new(options, 256);
    with(|s| {
        // Sightings before `start` were held by the booting tracker; keep them,
        // and give the tracker the clock it should have had.
        s.tracker.inactive_after_ms = inactive_after.map(|d| d.as_millis() as i64);
        s.protocols = protocols.clone();
        s.token = token.to_string();
        s.client = Some(client.clone());
    });
    println!(
        "🛰️  [{token}] presence: {} — offline after {}",
        protocols.join(", "),
        inactive_after.map(|d| format!("{}s unseen", d.as_secs())).unwrap_or_else(|| "a departure".into())
    );

    let label = format!("{token}:presence");
    std::thread::Builder::new()
        .name(label.clone())
        .spawn(move || {
            let mut backoff = apkaudio_contracts::broker_backoff::Backoff::new();
            let filters: Vec<String> = protocols
                .iter()
                .filter_map(|p| apkaudio_contracts::topics::discovery_wildcard(Some(p)).ok())
                .collect();
            for event in connection.iter() {
                let Some(event) = apkaudio_contracts::broker_backoff::step(
                    "presence",
                    &mut backoff,
                    event,
                    |e| matches!(e, rumqttc::ConnectionError::ConnectionRefused(_)),
                ) else {
                    continue;
                };
                match event {
                    Event::Incoming(Packet::ConnAck(_)) => {
                        with(|s| {
                            s.tracker.begin_readback();
                            s.connected_at = Some(Instant::now());
                        });
                        for f in &filters {
                            let _ = client.try_subscribe(f.clone(), QoS::AtLeastOnce);
                        }
                    }
                    // Only the retained replay is read back. A live publish on
                    // these topics is this process's own write coming home.
                    Event::Incoming(Packet::Publish(p)) if p.retain => {
                        with(|s| s.tracker.restore(&p.topic, &p.payload));
                    }
                    _ => {}
                }
            }
        })
        .expect("the presence session starts");

    std::thread::Builder::new()
        .name(format!("{label}:tick"))
        .spawn(move || loop {
            std::thread::sleep(TICK);
            let (client, out) = with(|s| {
                let now = now_ms();
                let mut out = Vec::new();
                if s.tracker.reading_back() && s.connected_at.is_some_and(|at| at.elapsed() >= READBACK) {
                    out = s.tracker.finish_readback(now);
                    if let Some(client) = &s.client {
                        for p in &s.protocols {
                            if let Ok(f) = apkaudio_contracts::topics::discovery_wildcard(Some(p)) {
                                let _ = client.try_unsubscribe(f);
                            }
                        }
                    }
                    let (online, offline) = s.tracker.counts();
                    println!(
                        "🛰️  [{}] presence read back: {online} online, {offline} offline; {} written",
                        s.token,
                        out.len()
                    );
                    out.extend(unsaid_links(s));
                }
                let expired = s.tracker.expire(now);
                for p in &expired {
                    println!("⚪ [{}] {} offline (not seen)", s.token, p.topic);
                }
                out.extend(expired);
                (s.client.clone(), out)
            });
            say(client, out);
        })
        .expect("the presence tick starts");
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_789_000_000_000;
    const AFTER: Duration = Duration::from_secs(90);

    fn cast() -> Sighting {
        Sighting::new("chromecast", "10.0.0.77").class("Speaker").made_by("Google", "Nest Audio")
    }

    fn doc(p: &Publication) -> Value {
        serde_json::from_str(&p.payload).unwrap()
    }

    fn iso(ms: i64) -> Value {
        Value::String(iso_from_unix_ms(ms))
    }

    fn live() -> Tracker {
        Tracker::new(Some(AFTER))
    }

    #[test]
    fn presence_a_new_device_is_one_publish_with_last_online_set() {
        let mut t = live();
        let p = t.seen(&cast(), T0).unwrap().expect("a new device is said");
        assert_eq!(p.topic, "APK.audio/Discovery/chromecast/chromecast:10.0.0.77");
        let d = doc(&p);
        assert_eq!(d["lastOnline"], iso(T0));
        assert_eq!(d["lastDiscovered"], iso(T0));
        assert_eq!(d["lastOffline"], Value::Null);
        // It is a legal document by the contract's own reader, and reads online.
        let parsed = discovery_presence::parse(p.payload.as_bytes()).expect("presence");
        assert!(discovery_presence::is_online(&parsed));
    }

    /// The owner's rule in one assertion: the captured body is status only.
    #[test]
    fn presence_the_published_body_is_exactly_the_three_keys() {
        let mut t = live();
        let mut said = vec![t.seen(&cast().serial("AA:BB").firmware("1.56").notes("x"), T0).unwrap().unwrap()];
        said.extend(t.expire(T0 + 100_000));
        said.extend(t.seen(&cast(), T0 + 200_000).unwrap());
        said.push(t.gone(&cast().device_id(), T0 + 210_000).unwrap());
        assert_eq!(said.len(), 4);
        for p in said {
            let keys: BTreeSet<String> = doc(&p).as_object().unwrap().keys().cloned().collect();
            assert_eq!(
                keys,
                ["lastDiscovered", "lastOffline", "lastOnline"].iter().map(|k| k.to_string()).collect(),
                "{}",
                p.payload
            );
        }
    }

    #[test]
    fn presence_steady_sightings_publish_nothing() {
        let mut t = live();
        t.seen(&cast(), T0).unwrap();
        let mut writes = 0;
        // Ten minutes of announcements every 5 s, and the tick between them.
        for step in 1..=120 {
            let now = T0 + step * 5_000;
            writes += t.seen(&cast(), now).unwrap().into_iter().count();
            writes += t.expire(now).len();
        }
        assert_eq!(writes, 0);
    }

    #[test]
    fn presence_an_identity_change_publishes_nothing() {
        let mut t = live();
        t.seen(&cast(), T0).unwrap();
        let moved = cast().firmware("1.56").notes("16 channel(s)").class("Speaker Group");
        assert!(t.seen(&moved, T0 + 30_000).unwrap().is_none());
    }

    #[test]
    fn presence_expiry_is_one_publish_with_last_offline_at_the_expiry_time() {
        let mut t = live();
        t.seen(&cast(), T0).unwrap();
        t.seen(&cast(), T0 + 20_000).unwrap();
        assert!(t.expire(T0 + 110_000).is_empty(), "exactly inactive_after is not yet expired");
        // The tick that notices is late; the stamp is not.
        let out = t.expire(T0 + 114_000);
        assert_eq!(out.len(), 1);
        let d = doc(&out[0]);
        assert_eq!(d["lastOffline"], iso(T0 + 110_000));
        assert_eq!(d["lastDiscovered"], iso(T0 + 20_000), "the real last sighting");
        assert_eq!(d["lastOnline"], iso(T0));
        assert!(!discovery_presence::is_online(&discovery_presence::parse(out[0].payload.as_bytes()).unwrap()));
        assert!(t.expire(T0 + 500_000).is_empty(), "said once");
    }

    #[test]
    fn presence_reappearing_updates_last_online_and_keeps_last_offline() {
        let mut t = live();
        t.seen(&cast(), T0).unwrap();
        t.expire(T0 + 100_000);
        let back = t.seen(&cast(), T0 + 200_000).unwrap().expect("a return is a transition");
        let d = doc(&back);
        assert_eq!(d["lastOnline"], iso(T0 + 200_000));
        assert_eq!(d["lastOffline"], iso(T0 + 90_000));
        assert_eq!(d["lastDiscovered"], iso(T0 + 200_000));
    }

    /// `lastDiscovered` is the real last sighting, and still never a write of
    /// its own: across a whole life of sightings it only ever moves in a
    /// document that is also a transition.
    #[test]
    fn presence_last_discovered_changes_only_inside_a_transition_publish() {
        let mut t = live();
        let mut said: Vec<Value> = Vec::new();
        let mut now = T0;
        for spell in 0..3 {
            for _ in 0..20 {
                said.extend(t.seen(&cast(), now).unwrap().map(|p| doc(&p)));
                said.extend(t.expire(now).iter().map(doc));
                now += 4_000;
            }
            if spell < 2 {
                now += 200_000;
                said.extend(t.expire(now).iter().map(doc));
            }
        }
        // Three arrivals and two expiries — nothing else, however many sightings.
        assert_eq!(said.len(), 5, "{said:?}");
        for pair in said.windows(2) {
            let moved_status = pair[0]["lastOnline"] != pair[1]["lastOnline"] || pair[0]["lastOffline"] != pair[1]["lastOffline"];
            assert!(moved_status, "every publish is a transition: {pair:?}");
        }
    }

    #[test]
    fn presence_a_departure_is_offline_since_now_once() {
        let mut t = Tracker::new(None);
        let id = cast().device_id();
        t.seen(&cast(), T0).unwrap();
        let out = t.gone(&id, T0 + 7_000).expect("departure said");
        assert_eq!(doc(&out)["lastOffline"], iso(T0 + 7_000));
        assert_eq!(doc(&out)["lastDiscovered"], iso(T0));
        assert!(t.gone(&id, T0 + 8_000).is_none());
        // Departure-only trackers never expire a sighted device on a clock.
        t.seen(&cast(), T0 + 9_000).unwrap();
        assert!(t.expire(T0 + 10_000_000).is_empty());
    }

    #[test]
    fn presence_a_restart_keeps_the_timestamps_and_does_not_flap() {
        let mut before = live();
        let said = before.seen(&cast(), T0).unwrap().unwrap();

        // The process restarts an hour later. The hunter sights the device
        // before the broker's replay arrives, which is the order it happens in.
        let boot = T0 + 3_600_000;
        let mut after = Tracker::booting(Some(AFTER));
        assert!(after.seen(&cast(), boot).unwrap().is_none());
        after.restore(&said.topic, said.payload.as_bytes());
        let out = after.finish_readback(boot + 3_000);
        assert!(out.is_empty(), "identical to what the broker holds: nothing written, got {out:?}");

        // Steady afterwards, and when it does go, lastOnline is still the first boot's.
        for step in 1..=10 {
            assert!(after.seen(&cast(), boot + step * 5_000).unwrap().is_none());
            assert!(after.expire(boot + step * 5_000).is_empty());
        }
        let gone = after.expire(boot + 50_000 + 95_000);
        assert_eq!(gone.len(), 1);
        let d = doc(&gone[0]);
        assert_eq!(d["lastOnline"], iso(T0));
        assert_eq!(d["lastDiscovered"], iso(boot + 50_000));
    }

    #[test]
    fn presence_a_retained_device_nobody_sights_after_restart_expires_on_the_normal_clock() {
        let mut before = live();
        let said = before.seen(&cast(), T0).unwrap().unwrap();

        let boot = T0 + 3_600_000;
        let mut after = Tracker::booting(Some(AFTER));
        after.restore(&said.topic, said.payload.as_bytes());
        assert!(after.finish_readback(boot).is_empty(), "adopted, not rewritten");
        assert!(after.expire(boot + 60_000).is_empty(), "not before inactive_after from the connect");
        let out = after.expire(boot + 95_000);
        assert_eq!(out.len(), 1);
        let d = doc(&out[0]);
        assert_eq!(d["lastOffline"], iso(boot + 90_000));
        assert_eq!(d["lastDiscovered"], iso(T0), "the last sighting anyone recorded, not the adoption");
        assert_eq!(d["lastOnline"], iso(T0));
    }

    #[test]
    fn presence_a_departures_only_plugin_expires_an_unsighted_retained_device_after_the_grace() {
        let mut before = Tracker::new(None);
        let said = before.seen(&cast(), T0).unwrap().unwrap();

        let boot = T0 + 3_600_000;
        let mut after = Tracker::booting(None);
        after.restore(&said.topic, said.payload.as_bytes());
        assert!(after.finish_readback(boot).is_empty());
        let grace = ADOPT_GRACE.as_millis() as i64;
        assert!(after.expire(boot + grace).is_empty());
        let out = after.expire(boot + grace + 5_000);
        assert_eq!(out.len(), 1);
        assert_eq!(doc(&out[0])["lastOffline"], iso(boot + grace));
    }

    #[test]
    fn presence_a_device_retained_offline_that_is_back_gets_a_new_last_online() {
        let mut before = live();
        before.seen(&cast(), T0).unwrap();
        let gone = before.expire(T0 + 100_000).remove(0);

        let boot = T0 + 3_600_000;
        let mut after = Tracker::booting(Some(AFTER));
        after.seen(&cast(), boot).unwrap();
        after.restore(&gone.topic, gone.payload.as_bytes());
        let out = after.finish_readback(boot + 3_000);
        assert_eq!(out.len(), 1);
        let d = doc(&out[0]);
        assert_eq!(d["lastOnline"], iso(boot));
        assert_eq!(d["lastOffline"], iso(T0 + 90_000), "the history before the restart is kept");
    }

    #[test]
    fn presence_a_reconnect_refills_an_empty_broker_and_is_silent_to_a_full_one() {
        let mut t = live();
        let said = t.seen(&cast(), T0).unwrap().unwrap();

        t.begin_readback();
        assert_eq!(t.finish_readback(T0 + 10_000).len(), 1, "broker lost its store: say it again");

        t.begin_readback();
        t.restore(&said.topic, said.payload.as_bytes());
        assert!(t.finish_readback(T0 + 20_000).is_empty());
    }

    #[test]
    fn presence_an_older_identity_document_is_replaced_or_retracted_on_boot() {
        let v1 = br#"{"schemaVersion":1,"protocol":"chromecast","deviceId":"chromecast:10.0.0.77","make":"Google"}"#;
        let sighted = cast().topic().unwrap();
        let unsighted = "APK.audio/Discovery/chromecast/chromecast:10.0.0.99";
        let mut t = Tracker::booting(Some(AFTER));
        t.seen(&cast(), T0).unwrap();
        t.restore(&sighted, v1);
        t.restore(unsighted, v1);
        let out = t.finish_readback(T0 + 3_000);
        assert_eq!(out.len(), 2, "{out:?}");
        let by_topic: BTreeMap<_, _> = out.iter().map(|p| (p.topic.as_str(), p.payload.as_str())).collect();
        assert!(discovery_presence::parse(by_topic[sighted.as_str()].as_bytes()).is_some());
        assert_eq!(by_topic[unsighted], "", "retracted");
    }

    /// Measured 2026-09-17 on DNS-SD: a Cast group said `…local` online at
    /// 12:06:17.281 and `48:D6:…` online a millisecond later — one box, two
    /// documents, and the first would have said online for ever.
    #[test]
    fn presence_a_retired_id_is_retracted_not_said_offline() {
        let mut t = Tracker::new(None);
        let by_name = Sighting::new("dnssd", "speaker.local");
        let by_mac = Sighting::new("dnssd", "speaker.local").serial("48:D6:D5:8D:D6:B7");
        t.seen(&by_name, T0).unwrap().unwrap();
        t.seen(&by_mac, T0 + 1).unwrap().unwrap();
        let out = t.retire(&by_name.device_id()).expect("retracted");
        assert_eq!(out.topic, by_name.topic().unwrap());
        assert_eq!(out.payload, "");
        assert!(t.retire(&by_name.device_id()).is_none(), "once");
        assert_eq!(t.counts(), (1, 0));
    }

    #[test]
    fn presence_an_id_retired_during_a_read_back_is_not_adopted_from_the_replay() {
        let by_name = Sighting::new("dnssd", "speaker.local");
        let by_mac = Sighting::new("dnssd", "speaker.local").serial("48:D6:D5:8D:D6:B7");
        let old = Tracker::new(None).seen(&by_name, T0).unwrap().unwrap();

        let boot = T0 + 3_600_000;
        let mut t = Tracker::booting(None);
        t.seen(&by_name, boot).unwrap();
        t.seen(&by_mac, boot + 1).unwrap();
        assert!(t.retire(&by_name.device_id()).is_none(), "held");
        t.restore(&old.topic, old.payload.as_bytes());
        let out = t.finish_readback(boot + 3_000);
        let by_topic: BTreeMap<_, _> = out.iter().map(|p| (p.topic.as_str(), p.payload.as_str())).collect();
        assert_eq!(by_topic[old.topic.as_str()], "", "retracted: {out:?}");
        assert!(discovery_presence::parse(by_topic[by_mac.topic().unwrap().as_str()].as_bytes()).is_some());
        assert_eq!(t.counts(), (1, 0), "the old id is not adopted");
        assert!(t.expire(boot + 10_000_000).is_empty());
    }

    #[test]
    fn presence_writes_are_held_while_reading_back() {
        let mut t = Tracker::booting(Some(AFTER));
        assert!(t.seen(&cast(), T0).unwrap().is_none());
        assert!(t.expire(T0 + 1_000_000).is_empty());
        assert_eq!(t.finish_readback(T0 + 1_000_001).len(), 1);
    }

    #[test]
    fn presence_settings_come_from_the_plugin_section() {
        let config = crate::ini_to_json("[dante]\npresence_protocols = dante\npresence_inactive_after_s = 360\n");
        let (protocols, after) = settings_from_config(&config, "dante").unwrap();
        assert_eq!(protocols, vec!["dante".to_string()]);
        assert_eq!(after, Some(Duration::from_secs(360)));
        let departures = crate::ini_to_json("[printers]\npresence_protocols = printers\npresence_inactive_after_s = 0\n");
        assert_eq!(settings_from_config(&departures, "printers").unwrap().1, None);
        assert!(settings_from_config(&crate::ini_to_json("[osc]\nenabled = true\n"), "osc").is_none());
    }
}
