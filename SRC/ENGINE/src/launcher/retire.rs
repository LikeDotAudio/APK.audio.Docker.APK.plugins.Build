// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Taking a plugin down: at once when its source dies, politely when it idles.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::declared::Raise;
use super::docker::clock::docker_time_secs;
use super::events::LifecycleEvent;
use super::facts::ContainerFacts;
use super::registry::Launcher;

impl Launcher {
    /// The source this plugin exists for has died on the wire. There is nothing
    /// left for it to talk to, so it goes now — not in `inactivity_secs`.
    /// An always-on plugin is never orphaned: nothing on the wire raised it,
    /// so nothing leaving the wire retires it (declared.rs).
    pub fn on_source_death(&mut self, service_name: &str, reason: &str) -> Option<LifecycleEvent> {
        let grave_period = self.grave_period;
        let docker = Arc::clone(&self.docker);
        let service = self.resolve(service_name)?;
        if self.raise_of(&service) == Raise::AlwaysOn {
            return None;
        }
        let target = self.plugins.get_mut(&service)?;

        // Forget the traffic that justified it, so nothing relaunches it.
        target.last_seen = None;

        if !target.is_active && !docker.inspect(&target.container_name).exists {
            target.facts = ContainerFacts::gone();
            return None;
        }

        println!(
            "💀 [LAUNCHER] Source for plugin '{}' died ({reason}) — executing container {}",
            target.service_name, target.container_name
        );

        let blown_up = docker.execute(&target.container_name);
        target.is_active = false;
        target.launched_at = None;
        target.grave_until = Some(Instant::now() + grave_period);
        target.facts = ContainerFacts::gone();

        Some(LifecycleEvent {
            service_name: target.service_name.clone(),
            container_name: target.container_name.clone(),
            action: "executed",
            reason: if blown_up {
                format!("{reason}; container SIGKILLed and removed")
            } else {
                format!("{reason}; container could not be removed")
            },
        })
    }

    /// Periodically check and stop plugins that have seen no traffic past the
    /// inactivity window. Idle is not death: these are stopped politely and kept.
    /// An always-on plugin is never idle: no wire touches it, by definition.
    pub fn reap_idle(&mut self) -> Vec<LifecycleEvent> {
        let mut stopped = Vec::new();
        let now = Instant::now();
        let timeout = self.inactivity_timeout;
        let docker = Arc::clone(&self.docker);
        let always_on = self.always_on();

        for target in self.plugins.values_mut() {
            if !target.is_active || always_on.contains(&target.service_name) {
                continue;
            }
            if let Some(last) = target.last_seen {
                if now.duration_since(last) > timeout {
                    // STARTED IS SEEN. A container restarted behind the
                    // launcher's back — DockTor's rebuild, a `docker start` —
                    // kept the idle clock of the one it replaced, and was
                    // stopped on the next tick, ten seconds into its life. A
                    // container cannot have been quiet for longer than it has
                    // been up, so its start is the floor of its idle clock.
                    let fresh = docker.inspect(&target.container_name);
                    let wall = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0);
                    let up = fresh
                        .running
                        .then(|| docker_time_secs(&fresh.started_at))
                        .flatten()
                        .map(|s| Duration::from_secs(wall.saturating_sub(s)));
                    if let Some(up) = up.filter(|up| *up <= timeout) {
                        println!(
                            "⏳ [LAUNCHER] Plugin '{}' was restarted {}s ago outside the launcher; its idle clock starts there",
                            target.service_name,
                            up.as_secs()
                        );
                        target.last_seen = Some(now.checked_sub(up).unwrap_or(now));
                        target.facts = fresh;
                        continue;
                    }
                    println!(
                        "⏳ [LAUNCHER] Plugin '{}' quiet for >{}s; stopping container {} to free resources",
                        target.service_name,
                        timeout.as_secs(),
                        target.container_name
                    );

                    let ok = docker.stop(&target.container_name);
                    target.is_active = false;
                    target.launched_at = None;
                    target.facts = docker.inspect(&target.container_name);
                    if ok {
                        stopped.push(LifecycleEvent {
                            service_name: target.service_name.clone(),
                            container_name: target.container_name.clone(),
                            action: "stopped",
                            reason: format!("inactivity > {}s", timeout.as_secs()),
                        });
                    }
                }
            }
        }
        stopped
    }
}

