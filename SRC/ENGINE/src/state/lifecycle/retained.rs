// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! What is NOT a discovered thing: an agent's retained documents mirrored as
//! the bus says them (presence documents, presence links), and the fields of
//! one row. These follow the bus word for word — a zero-length payload is the
//! MQTT erase, so the mirror forgets that one document or field. No thing
//! leaves a live table through here.

use std::collections::BTreeMap;
use std::ops::Deref;

/// One agent's retained documents, by topic (or by the key it files them under).
#[derive(Debug, Clone)]
pub struct RetainedMirror<K: Ord, V> {
    docs: BTreeMap<K, V>,
}

impl<K: Ord, V> Default for RetainedMirror<K, V> {
    fn default() -> Self {
        Self { docs: BTreeMap::new() }
    }
}

impl<K: Ord, V> Deref for RetainedMirror<K, V> {
    type Target = BTreeMap<K, V>;
    fn deref(&self) -> &Self::Target {
        &self.docs
    }
}

impl<K: Ord, V> RetainedMirror<K, V> {
    pub fn new() -> Self {
        Self::default()
    }

    /// The bus said `key`: `Some` is the document, `None` its erasure.
    pub fn said(&mut self, key: K, doc: Option<V>) {
        match doc {
            Some(v) => {
                self.docs.insert(key, v);
            }
            None => {
                self.docs.remove(&key);
            }
        }
    }
}

/// One field of a row as the bus said it: an empty value clears that field,
/// never the row.
pub fn say_field(fields: &mut BTreeMap<String, String>, field: String, value: String) {
    if value.is_empty() {
        fields.remove(&field);
    } else {
        fields.insert(field, value);
    }
}
