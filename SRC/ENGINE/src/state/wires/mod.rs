// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! One file per wire the engine hears: the records it keeps and the views it serves.

pub(in crate::state) mod passive;
pub(crate) mod visa_serial;
pub(in crate::state) mod serial;
pub(in crate::state) mod midi;
pub(in crate::state) mod hardware;
pub(in crate::state) mod ravenna;
pub(in crate::state) mod ptp;
pub(in crate::state) mod dante;
pub(in crate::state) mod reported;
