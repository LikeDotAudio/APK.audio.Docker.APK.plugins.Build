// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `LiveTable`: a map of discovered things that can be read like any map and
//! changed only by sighting, touching, reaping and retraction.

use std::borrow::Borrow;
use std::collections::BTreeMap;
use std::ops::Deref;

use serde::{Serialize, Serializer};

use super::agents::AgentPulses;
use super::model::{Death, Discovered, KnownBy, Seen};
use crate::state::{iso_now, DeathRecord};

/// A table key, and how it reads as a graveyard id.
pub trait TableKey: Ord + Clone {
    fn text(&self) -> String;
}

impl TableKey for String {
    fn text(&self) -> String {
        self.clone()
    }
}

impl TableKey for (String, String, String) {
    fn text(&self) -> String {
        format!("{}/{}/{}", self.0, self.1, self.2)
    }
}

/// The live table. `Deref` gives every read a `BTreeMap` has; there is
/// deliberately no `DerefMut`, so `remove`, `retain` and `clear` do not exist
/// on it.
#[derive(Debug, Clone)]
pub struct LiveTable<K: TableKey, T: Discovered> {
    rows: BTreeMap<K, T>,
}

impl<K: TableKey, T: Discovered> Default for LiveTable<K, T> {
    fn default() -> Self {
        Self { rows: BTreeMap::new() }
    }
}

impl<K: TableKey, T: Discovered> Deref for LiveTable<K, T> {
    type Target = BTreeMap<K, T>;
    fn deref(&self) -> &Self::Target {
        &self.rows
    }
}

impl<K: TableKey + Serialize, T: Discovered + Serialize> Serialize for LiveTable<K, T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.rows.serialize(s)
    }
}

impl<K: TableKey, T: Discovered> LiveTable<K, T> {
    pub fn new() -> Self {
        Self::default()
    }

    fn seen(&self, key: &K, row: &T, news: bool) -> Seen {
        if !news {
            return Seen::default();
        }
        let excite = match row.known_by() {
            KnownBy::Reported { .. } => None,
            _ => row.plugin(),
        };
        Seen { news, excite, exhume: Some((row.kind(), row.grave_id(&key.text()))) }
    }

    /// A sighting that carries the whole row: put it on the table (replacing
    /// what was there).
    pub fn see(&mut self, key: K, row: T) -> Seen {
        let seen = self.seen(&key, &row, !self.rows.contains_key(&key));
        self.rows.insert(key, row);
        seen
    }

    /// A sighting folded into the row in place: the row, made by `make` when
    /// the table was not holding it, and what the sighting did.
    pub fn see_with(&mut self, key: K, make: impl FnOnce() -> T) -> (&mut T, Seen) {
        let news = !self.rows.contains_key(&key);
        if news {
            let row = make();
            let seen = self.seen(&key, &row, true);
            self.rows.insert(key.clone(), row);
            (self.rows.get_mut(&key).expect("just inserted"), seen)
        } else {
            (self.rows.get_mut(&key).expect("held"), Seen::default())
        }
    }

    /// The thing at `key` was proven again; false when the table does not hold it.
    pub fn touch<Q: ?Sized + Ord>(&mut self, key: &Q, now: u64) -> bool
    where
        K: Borrow<Q>,
    {
        match self.rows.get_mut(key) {
            Some(row) => {
                row.stamp(now);
                true
            }
            None => false,
        }
    }

    /// Change a row in place. Changing is not leaving: there is no way out
    /// of the table through this.
    pub fn get_mut<Q: ?Sized + Ord>(&mut self, key: &Q) -> Option<&mut T>
    where
        K: Borrow<Q>,
    {
        self.rows.get_mut(key)
    }

    pub fn values_mut(&mut self) -> std::collections::btree_map::ValuesMut<'_, K, T> {
        self.rows.values_mut()
    }

    pub fn iter_mut(&mut self) -> std::collections::btree_map::IterMut<'_, K, T> {
        self.rows.iter_mut()
    }

    /// Someone said it left (its agent retracted it, the kernel dropped its
    /// node, the patrol's probe failed). `None` when the table does not hold it.
    /// The death may orphan its plugin; the caller says otherwise by clearing
    /// `may_orphan`.
    pub fn retract<Q: ?Sized + Ord>(&mut self, key: &Q, now: u64, reason: String) -> Option<Death>
    where
        K: Borrow<Q>,
    {
        let (key, row) = self.rows.remove_entry(key)?;
        Some(death(&key.text(), &row, now, reason, true))
    }

    /// Every row not proven inside `ttl`, dead of silence, in the row's own words.
    pub fn reap(&mut self, now: u64, ttl: u64) -> Vec<Death> {
        let dead: Vec<K> =
            self.rows.iter().filter(|(_, r)| now.saturating_sub(r.verified_at()) > ttl).map(|(k, _)| k.clone()).collect();
        dead.into_iter()
            .filter_map(|k| {
                let row = self.rows.remove(&k)?;
                let silent = now.saturating_sub(row.verified_at());
                let reason = row.silence(silent, ttl);
                Some(death(&k.text(), &row, now, reason, true))
            })
            .collect()
    }

    /// Every REPORTED row whose agent is not live: its last word is not a
    /// fact about the world. These deaths never orphan the plugin — it is the
    /// agent, and it is already gone.
    pub fn reap_agents(&mut self, now: u64, agents: &AgentPulses) -> Vec<Death> {
        let dead: Vec<(K, String)> = self
            .rows
            .iter()
            .filter_map(|(k, r)| match r.known_by() {
                KnownBy::Reported { agent } => agents.dead(&agent, now).map(|why| (k.clone(), why)),
                _ => None,
            })
            .collect();
        dead.into_iter()
            .filter_map(|(k, why)| {
                let row = self.rows.remove(&k)?;
                Some(death(&k.text(), &row, now, why, false))
            })
            .collect()
    }

    /// Does any live row here serve `plugin`?
    pub fn serving(&self, plugin: &str, now: u64) -> bool {
        self.rows.values().any(|r| r.plugin().as_deref() == Some(plugin) && r.serves(now))
    }

    /// Every plugin a live row here serves.
    pub fn serving_plugins(&self, now: u64) -> std::collections::BTreeSet<String> {
        self.rows.values().filter(|r| r.serves(now)).filter_map(|r| r.plugin()).collect()
    }
}

/// The one shape of a death record, read off the row.
fn death<T: Discovered>(key: &str, row: &T, now: u64, reason: String, may_orphan: bool) -> Death {
    let last_seen = row.verified_at();
    Death {
        record: DeathRecord {
            id: row.grave_id(key),
            kind: row.kind(),
            protocol: row.protocol(),
            label: row.label(),
            ip: row.address(),
            first_seen: row.first_seen(),
            last_seen,
            died_at: now,
            iso_died: iso_now(),
            silent_secs: now.saturating_sub(last_seen),
            reason,
            topics: row.owned_topics(),
            orphaned_service: None,
            can_probe: row.can_probe(),
        },
        plugin: row.plugin(),
        may_orphan,
    }
}