#[cfg(test)]
mod tests {
    use super::super::facts::ContainerFacts;
    use super::super::test_support::fake_launcher;
    use std::time::{Duration, Instant};

    #[test]
    fn a_container_restarted_outside_the_launcher_is_not_reaped_on_its_old_clock() {
        let (mut launcher, docker) = fake_launcher(300, 60);
        let just_now = |secs_ago: u64| {
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() - secs_ago;
            let days = t / 86400;
            // Back to a Docker timestamp via the inverse of days_from_civil.
            let z = days as i64 + 719468;
            let era = z.div_euclid(146097);
            let doe = z - era * 146097;
            let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let d = doy - (153 * mp + 2) / 5 + 1;
            let m = if mp < 10 { mp + 3 } else { mp - 9 };
            let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
            let s = t % 86400;
            format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.5Z", s / 3600, s / 60 % 60, s % 60)
        };
        docker.set("Plugin-DANTE", ContainerFacts {
            exists: true, running: true, status: "running".into(), health: "healthy".into(),
            started_at: just_now(10), ..Default::default()
        });
        launcher.register("dante", "Plugin-DANTE");
        // The clock it inherited is long past the window.
        launcher.plugins.get_mut("dante").unwrap().last_seen = Some(Instant::now() - Duration::from_secs(900));
        assert!(launcher.reap_idle().is_empty(), "ten seconds up is not five minutes quiet");
        assert!(docker.stopped().is_empty());

        // Up longer than the window and quiet all along: stopped as before.
        docker.set("Plugin-DANTE", ContainerFacts {
            exists: true, running: true, status: "running".into(), health: "healthy".into(),
            started_at: just_now(900), ..Default::default()
        });
        launcher.plugins.get_mut("dante").unwrap().last_seen = Some(Instant::now() - Duration::from_secs(900));
        assert_eq!(launcher.reap_idle().len(), 1);
    }

    #[test]
    fn test_source_death_executes_the_plugin_and_blocks_relaunch() {
        let (mut launcher, docker) = fake_launcher(300, 60);
        launcher.on_traffic_seen("dante", "mDNS _audinate from 192.168.1.21");
        assert!(launcher.plugins.get("dante").unwrap().is_active);

        let ev = launcher
            .on_source_death("dante", "last _audinate service aged out")
            .expect("an active plugin whose source died is executed");
        assert_eq!(ev.action, "executed");
        assert!(ev.reason.contains("aged out"));
        assert_eq!(docker.executed(), vec!["Plugin-DANTE".to_string()]);
        assert!(docker.stopped().is_empty(), "a source death is not a polite stop");

        let target = launcher.plugins.get("dante").unwrap();
        assert!(!target.is_active);
        assert!(target.last_seen.is_none(), "the trigger traffic is forgotten");
        assert!(target.grave_until.is_some(), "buried for the grave period");

        // Traffic arriving inside the grave period does not resurrect it.
        assert!(launcher.on_traffic_seen("dante", "late mDNS echo").is_none());
        assert!(!launcher.plugins.get("dante").unwrap().is_active);
        assert_eq!(docker.started().len(), 1);
    }

    /// always-on: never orphaned, never idle-reaped (rule book, Death step 5).
    #[test]
    fn an_always_on_plugin_is_neither_orphaned_nor_idled_out() {
        let (mut launcher, docker) = fake_launcher(1, 60);
        launcher.on_traffic_seen("ptp", "always on");
        launcher.on_traffic_seen("avb", "always on, by MILAN's token");
        assert!(launcher.plugins["milan"].is_active);
        for s in ["ptp", "milan"] {
            launcher.plugins.get_mut(s).unwrap().last_seen = Some(Instant::now() - Duration::from_secs(900));
        }
        assert!(launcher.reap_idle().is_empty());
        assert!(launcher.on_source_death("ptp", "last clock gone").is_none());
        assert!(launcher.on_source_death("avb", "last entity gone").is_none());
        assert!(docker.stopped().is_empty() && docker.executed().is_empty());
        assert!(launcher.plugins["ptp"].is_active && launcher.plugins["milan"].is_active);
    }

    #[test]
    fn test_source_death_of_a_plugin_that_is_already_gone_is_a_no_op() {
        let (mut launcher, docker) = fake_launcher(300, 60);
        assert!(launcher.on_source_death("printers", "no printers left").is_none());
        assert!(docker.executed().is_empty());
    }
}
