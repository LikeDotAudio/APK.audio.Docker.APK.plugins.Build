// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Shim: `main.rs` loads this file with `#[path = "Killer.rs"]`. The killer
//! lives in `killer/`; when `main.rs` says plain `pub mod killer;`, delete this.
#[path = "killer/mod.rs"]
mod folder;
pub use folder::*;
