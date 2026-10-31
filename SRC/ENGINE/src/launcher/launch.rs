// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Bringing a plugin up: by wire evidence, by hand, or keeping a running one alive.

use std::sync::Arc;
use std::time::Instant;

use super::events::{KickOutcome, LifecycleEvent};
use super::registry::Launcher;

impl Launcher {
    /// Invoked whenever network traffic or a device is discovered for this
    /// service — named by its compose service or by a token it `serves`.
    pub fn on_traffic_seen(&mut self, service_name: &str, detail: &str) -> Option<LifecycleEvent> {
        let docker = Arc::clone(&self.docker);
        let compose_path = self.compose_path.clone();
        let service = self.resolve(service_name)?;
        let target = self.plugins.get_mut(&service)?;

        target.last_seen = Some(Instant::now());

        if target.is_active {
            return None;
        }

        // Still in its grave — a plugin we just executed does not come straight back.
        if let Some(until) = target.grave_until {
            if Instant::now() < until {
                return None;
            }
            target.grave_until = None;
        }

        // Someone else already has it up: adopt rather than fight over it.
        let facts = docker.inspect(&target.container_name);
        target.facts = facts.clone();
        if facts.running {
            target.is_active = true;
            target.launched_at = Some(Instant::now());
            return None;
        }

        println!(
            "🚀 [LAUNCHER] Auto-launching plugin '{}' (container: {}) triggered by: {}",
            target.service_name, target.container_name, detail
        );

        if docker.start(&compose_path, &target.service_name, &target.container_name) {
            target.is_active = true;
            target.launched_at = Some(Instant::now());
            target.facts = docker.inspect(&target.container_name);
            return Some(LifecycleEvent {
                service_name: target.service_name.clone(),
                container_name: target.container_name.clone(),
                action: "launched",
                reason: detail.to_string(),
            });
        }

        eprintln!("🛑 [LAUNCHER] Failed to start plugin '{}'", target.service_name);
        target.grave_until = Some(Instant::now() + self.grave_period);
        None
    }

    /// KICK a plugin alive by hand — the dashboard's override of the supervisor.
    ///
    /// `on_traffic_seen` only launches when the wire proves a plugin is wanted,
    /// and even then not while it is in its grave. A kick is a person saying "I
    /// want it up NOW": it ignores the traffic requirement AND clears the grave,
    /// because the human is the trigger. It still ADOPTS a container someone
    /// else already started rather than fighting for it, and it still cannot
    /// invent a service it was never told about. The idle timer is reset so a
    /// kicked plugin is not reaped on the next sweep for having seen no traffic.
    pub fn kick(&mut self, service_name: &str) -> KickOutcome {
        let docker = Arc::clone(&self.docker);
        let compose_path = self.compose_path.clone();
        let Some(target) = self.resolve(service_name).and_then(|s| self.plugins.get_mut(&s)) else {
            return KickOutcome::Unknown;
        };

        // A human is the trigger: the idle clock restarts and the grave is lifted.
        target.last_seen = Some(Instant::now());
        target.grave_until = None;

        let facts = docker.inspect(&target.container_name);
        target.facts = facts.clone();
        if facts.running {
            target.is_active = true;
            target.launched_at = Some(Instant::now());
            return KickOutcome::AlreadyRunning;
        }

        println!(
            "👢 [LAUNCHER] Kick — starting plugin '{}' (container: {}) by hand",
            target.service_name, target.container_name
        );
        if docker.start(&compose_path, &target.service_name, &target.container_name) {
            target.is_active = true;
            target.launched_at = Some(Instant::now());
            target.facts = docker.inspect(&target.container_name);
            return KickOutcome::Launched(LifecycleEvent {
                service_name: target.service_name.clone(),
                container_name: target.container_name.clone(),
                action: "kicked",
                reason: "kicked alive from the dashboard".to_string(),
            });
        }
        // A failed hand-start does NOT re-bury it: the person may fix the image
        // and kick again, and a grave here would refuse that second kick.
        eprintln!("🛑 [LAUNCHER] Kick failed to start plugin '{}'", target.service_name);
        KickOutcome::Failed(target.container_name.clone())
    }

    /// Refresh a RUNNING plugin's idle timer without any power to start it.
    ///
    /// For evidence that comes from the plugin itself — the Dante controller's
    /// own reports on the bus. That evidence proves the plugin is serving, so
    /// it must not be idled out; it must never LAUNCH anything, because a
    /// plugin that could start itself by talking would make the grave period
    /// meaningless. Returns whether the timer moved.
    pub fn touch(&mut self, service_name: &str) -> bool {
        match self.resolve(service_name).and_then(|s| self.plugins.get_mut(&s)) {
            Some(target) if target.is_active => {
                target.last_seen = Some(Instant::now());
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::fake_launcher;
    use std::time::{Duration, Instant};

    #[test]
    fn test_traffic_launches_then_idle_stops_politely() {
        let (mut launcher, docker) = fake_launcher(1, 60);

        let ev = launcher
            .on_traffic_seen("ravenna", "RAVENNA stream from 192.168.1.5")
            .expect("first sighting launches the plugin");
        assert_eq!(ev.action, "launched");
        assert_eq!(docker.started(), vec!["Plugin-RAVENNA".to_string()]);

        // Quiet, not dead: stopped with grace, and not force-removed.
        launcher.plugins.get_mut("ravenna").unwrap().last_seen =
            Some(Instant::now() - Duration::from_secs(5));
        let stopped = launcher.reap_idle();
        assert_eq!(stopped.len(), 1);
        assert_eq!(stopped[0].action, "stopped");
        assert_eq!(docker.stopped(), vec!["Plugin-RAVENNA".to_string()]);
        assert!(docker.executed().is_empty(), "idle plugins are not executed");
        assert!(!launcher.plugins.get("ravenna").unwrap().is_active);
    }

    /// The Dante controller's own reports keep it from idling out, and can
    /// never start it — not while it is buried, not when it is merely stopped.
    #[test]
    fn test_touch_keeps_a_running_plugin_but_never_launches_one() {
        let (mut launcher, docker) = fake_launcher(1, 60);
        assert!(!launcher.touch("dante"), "not running: nothing to keep alive");
        assert!(docker.started().is_empty(), "and a touch launched nothing");
        assert!(launcher.plugins.get("dante").unwrap().last_seen.is_none());

        launcher.on_traffic_seen("dante", "mDNS _audinate from 192.168.1.21");
        launcher.plugins.get_mut("dante").unwrap().last_seen =
            Some(Instant::now() - Duration::from_secs(5));
        assert!(launcher.touch("dante"));
        assert!(launcher.reap_idle().is_empty(), "touched inside the window, so not idle");

        launcher.on_source_death("dante", "last source reported gone");
        assert!(!launcher.touch("dante"), "a buried plugin is not touched back to life");
        assert_eq!(docker.started().len(), 1);
    }
}
