// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `Killer` — Merciless liveness sentinel, death reaper, and container executioner.
//!
//! Watches continuously for device failures, offline transitions, and protocol silence.
//! When a device dies or is powered off:
//! 1. Probes confirm the device has stopped answering (TCP connect refused/timeout, ICMP failure).
//! 2. Declares the death immediately — zero hesitation, zero multi-minute grace periods.
//! 3. Mercilessly unspins and blows up its Docker container (SIGKILL + force-remove).
//! 4. Shuts off any matching host processes (`pkill -9`).
//! 5. Erases all retained presence topics from the MQTT broker.
//! 6. Emits lifecycle notifications and updates discovery status telemetry.

#[path = "killer/naming.rs"]
mod naming;
#[path = "killer/probe.rs"]
mod probe;

pub use naming::{container_name_for_service, process_patterns_for_service};
pub use probe::probe_host_liveness;

#[path = "killer/execute/mod.rs"]
mod execute;
#[path = "killer/patrol/mod.rs"]
mod patrol;
#[path = "killer/sentinel.rs"]
mod sentinel;
#[cfg(test)]
#[path = "killer/test_support.rs"]
mod test_support;

pub use execute::{blow_up_docker_container, shut_off_host_processes};
pub use sentinel::Killer;
