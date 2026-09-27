// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The four calls a hunter makes: each is a lock, a tracker call and a `say`.
//!
//! NONE OF THEM BLOCKS ON THE BUS. Call them from a plain thread or from a
//! `tokio::spawn` task alike: `say` hands the write to presence's own speaker
//! thread, so a broker that has gone away never parks the caller — not even a
//! runtime worker with a full request queue behind it. PLAN-3369.01.

use apkaudio_contracts::device_publish::{Publication, Sighting};

use super::shared::{now_ms, say, unsaid_links, with};
use super::{KEY_PROTOCOLS, LINK_LEAF};

/// A hunter saw a device. Cheap to call on every announcement: a device that
/// is already online costs a map lookup and writes nothing.
///
/// `detail_topic` is the hunter's own `System/Protocols/{proto}/Device/…`
/// prefix for this device when it still writes one — the Discovered mirror
/// joins its rows to presence through it. The identity in `sighting` is used
/// for the device id and the topic, and nothing of it is published.
///
/// Never waits on the broker; see the note at the top of this file.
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
/// Never waits on the broker, like [`seen`].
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
