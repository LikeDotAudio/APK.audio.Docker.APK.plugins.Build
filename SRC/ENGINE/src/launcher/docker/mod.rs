// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The one seam between the supervisor's policy and the Docker daemon.

mod cli;
pub(super) mod clock;
mod inspect;
mod keep;
mod lifecycle;
mod socket;

use std::path::Path;

use super::facts::ContainerFacts;
use inspect::inspect_container;
use lifecycle::{execute_container, start_container, stop_container};

/// Everything the supervisor does to Docker, behind one seam.
///
/// The real implementation talks to `/var/run/docker.sock` (falling back to the
/// CLI where one is installed — cli.rs); tests supply a fake, because a unit
/// test that can `rm -f` a live container is a unit test that will eventually
/// do it.
pub trait Docker: Send + Sync {
    fn inspect(&self, container_name: &str) -> ContainerFacts;
    fn start(&self, compose_file: &Path, service_name: &str, container_name: &str) -> bool;
    /// SIGTERM with grace; container kept.
    fn stop(&self, container_name: &str) -> bool;
    /// SIGKILL then force-remove; nothing kept.
    fn execute(&self, container_name: &str) -> bool;
}

pub struct RealDocker;

impl Docker for RealDocker {
    fn inspect(&self, container_name: &str) -> ContainerFacts {
        inspect_container(container_name)
    }
    fn start(&self, compose_file: &Path, service_name: &str, container_name: &str) -> bool {
        start_container(compose_file, service_name, container_name)
    }
    fn stop(&self, container_name: &str) -> bool {
        stop_container(container_name)
    }
    fn execute(&self, container_name: &str) -> bool {
        execute_container(container_name)
    }
}
