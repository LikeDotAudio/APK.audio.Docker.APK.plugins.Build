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

use rumqttc::{Client, Event, MqttOptions, Packet, QoS};

mod config;
mod document;

pub use config::{settings_from_config, KEY_INACTIVE_AFTER, KEY_PROTOCOLS};
mod tracker;

pub use tracker::Tracker;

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

/// The leaf under a hunter's `Device/…` prefix that names its presence topic.
pub const LINK_LEAF: &str = "presence_topic";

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
        s.tracker.set_inactive_after(inactive_after);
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
