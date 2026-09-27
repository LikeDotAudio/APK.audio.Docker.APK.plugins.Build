// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The one thread that reads the broker, and the bus-up clock the idle
//! reaper consults.
//!
//! Only `mod` and `use` lines.

mod connection;
mod route;
mod subscribe;
mod uptime;

pub(crate) use connection::spawn;
pub(crate) use uptime::is_steady;
