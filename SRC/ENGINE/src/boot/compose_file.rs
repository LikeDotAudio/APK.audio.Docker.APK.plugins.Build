// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Where the plugins' docker-compose.yml is: `APK_COMPOSE_PATH`, then a walk
//! up from the working directory, then fixed candidates.

use std::path::{Path, PathBuf};

pub(crate) fn resolve_compose_file() -> PathBuf {
    if let Ok(p) = std::env::var("APK_COMPOSE_PATH") {
        let pb = PathBuf::from(p);
        if pb.exists() {
            return pb;
        }
    }

    if let Ok(mut cwd) = std::env::current_dir() {
        loop {
            let target = cwd.join("PODS/POD.THICK/DISCOVERY.Engine/Docker/docker-compose.yml");
            if target.exists() {
                return target;
            }
            let target_old = cwd.join("APK:PODS/POD:APK_THICK/APK:discovery/Docker/docker-compose.yml");
            if target_old.exists() {
                return target_old;
            }
            if !cwd.pop() {
                break;
            }
        }
    }

    let candidates = [
        "PODS/POD.THICK/DISCOVERY.Engine/Docker/docker-compose.yml",
        "APK:PODS/POD:APK_THICK/APK:discovery/Docker/docker-compose.yml",
        "../Docker/docker-compose.yml",
        "Docker/docker-compose.yml",
        "/etc/apkaudio/docker-compose.yml",
    ];

    for c in candidates {
        let p = Path::new(c);
        if p.exists() {
            return p.to_path_buf();
        }
    }

    PathBuf::from("PODS/POD.THICK/DISCOVERY.Engine/Docker/docker-compose.yml")
}
