// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The 10 s supervision pass: heartbeat, then the steps below in this order.

mod always_on;
mod idle;
mod kernel_midi;
mod reap;
mod serving;
mod snapshot;
mod watchdog;

use super::context::Ctx;

pub(crate) fn on_tick(ctx: &Ctx) {
    // Heartbeat & status
    ctx.reporter.publish_heartbeat();
    crate::update_health_stamp();

    serving::touch_serving_plugins(ctx);
    // 1. Execute everything that has stopped answering.
    let deaths = reap::reap_dead(ctx);
    // 2. Blow up plugins whose last source just died.
    reap::execute_orphans(ctx, &deaths);
    // 3. Docker's view of every plugin we believe is running.
    watchdog::read_back(ctx);
    // 3a. Always-on listeners.
    always_on::keep_raised(ctx);
    // 3b. A MIDI device in the kernel is MIDI traffic.
    kernel_midi::raise_if_present(ctx);
    // 4. Idle plugins, only once the bus is steady.
    idle::reap_idle(ctx);
    // 5. Every live device's input/output list, for SPOG — only what changed.
    let (setups, resend) = {
        let mut st = ctx.state.lock().unwrap();
        let now = crate::state::now_secs();
        let changed = st.setup_publications(now);
        (changed, st.setup_resend_due(now))
    };
    ctx.reporter.publish_retained_set(&setups);
    ctx.reporter.publish_retained_set(&resend);
    // Update state snapshots & publish counters
    snapshot::publish(ctx);
}
