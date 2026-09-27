// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The supervisor's outputs to the reporter and the dashboard.

#[derive(Debug, Clone)]
pub struct LifecycleEvent {
    pub service_name: String,
    pub container_name: String,
    pub action: &'static str,
    pub reason: String,
}

/// What a hand-kick did — richer than a launch's `Option` so the dashboard can
/// say whether it started the plugin, found it already up, or could not.
pub enum KickOutcome {
    /// Started it just now; carries the lifecycle event to announce.
    Launched(LifecycleEvent),
    /// It was already running (adopted, not restarted).
    AlreadyRunning,
    /// `docker compose up` failed; carries the container name for the message.
    Failed(String),
    /// No such supervised service.
    Unknown,
}
