// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! What the engine reports: its MQTT counters and the `/api/status` snapshot.

pub(in crate::state) mod counters;
pub(in crate::state) mod status;
pub mod setup;
