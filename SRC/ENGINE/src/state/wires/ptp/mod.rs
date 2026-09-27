// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! PTP: the sniffer's clocks, Plugin-PTP's clocks, and clocks named by stream SDPs.

pub(in crate::state) mod model;
pub(in crate::state) mod record;
pub(in crate::state) mod view;
#[cfg(test)]
mod tests;
