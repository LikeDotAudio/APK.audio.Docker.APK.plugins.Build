// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! One file per group of routes. Each handler takes the request and the
//! context and returns the `Response` the router writes.

pub(super) mod assets;
pub(super) mod capture;
pub(super) mod declarations;
pub(super) mod graveyard;
pub(super) mod kick;
pub(super) mod page;
pub(super) mod sweep;
pub(super) mod views;
pub(super) mod visa;

/// One liveness probe, named so the routes read as intent rather than as a
/// path into another module.
fn probe(ip: &str, protocol: &str) -> bool {
    crate::killer::probe_host_liveness(ip, None, protocol)
}
