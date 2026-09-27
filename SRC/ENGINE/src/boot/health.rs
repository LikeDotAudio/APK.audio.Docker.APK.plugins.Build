// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The plugin health stamp: epoch seconds written to a file the container's
//! healthcheck reads.

pub fn update_health_stamp() {
    let path = std::env::var("APK_PLUGIN_HEALTH_FILE")
        .unwrap_or_else(|_| "/tmp/apk-plugin.alive".to_string());
    if let Ok(d) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        let _ = std::fs::write(&path, format!("{}", d.as_secs()));
    }
}
