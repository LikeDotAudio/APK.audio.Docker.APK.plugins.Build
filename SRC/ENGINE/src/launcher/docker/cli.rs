// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The `docker` CLI — only where there is one.

use std::process::Command;
use std::sync::OnceLock;

/// A `docker` command, or `None` when no `docker` is on PATH.
///
/// THE IMAGE HAS NO DOCKER CLI, ON PURPOSE: everything the engine asks Docker
/// goes over the socket (socket.rs), and the plugins image stays a Rust
/// runtime. The CLI fallbacks after each socket call are for the engine run
/// bare on a host (`cargo run`), where `docker compose up` is the one way to
/// create a container that has never existed. In the container every one of
/// them forked, failed to exec and answered "failed" — so they are skipped, and
/// the gap is said once instead of on every miss.
pub(super) fn docker() -> Option<Command> {
    static ON_PATH: OnceLock<bool> = OnceLock::new();
    let found = *ON_PATH.get_or_init(|| {
        let found = std::env::var_os("PATH").is_some_and(|path| {
            std::env::split_paths(&path).any(|dir| dir.join("docker").is_file())
        });
        if !found {
            println!(
                "ℹ️  [LAUNCHER] no docker CLI on PATH: socket only. A plugin container that was never \
                 created here and has no kept config cannot be raised — `up-stack.sh` it once."
            );
        }
        found
    });
    found.then(|| Command::new("docker"))
}
