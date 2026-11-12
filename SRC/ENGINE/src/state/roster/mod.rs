// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The device roster: every wire folded by MAC into one row per box.

pub(in crate::state) mod model;
pub(in crate::state) mod place;
pub(in crate::state) mod build;
mod models;
#[cfg(test)]
mod tests;
