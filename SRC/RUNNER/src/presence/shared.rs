// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The one process-wide handle: the tracker, the session's client and the
//! link book-keeping behind one mutex, and publishing outside it — on a thread
//! of its own, never the caller's.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use apkaudio_contracts::device_publish::Publication;
use rumqttc::{Client, QoS};

use super::{Tracker, LINK_LEAF};

pub(super) struct Shared {
    pub(super) tracker: Tracker,
    pub(super) client: Option<Client>,
    pub(super) protocols: Vec<String>,
    pub(super) connected_at: Option<Instant>,
    pub(super) token: String,
    /// `{hunter detail prefix: presence topic}`, and which have been written.
    pub(super) links: BTreeMap<String, String>,
    pub(super) linked: BTreeSet<String>,
    pub(super) warned_unstarted: bool,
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

pub(super) fn with<R>(f: impl FnOnce(&mut Shared) -> R) -> R {
    let mut guard = shared().lock().unwrap_or_else(|e| e.into_inner());
    f(&mut guard)
}

/// Publish OUTSIDE the lock, and OFF THE CALLER'S THREAD. PLAN-3369.01.
///
/// Not `try_publish`: that drops on a full queue, and a first boot says every
/// device at once. Not a blocking `publish` under the lock: that deadlocks
/// against the session thread, which takes the lock to read back. And not a
/// blocking `publish` here either, which is what this was: `seen`/`gone` are
/// called from each plugin's own context, `tokio::spawn` tasks among them
/// (PLUGIN:VISA's heartbeat daemon calls `seen` from one) — with the broker
/// away long enough for the session's queue of 256 to fill, the next
/// transition parked that runtime worker, and every other task on it with it.
///
/// So the publications go down an unbounded channel to one [`speaker`] thread
/// that does the blocking `publish` — it may wait as long as the broker is
/// gone, because nothing else runs on it. Order is kept: one channel, one
/// thread. What can pile up is transitions, not sightings (a device already
/// online writes nothing), so an outage costs memory in proportion to devices
/// that came and went during it.
pub(super) fn say(client: Option<Client>, publications: Vec<Publication>) {
    let Some(client) = client else {
        return;
    };
    if publications.is_empty() {
        return;
    }
    let _ = speaker().send((client, publications));
}

/// The one thread that waits on the session's request queue for [`say`].
/// Started on first use, and it lives as long as the process.
fn speaker() -> &'static Sender<(Client, Vec<Publication>)> {
    static SPEAKER: OnceLock<Sender<(Client, Vec<Publication>)>> = OnceLock::new();
    SPEAKER.get_or_init(|| {
        let (tx, rx) = channel::<(Client, Vec<Publication>)>();
        std::thread::Builder::new()
            .name("presence:speaker".into())
            .spawn(move || {
                for (client, publications) in rx {
                    for p in publications {
                        let _ = client.publish(p.topic, QoS::AtLeastOnce, true, p.payload);
                    }
                }
            })
            .expect("the presence speaker starts");
        tx
    })
}

/// The links not yet written, once the read-back is over.
pub(super) fn unsaid_links(s: &mut Shared) -> Vec<Publication> {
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

pub(super) fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or_default()
}

/// THE OUTAGE, for presence. PLAN-3369.01; the pumps' version is
/// `republish::outage_tests::a_dead_broker_never_parks_the_pump`.
#[cfg(test)]
mod outage_tests {
    use super::say;
    use apkaudio_contracts::device_publish::Publication;
    use std::time::{Duration, Instant};

    /// 1,000 transitions said to a broker that is not there, and the caller
    /// back in well under a second.
    ///
    /// The connection is held and never iterated — the session thread asleep in
    /// `broker_backoff` — so the queue fills at 10 and stays full. Against the
    /// blocking `publish` this does not fail, it HANGS on transition eleven, so
    /// the calls run on their own thread and the verdict is a join with a
    /// deadline. The calling thread stands in for a plugin's tokio worker.
    #[test]
    fn a_dead_broker_never_parks_the_caller() {
        let options = rumqttc::MqttOptions::new("apk-presence-outage-test", "127.0.0.1", 9);
        let (client, connection) = rumqttc::Client::new(options, 10);

        let (done_tx, done_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for n in 0..1_000u32 {
                say(
                    Some(client.clone()),
                    vec![Publication {
                        topic: format!("APK.audio/Discovery/test/outage-{n}"),
                        payload: "{}".into(),
                    }],
                );
            }
            let _ = done_tx.send(());
        });

        let asked = Instant::now();
        done_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("1,000 transitions did not come back in 5 s -- the caller is parked on a full MQTT queue");
        assert!(asked.elapsed() < Duration::from_secs(1), "took {:?}", asked.elapsed());
        // Closing the channel lets the speaker's parked send return, and the
        // rest fail fast, so it does not sit on this client for ever.
        drop(connection);
    }
}
