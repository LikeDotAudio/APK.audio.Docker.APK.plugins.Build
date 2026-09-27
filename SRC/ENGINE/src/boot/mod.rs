// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The engine's startup steps, each called once, in order, from `main()`.
//!
//! Only `mod` and `use` lines.

mod banner;
mod compose_file;
mod config;
mod first_words;
mod health;
mod http;
mod sentinel;
mod sniffers;
mod stores;
mod watchers;

pub(crate) use banner::print as banner;
pub(crate) use config::EngineConfig;
pub(crate) use first_words::say as first_words;
pub use health::update_health_stamp;
pub(crate) use http::start as http;
pub(crate) use sentinel::start as sentinel;
pub(crate) use sniffers::start as sniffers;
pub(crate) use stores::build as stores;
pub(crate) use watchers::start as watchers;
