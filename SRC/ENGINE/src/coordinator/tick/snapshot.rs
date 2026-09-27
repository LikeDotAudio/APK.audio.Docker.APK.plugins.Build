// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The tick's last step: plugin snapshot, network info, counters.

use super::super::context::Ctx;

pub(super) fn publish(ctx: &Ctx) {
    let plugins = ctx.launcher.lock().unwrap().status_snapshot();
    let counters = {
        let mut st = ctx.state.lock().unwrap();
        st.plugins = plugins;
        st.update_network_info();
        st.get_counters()
    };
    ctx.reporter.publish_counters(&counters);
}
