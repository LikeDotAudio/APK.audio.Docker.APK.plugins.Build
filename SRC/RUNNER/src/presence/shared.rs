// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The one process-wide handle: the tracker, the session's client and the
//! link book-keeping behind one mutex, and publishing outside it.

use std::collections::{BTreeMap, BTreeSet};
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

/// Publish OUTSIDE the lock, blocking. `try_publish` drops on a full queue,
/// and a first boot says every device at once; blocking under the lock would
/// deadlock against the session thread, which takes the lock to read back.
pub(super) fn say(client: Option<Client>, publications: Vec<Publication>) {
    let Some(client) = client else {
        return;
    };
    for p in publications {
        let _ = client.publish(p.topic, QoS::AtLeastOnce, true, p.payload);
    }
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
