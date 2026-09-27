// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The executioner's actions: kill a container, kill host processes, and the
//! sentinel's `execute_death_for_service` that runs both for one service.

mod container;
mod processes;
mod service;

pub use container::blow_up_docker_container;
pub use processes::shut_off_host_processes;
