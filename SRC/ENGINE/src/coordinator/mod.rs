// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The event coordinator: one loop receives every `DiscoveryMsg` and hands
//! it to the handler for its arm.
//!
//! Only `mod` and `use` lines.

mod msg;

pub use msg::DiscoveryMsg;
