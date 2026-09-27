// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The engine's startup steps, each called once, in order, from `main()`.
//!
//! Only `mod` and `use` lines.

mod banner;
mod compose_file;
mod config;
mod health;

pub(crate) use banner::print as banner;
pub(crate) use config::EngineConfig;
pub use health::update_health_stamp;
