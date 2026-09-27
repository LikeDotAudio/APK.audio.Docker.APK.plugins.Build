// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Mdns arm: one mDNS service the sniffer heard.

use super::context::Ctx;
use crate::mdns::MdnsDiscovered;
use serde_json::json;

pub(crate) fn on_mdns(ctx: &Ctx, mdns: MdnsDiscovered) {
    println!(
        "🎯 [DISCOVERY] mDNS service seen: type='{}', proto='{}', device='{}', src={}",
        mdns.service_type, mdns.plugin_token, mdns.device_name, mdns.source_ip
    );

    ctx.reporter.report_presence(&mdns.plugin_token, &mdns.device_name, Some(&mdns.source_ip));

    {
        let mut st = ctx.state.lock().unwrap();
        st.record_mdns(&mdns);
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
