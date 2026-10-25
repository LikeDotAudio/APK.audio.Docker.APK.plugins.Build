// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Mdns arm: one mDNS service the sniffer heard.

use super::context::Ctx;
use crate::mdns::MdnsDiscovered;
use serde_json::json;

pub(crate) fn on_mdns(ctx: &Ctx, mdns: MdnsDiscovered) {
    // Presence for this token is the hunter's when it declares
    // `presence_protocols` (Reporter::note_protocol_config): then this writes
    // nothing. Otherwise it is a transition-only status, as ever.
    ctx.reporter.report_presence(&mdns.plugin_token, &mdns.device_name, Some(&mdns.source_ip));

    {
        let mut st = ctx.state.lock().unwrap();
        // ONE LINE PER NEW SERVICE, NOT PER PACKET. Every speaker re-announces
        // all day; this said each repeat (192 lines in 8 minutes, measured
        // 2026-10-25) for nothing that changed.
        if st.record_mdns(&mdns) {
            println!(
                "🎯 [DISCOVERY] mDNS service seen: type='{}', proto='{}', device='{}', src={}",
                mdns.service_type, mdns.plugin_token, mdns.device_name, mdns.source_ip
            );
        }
        st.add_event(
            "mdns",
            &mdns.plugin_token,
            &format!("mDNS service '{}' ({}) discovered from {}", mdns.device_name, mdns.service_type, mdns.source_ip),
            json!({"device": mdns.device_name, "service": mdns.service_type, "source": mdns.source_ip, "plugin": mdns.plugin_token}),
        );
    }

    ctx.auto_launch(
        &mdns.plugin_token,
        &format!("mDNS service {} from {}", mdns.service_type, mdns.source_ip),
    );

    ctx.publish_counters();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coordinator::test_support::{ctx, discovery_writes};

    fn cast_group() -> MdnsDiscovered {
        MdnsDiscovered {
            service_type: "_googlecast._tcp".into(),
            plugin_token: "chromecast".into(),
            device_name: "Google-Cast-Group-6dd02efae3bb402794c16b75059a499e-1".into(),
            source_ip: "44.44.44.153".into(),
        }
    }

    /// The Chromecast hunter declares `presence_protocols = chromecast`, so a
    /// Cast group the sniffer hears is the hunter's to say — the engine
    /// publishes nothing under Discovery/ for it, and still records it.
    #[test]
    fn a_sighting_for_a_hunter_owned_token_publishes_nothing_under_discovery() {
        let (ctx, _conn) = ctx();
        ctx.reporter.note_protocol_config(
            "chromecast",
            br#"{"kind":"plugin","config":{"source":"compiled-in","value":{"chromecast":{"presence_protocols":"chromecast"}}}}"#,
        );
        on_mdns(&ctx, cast_group());
        assert_eq!(discovery_writes(&ctx), Vec::<String>::new());
        assert_eq!(ctx.state.lock().unwrap().mdns_services.len(), 1, "the sighting is still recorded");
    }

    /// No hunter says it (or its config has not arrived yet): the engine's
    /// status is the only one, and it goes out; when the config does arrive
    /// it is retracted.
    #[test]
    fn a_hunter_declaring_late_retracts_what_the_engine_wrote() {
        let (ctx, _conn) = ctx();
        on_mdns(&ctx, cast_group());
        let topic = "APK.audio/Discovery/chromecast/Google-Cast-Group-6dd02efae3bb402794c16b75059a499e-1".to_string();
        assert_eq!(discovery_writes(&ctx), vec![topic.clone()]);
        ctx.reporter.note_protocol_config("chromecast", br#"{"config":{"value":{"chromecast":{"presence_protocols":"chromecast"}}}}"#);
        assert_eq!(discovery_writes(&ctx), vec![topic.clone(), topic], "written once, then erased once");
        // The plugin stopping (its api document erased) changes nothing…
        ctx.reporter.note_protocol_config("chromecast", b"");
        assert!(ctx.reporter.hunter_owns("chromecast"));
        // …nor does a document of another shape (BareMetal's manager doc)…
        ctx.reporter.note_protocol_config("chromecast", br#"{"manager":"chromecast_manager","source":"APK:BareMetal"}"#);
        assert!(ctx.reporter.hunter_owns("chromecast"));
        // …but a runner api document with no presence_protocols hands it back.
        ctx.reporter.note_protocol_config("chromecast", br#"{"config":{"value":{"chromecast":{"enabled":"true"}}}}"#);
        assert!(!ctx.reporter.hunter_owns("chromecast"));
    }
}
