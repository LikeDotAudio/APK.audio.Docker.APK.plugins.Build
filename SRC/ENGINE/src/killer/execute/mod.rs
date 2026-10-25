// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The executioner's actions: kill a container, and the sentinel's
//! `execute_death_for_service` that runs it for one service.

mod container;
mod service;

pub use container::blow_up_docker_container;
