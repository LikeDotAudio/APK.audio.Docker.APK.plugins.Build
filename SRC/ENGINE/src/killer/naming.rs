// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Which container belongs to a service token.

/// Maps a protocol / plugin token to its Docker container name.
pub fn container_name_for_service(service: &str) -> String {
    format!("Plugin-{}", service.to_uppercase().replace('-', "_"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_container_name_for_service() {
        assert_eq!(container_name_for_service("ptp"), "Plugin-PTP");
        assert_eq!(container_name_for_service("dante"), "Plugin-DANTE");
        assert_eq!(container_name_for_service("appletv"), "Plugin-APPLETV");
        assert_eq!(container_name_for_service("visa"), "Plugin-VISA");
    }
}
