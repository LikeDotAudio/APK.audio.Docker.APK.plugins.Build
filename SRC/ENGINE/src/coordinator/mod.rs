// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The event coordinator: one loop receives every `DiscoveryMsg` and hands
//! it to the handler for its arm.
//!
//! Only `mod` and `use` lines.

mod bus_records;
mod context;
mod dante;
mod dispatch;
mod mdns;
mod msg;
mod ptp;
mod sap;
mod scanner;
mod serial;
#[cfg(test)]
mod test_support;
mod tick;

pub(crate) use context::Ctx;
pub(crate) use dispatch::run;
pub use msg::DiscoveryMsg;
