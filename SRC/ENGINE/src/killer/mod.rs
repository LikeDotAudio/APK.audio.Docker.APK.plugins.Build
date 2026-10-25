// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `Killer` — Merciless liveness sentinel, death reaper, and container executioner.
//!
//! Watches continuously for device failures, offline transitions, and protocol silence.
//! When a device dies or is powered off:
//! 1. Probes confirm the device has stopped answering (TCP connect refused/timeout, ICMP failure).
//! 2. Declares the death immediately — zero hesitation, zero multi-minute grace periods.
//! 3. Mercilessly unspins and blows up its Docker container (SIGKILL + force-remove).
//! 4. Erases all retained presence topics from the MQTT broker.
//! 5. Emits lifecycle notifications and updates discovery status telemetry.
//!
//! NO HOST-PROCESS KILL (the same call as the ping fallback in probe.rs).
//! There was a step that ran `pkill -9 -f` over four name patterns per
//! service (`apk-ptp`, `ptp-agent`, `apkaudio-ptp`, `Plugin-PTP`). In the
//! container it could never work: the image has no `pkill` (no procps), and
//! the engine's PID namespace is its own, so there were no host processes to
//! see. Run bare on a host — including under `cargo test`, whose
//! execute-death test called it for real — it SIGKILLed any process whose
//! command line matched, the developer's included. Every plugin runs in its
//! own container now, and the container kill above is the whole job.

mod naming;
mod probe;

pub use naming::container_name_for_service;
pub use probe::probe_host_liveness;

mod execute;
mod patrol;
mod sentinel;
#[cfg(test)]
mod test_support;

pub use execute::blow_up_docker_container;
pub use sentinel::Killer;
