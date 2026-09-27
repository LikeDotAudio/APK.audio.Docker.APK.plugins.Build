// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The listener and a thread per client, nothing else.

use std::net::{SocketAddr, TcpListener};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;

use super::context::Ctx;
use crate::launcher::Launcher;
use crate::state::DiscoveryState;

/// Start the HTTP server in a background thread.
pub fn start_http_server(
    state: Arc<Mutex<DiscoveryState>>,
    launcher: Arc<Mutex<Launcher>>,
    trigger_tx: Sender<()>,
    port: u16,
) {
    let bind_addr = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = match TcpListener::bind(bind_addr) {
        Ok(l) => {
            println!("🌐 [HTTP-STATUS] Discovery Status Dashboard listening on http://0.0.0.0:{port}/");
            l
        }
        Err(e) => {
            eprintln!("⚠️ [HTTP-STATUS] Failed to bind HTTP server on 0.0.0.0:{port}: {e}");
            return;
        }
    };

    let ctx = Ctx { state, launcher, trigger_tx };
    thread::Builder::new()
        .name("discovery-http".to_string())
        .spawn(move || serve(listener, ctx))
        .expect("spawn discovery-http");
}

/// Accept for as long as the listener lives, each client on its own thread.
pub(super) fn serve(listener: TcpListener, ctx: Ctx) {
    for stream in listener.incoming() {
        match stream {
            Ok(client) => {
                let ctx = ctx.clone();
                thread::spawn(move || {
                    super::router::handle(client, ctx);
                });
            }
            Err(e) => {
                eprintln!("⚠️ [HTTP-STATUS] Accept error: {e}");
            }
        }
    }
}
