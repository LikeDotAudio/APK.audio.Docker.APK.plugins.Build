// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The engine's settings, read from the environment once at boot, each
//! printed as it is read.

use std::path::PathBuf;

/// What boot read. `APK_SERIAL_SCAN_SECS` and `APK_KILLER_INTERVAL_SECS`
/// are not here: their steps read them where they start.
pub(crate) struct EngineConfig {
    pub host: String,
    pub port: u16,
    pub compose_file: PathBuf,
    pub inactivity_secs: u64,
    pub presence_ttl_secs: u64,
    pub grave_secs: u64,
    pub http_port: u16,
    pub circling_interval: u64,
}

fn broker_address() -> (String, u16) {
    let host = std::env::var("MQTT_HOST")
        .ok()
        .filter(|h| !h.trim().is_empty())
        .unwrap_or_else(|| "127.0.0.1".to_string());
    let port = std::env::var("MQTT_PORT")
        .ok()
        .and_then(|p| p.trim().parse().ok())
        .unwrap_or(1883);
    (host, port)
}

impl EngineConfig {
    pub(crate) fn load() -> Self {
        let (host, port) = broker_address();
        let compose_file = super::compose_file::resolve_compose_file();
        println!("📁 Compose file: {}", compose_file.display());
        println!("📡 Broker: {}:{}", host, port);

        let inactivity_secs = std::env::var("APK_INACTIVITY_SECS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(300);
        println!("⏱️  Plugin inactivity reap timeout: {}s", inactivity_secs);

        // How long a discovered thing may stay silent before it is declared dead,
        // erased from the retained tree, and its plugin container executed.
        let presence_ttl_secs = std::env::var("APK_PRESENCE_TTL_SECS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(120);
        // How long an executed container stays in the ground before traffic may
        // raise it again — the brake that keeps a crash loop from thrashing Docker.
        let grave_secs = std::env::var("APK_PLUGIN_GRAVE_SECS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(60);
        println!("💀 Presence TTL (death after silence): {}s", presence_ttl_secs);
        println!("⚰️  Plugin grave period after an execution: {}s", grave_secs);

        let http_port = std::env::var("APK_DISCOVERY_HTTP_PORT")
            .ok()
            .and_then(|p| p.trim().parse().ok())
            .unwrap_or(8120);

        let circling_interval = std::env::var("APK_DISCOVERY_INTERVAL_SECS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(30);
        println!("⏱️  Active discovery circling interval: {}s", circling_interval);

        EngineConfig {
            host,
            port,
            compose_file,
            inactivity_secs,
            presence_ttl_secs,
            grave_secs,
            http_port,
            circling_interval,
        }
    }
}
