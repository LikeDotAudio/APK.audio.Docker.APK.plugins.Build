// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Kill one Docker container: SIGKILL + force-remove.

use crate::launcher::Docker;

/// Blow up a Docker container mercilessly (SIGKILL + force-remove).
pub fn blow_up_docker_container(docker: &dyn Docker, container_name: &str) -> bool {
    println!(
        "💥 [KILLER] Mercilessly blowing up Docker container '{}' (SIGKILL + force-remove)...",
        container_name
    );
    docker.execute(container_name)
}
