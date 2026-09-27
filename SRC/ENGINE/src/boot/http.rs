// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! 1. The HTTP status page: give it the bus, then start it.

use crate::http_server;
use crate::launcher::Launcher;
use crate::reporter::Reporter;
use crate::state::DiscoveryState;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

pub(crate) fn start(
    reporter: &Reporter,
    state: &Arc<Mutex<DiscoveryState>>,
    launcher: &Arc<Mutex<Launcher>>,
    trigger_tx: Sender<()>,
    http_port: u16,
) {
    http_server::set_bus(reporter.client_handle());
    http_server::start_http_server(
        Arc::clone(state),
        Arc::clone(launcher),
        trigger_tx,
        http_port,
    );
}
