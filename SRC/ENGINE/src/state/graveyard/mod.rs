// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The graveyard: reaping the silent, orphaning plugins, resurrecting on a probe.

pub(in crate::state) mod model;
pub(in crate::state) mod reap;
pub(in crate::state) mod orphans;
pub(in crate::state) mod resurrect;
#[cfg(test)]
mod tests;
