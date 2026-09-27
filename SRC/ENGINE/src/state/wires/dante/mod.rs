// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Dante, as the controller describes it on the bus.

pub(in crate::state) mod record;
pub(in crate::state) mod evidence;
pub(in crate::state) mod flows;
pub(in crate::state) mod view;
#[cfg(test)]
mod tests;
