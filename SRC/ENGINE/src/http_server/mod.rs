// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Lightweight embedded HTTP status server and JSON API for APK Discovery Engine.

mod context;
mod request;
mod response;
mod router;
mod routes;
mod server;

pub use routes::visa::set_bus;
pub use server::start_http_server;

#[cfg(test)]
mod tests;
