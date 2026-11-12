// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The circling thread, and how often it sweeps for unknown devices.

use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::state::now_secs;
use crate::DiscoveryMsg;

use super::store::Scanner;

/// How many circling passes between two UNKNOWN-device sweeps.
///
/// THE UNKNOWN SWEEP IS THE WHOLE IDLE COST OF THIS ENGINE (PLAN-3319.01). Phase
/// 1 asks the handful of known devices; phase 2 raw-ARPs and then TCP-connects
/// six ports on every address of every candidate prefix — eleven-plus /24s,
/// ~17 000 connects, on 50 threads per prefix — and on a bench where nothing is
/// new it finds nothing, every 30 s. Known devices keep their 30 s
/// verification (their presence TTL is counted from it); a NEW device waits at
/// most `interval × every` to be found (2 min at the defaults), inside the
/// bench's five-minute trust window, and "Sweep Network Now" still sweeps at
/// once. Plug-in latency for the loud protocols is unchanged: mDNS, PTP, SAP,
/// Dante and PLUGIN.PING are heard, not swept. `APK_DISCOVERY_UNKNOWN_EVERY=1`
/// restores a full sweep on every pass.
pub fn unknown_every() -> u64 {
    std::env::var("APK_DISCOVERY_UNKNOWN_EVERY")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(4)
        .max(1)
}

/// Whether pass `pass` (0 = the first after boot) sweeps for unknown devices.
/// The first pass always does — a fresh engine knows nothing — and so does a
/// pass the operator forced.
pub fn unknown_sweep_due(pass: u64, every: u64, forced: bool) -> bool {
    forced || pass % every.max(1) == 0
}

/// Spawns the continuous circling discovery loop.
pub fn start_circling_loop(
    tx: Sender<DiscoveryMsg>,
    interval_secs: u64,
    state: Arc<Mutex<crate::state::DiscoveryState>>,
    trigger_rx: Receiver<()>,
) {
    thread::Builder::new()
        .name("discovery-circler".to_string())
        .spawn(move || {
            let mut scanner = Scanner::new();
            println!(
                "🔄 [DISCOVERY-CIRCLER] Circling loop started! Interval: {}s",
                interval_secs
            );

            // Populate initial state from loaded cache — THE LIVE ONES ONLY.
            // See live_devices() for why the filter is the whole fix.
            {
                let mut st = state.lock().unwrap();
                st.sync_devices(scanner.live_devices());
            }

            let every = unknown_every();
            println!("🔄 [DISCOVERY-CIRCLER] unknown-device sweep every {} pass(es)", every);
            let mut pass: u64 = 0;
            let mut forced = false;
            loop {
                let start = Instant::now();

                // "SWEEP NETWORK NOW" REVOKED ALL TRUST (the HTTP handler did
                // the shared state already): the scanner's own records go
                // unverified BEFORE this sweep, so it starts from a clean slate
                // and only what answers as itself comes back.
                let revoke = {
                    let mut st = state.lock().unwrap();
                    st.sweep_in_progress = true;
                    std::mem::take(&mut st.revoke_pending)
                };
                let revoked = if revoke {
                    let n = scanner.revoke_trust();
                    scanner.save();
                    state.lock().unwrap().sync_devices(scanner.live_devices());
                    Some(n)
                } else {
                    None
                };

                // Phase 1: Verify previously discovered devices
                let verify_events = scanner.check_known_devices();
                for ev in verify_events {
                    let _ = tx.send(DiscoveryMsg::Scanner(ev));
                }

                // Phase 2: Sweep & scan unknown devices — not every pass; see
                // unknown_every(). A revoke is a forced sweep too: it just
                // emptied the table, and only a sweep can refill it.
                if unknown_sweep_due(pass, every, forced || revoke) {
                    // What PLUGIN.PING has heard answer lately — the hosts
                    // that are up, without the engine sending a frame.
                    let heard: Vec<String> = {
                        let st = state.lock().unwrap();
                        let now = now_secs();
                        st.ping_hosts
                            .iter()
                            .filter(|(_, e)| now.saturating_sub(e.last_seen) <= crate::ping::PING_TTL_SECS)
                            .map(|(ip, _)| ip.clone())
                            .collect()
                    };
                    let scan_events = scanner.scan_unknown(&heard);
                    for ev in scan_events {
                        let _ = tx.send(DiscoveryMsg::Scanner(ev));
                    }
                }
                pass = pass.wrapping_add(1);

                // Phase 3: `*LRN?` — once an instrument has said who it is, the
                // next exchange asks what it is set to (scanner/learn.rs).
                for ev in scanner.learn_pending() {
                    let _ = tx.send(DiscoveryMsg::Scanner(ev));
                }

                let now = now_secs();
                {
                    let mut st = state.lock().unwrap();
                    // Only what answered since trust was last revoked: a pass
                    // already in flight when "Sweep Network Now" was pressed
                    // must not put back what it verified BEFORE the press.
                    let epoch = st.trust_epoch;
                    st.sync_devices(scanner.live_devices().into_iter().filter(|(_, d)| d.last_seen >= epoch).collect());
                    st.sweep_in_progress = false;
                    st.last_sweep_at = Some(now);
                    st.sweep_count += 1;
                    st.update_network_info();
                }
                // The hunter is told AFTER this sweep, not before: both re-ask
                // every instrument on the E5810's one GPIB bus, and measured,
                // two probers at once make each other's *IDN? time out — the
                // hunter's rescan lost all six gateway instruments that way.
                if let Some(n) = revoked {
                    let _ = tx.send(DiscoveryMsg::TrustRevoked(n));
                }

                let elapsed = start.elapsed();
                let sleep_duration = if elapsed < Duration::from_secs(interval_secs) {
                    Duration::from_secs(interval_secs) - elapsed
                } else {
                    Duration::from_secs(1)
                };

                // Wait for interval OR immediate trigger from HTTP POST /api/scan,
                // and a trigger is a full sweep whatever pass it lands on.
                forced = trigger_rx.recv_timeout(sleep_duration).is_ok();
            }
        })
        .expect("spawn discovery-circler");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The unknown sweep runs on the first pass, every `every`-th after it,
    /// and whenever the operator forces one — never skipped when asked for.
    #[test]
    fn the_unknown_sweep_runs_first_every_nth_and_when_forced() {
        let due: Vec<bool> = (0..9).map(|p| unknown_sweep_due(p, 4, false)).collect();
        assert_eq!(due, vec![true, false, false, false, true, false, false, false, true]);
        assert!(unknown_sweep_due(3, 4, true), "a forced pass sweeps");
        assert!((0..5).all(|p| unknown_sweep_due(p, 1, false)), "every=1 is the old behaviour");
        assert!(unknown_sweep_due(7, 0, false), "every=0 is clamped to 1, never a divide by zero");
    }
}
