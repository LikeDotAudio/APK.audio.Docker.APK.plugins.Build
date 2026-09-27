// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! What every handler is handed: the engine's state, the plugin supervisor
//! and the sweep trigger, carried together so no handler lists all three.

use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use crate::launcher::Launcher;
use crate::state::DiscoveryState;

#[derive(Clone)]
pub(super) struct Ctx {
    pub(super) state: Arc<Mutex<DiscoveryState>>,
    pub(super) launcher: Arc<Mutex<Launcher>>,
    pub(super) trigger_tx: Sender<()>,
}
