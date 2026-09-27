// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Which container and which host processes belong to a service token.

/// Maps protocol / plugin tokens to their associated Docker container names
/// and host process binary patterns.
pub fn container_name_for_service(service: &str) -> String {
    format!("Plugin-{}", service.to_uppercase().replace('-', "_"))
}

/// Known process binary names associated with plugins.
pub fn process_patterns_for_service(service: &str) -> Vec<String> {
    let s = service.to_lowercase();
    vec![
        format!("apk-{}", s),
        format!("{}-agent", s),
        format!("apkaudio-{}", s),
        format!("Plugin-{}", s.to_uppercase()),
    ]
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

    #[test]
    fn test_process_patterns_for_service() {
        let pats = process_patterns_for_service("dante");
        assert!(pats.contains(&"apk-dante".to_string()));
        assert!(pats.contains(&"dante-agent".to_string()));
    }
}
