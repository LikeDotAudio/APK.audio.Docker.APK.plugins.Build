// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Sap arm: one SAP announcement the sniffer heard.

use super::context::Ctx;
use crate::sap::SapDiscovered;
use serde_json::json;

pub(crate) fn on_sap(ctx: &Ctx, sap: SapDiscovered) {
    let device_id = format!("sap:{}", sap.source_ip);
    println!(
        "🎯 [DISCOVERY] SAP stream seen: '{}', src={}",
        sap.session_name, sap.source_ip
    );

    ctx.reporter.report_presence("sap", &device_id, Some(&sap.source_ip));

    {
        let mut st = ctx.state.lock().unwrap();
        st.record_sap(&sap);
        st.add_event(
            "sap",
            "sap",
            &format!("SAP AES67/Ravenna session '{}' seen from {}", sap.session_name, sap.source_ip),
            json!({"session": sap.session_name, "source": sap.source_ip}),
        );
    }

    ctx.auto_launch("sap", &format!("SAP session '{}' from {}", sap.session_name, sap.source_ip));

    ctx.publish_counters();
}
