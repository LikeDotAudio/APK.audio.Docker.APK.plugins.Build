// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Dynamic container lifecycle manager for discovered network plugins.
//!
//! Two jobs, and the second one is the merciless half:
//!
//! 1. **Launch** — traffic for a service arrives, its container comes up.
//! 2. **Watchdog** — every tick the real Docker state of every container we
//!    believe is up is read back. A container that exited, vanished, went
//!    unhealthy or is stuck in a restart loop is *dead*: it is SIGKILLed and
//!    force-removed (no graceful stop, no half-running corpse left behind),
//!    and only relaunched once its grave period has passed and its trigger
//!    traffic is still live. Idle is not death — a quiet plugin is stopped
//!    politely by `reap_idle`; a broken one is blown up by `watchdog`.

mod compose_labels;
mod declared;
mod docker;
mod events;
mod facts;
mod launch;
mod registry;
mod retire;
mod status;
mod watchdog;
#[cfg(test)]
mod test_support;

pub(crate) use declared::always_on_services;
#[cfg(test)]
pub(crate) use test_support::fixture_compose;
pub use docker::{route as docker_route, Docker};
pub use events::KickOutcome;
// Named only by killer/'s tests (a MockDocker's `inspect` returns it).
#[allow(unused_imports)]
pub use facts::ContainerFacts;
pub use registry::Launcher;
pub use status::PluginStatusSnapshot;
