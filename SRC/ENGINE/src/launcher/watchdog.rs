// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Reading back every running target, executing the dead, rebuilding the wanted.

use std::sync::Arc;
use std::time::Instant;

use super::events::LifecycleEvent;
use super::facts::ContainerFacts;
use super::registry::Launcher;

impl Launcher {
    /// Read back what Docker really thinks of every plugin we believe is up, and
    /// execute the ones that are dead. Runs every tick.
    ///
    /// A dead container is SIGKILLed and force-removed — never left sitting in
    /// `exited` where `docker ps -a` still lists a corpse and the next launch
    /// would resurrect stale state. If the traffic that justified the plugin is
    /// still live and the grave period has passed, it is rebuilt from scratch.
    pub fn watchdog(&mut self) -> Vec<LifecycleEvent> {
        let mut events = Vec::new();
        let now = Instant::now();
        let inactivity = self.inactivity_timeout;
        let grave_period = self.grave_period;
        let compose_path = self.compose_path.clone();
        let docker = Arc::clone(&self.docker);

        // The plugins compose raises: looked at, never touched (status.rs).
        let watched: Vec<(String, String)> = self
            .declared
            .values()
            .filter(|d| !d.raise.supervised())
            .map(|d| (d.service.clone(), d.container_name.clone()))
            .collect();
        for (service, container) in watched {
            self.observed.insert(service, docker.inspect(&container));
        }

        for target in self.plugins.values_mut() {
            let facts = docker.inspect(&target.container_name);
            let was_active = target.is_active;
            target.facts = facts.clone();

            // Not ours yet, but running — adopt it so the dashboard tells the truth.
            if !was_active {
                if facts.running && facts.health != "unhealthy" {
                    target.is_active = true;
                    target.launched_at = Some(Instant::now());
                    // Give it the full inactivity window to justify itself,
                    // otherwise an adopted container would never be reaped.
                    target.last_seen.get_or_insert_with(Instant::now);
                    events.push(LifecycleEvent {
                        service_name: target.service_name.clone(),
                        container_name: target.container_name.clone(),
                        action: "adopted",
                        reason: "container found already running".to_string(),
                    });
                }
                continue;
            }

            let reason = match facts.death_reason() {
                Some(r) => r,
                None => continue,
            };

            println!(
                "💀 [WATCHDOG] Plugin '{}' is DEAD: {} — executing container {}",
                target.service_name, reason, target.container_name
            );

            // A container that already vanished needs no execution.
            let blown_up = !facts.exists || docker.execute(&target.container_name);
            target.is_active = false;
            target.deaths += 1;
            target.last_death_reason = Some(reason.clone());
            target.launched_at = None;
            target.grave_until = Some(now + grave_period);
            target.facts = ContainerFacts::gone();

            events.push(LifecycleEvent {
                service_name: target.service_name.clone(),
                container_name: target.container_name.clone(),
                action: "died",
                reason: if blown_up {
                    format!("{reason}; container SIGKILLed and removed")
                } else {
                    format!("{reason}; container could not be removed")
                },
            });

            // The wire is still busy — whatever it was serving still needs serving.
            // A crash loop stays buried for the grave period; everything else comes
            // straight back, because the traffic that asked for it has not stopped.
            let traffic_live = target
                .last_seen
                .map(|t| now.duration_since(t) <= inactivity)
                .unwrap_or(false);
            let crash_loop = reason.starts_with("restart loop") || reason.starts_with("healthcheck");

            if traffic_live && !crash_loop {
                if docker.start(&compose_path, &target.service_name, &target.container_name) {
                    target.is_active = true;
                    target.launched_at = Some(Instant::now());
                    target.grave_until = None;
                    target.facts = docker.inspect(&target.container_name);
                    events.push(LifecycleEvent {
                        service_name: target.service_name.clone(),
                        container_name: target.container_name.clone(),
                        action: "relaunched",
                        reason: format!("rebuilt after death: {reason}"),
                    });
                }
            }
        }

        events
    }
}

#[cfg(test)]
mod tests {
    use super::super::facts::{ContainerFacts, RESTART_LOOP_THRESHOLD};
    use super::super::test_support::fake_launcher;
    use std::time::{Duration, Instant};

    #[test]
    fn test_watchdog_executes_an_exited_container_and_rebuilds_it() {
        let (mut launcher, docker) = fake_launcher(300, 60);
        launcher.on_traffic_seen("sap", "SAP session from 192.168.1.30");
        assert!(launcher.plugins.get("sap").unwrap().is_active);

        // The container falls over while the wire stays busy.
        docker.set(
            "Plugin-SAP",
            ContainerFacts {
                exists: true,
                running: false,
                status: "exited".to_string(),
                exit_code: 1,
                health: "none".to_string(),
                ..Default::default()
            },
        );

        let events = launcher.watchdog();
        let death = events
            .iter()
            .find(|e| e.service_name == "sap" && e.action == "died")
            .expect("watchdog notices the exit");
        assert!(death.reason.contains("code 1"));
        assert!(death.reason.contains("SIGKILLed and removed"));
        assert_eq!(docker.executed(), vec!["Plugin-SAP".to_string()]);

        // Traffic is still live, so it comes straight back.
        assert!(events.iter().any(|e| e.action == "relaunched"));
        let target = launcher.plugins.get("sap").unwrap();
        assert!(target.is_active);
        assert_eq!(target.deaths, 1);
        assert!(target.grave_until.is_none());
    }

    #[test]
    fn test_watchdog_buries_a_crash_looping_container_instead_of_rebuilding_it() {
        let (mut launcher, docker) = fake_launcher(300, 60);
        launcher.on_traffic_seen("nmos", "mDNS _nmos-node from 192.168.1.9");

        docker.set(
            "Plugin-NMOS",
            ContainerFacts {
                exists: true,
                running: false,
                status: "restarting".to_string(),
                health: "none".to_string(),
                restart_count: RESTART_LOOP_THRESHOLD + 2,
                ..Default::default()
            },
        );

        let events = launcher.watchdog();
        assert!(events.iter().any(|e| e.action == "died"));
        assert_eq!(docker.executed(), vec!["Plugin-NMOS".to_string()]);
        assert!(
            !events.iter().any(|e| e.action == "relaunched"),
            "a crash loop is not answered by relaunching into the same loop"
        );

        let target = launcher.plugins.get("nmos").unwrap();
        assert!(!target.is_active);
        assert!(target.grave_until.is_some());

        // And traffic inside the grave period does not resurrect it.
        assert!(launcher.on_traffic_seen("nmos", "more mDNS").is_none());
        assert_eq!(docker.started().len(), 1, "no second start while buried");
    }

    #[test]
    fn test_watchdog_does_not_relaunch_when_the_traffic_has_stopped_too() {
        let (mut launcher, docker) = fake_launcher(300, 60);
        launcher.on_traffic_seen("milan", "Milan stream seen");
        // Container vanished, and nothing has been heard on the wire in ages.
        docker.containers.lock().unwrap().remove("Plugin-MILAN");
        launcher.plugins.get_mut("milan").unwrap().last_seen =
            Some(Instant::now() - Duration::from_secs(10_000));

        let events = launcher.watchdog();
        let death = events
            .iter()
            .find(|e| e.service_name == "milan" && e.action == "died")
            .expect("a vanished container is a death");
        assert!(death.reason.contains("vanished"));
        assert!(
            docker.executed().is_empty(),
            "nothing to execute — Docker had already lost it"
        );
        assert!(!events.iter().any(|e| e.action == "relaunched"));
    }

    #[test]
    fn test_watchdog_adopts_a_container_someone_else_started() {
        let (mut launcher, docker) = fake_launcher(300, 60);
        docker.running("Plugin-OSC");

        let events = launcher.watchdog();
        let adopted = events
            .iter()
            .find(|e| e.service_name == "osc")
            .expect("a running container we did not start is adopted");
        assert_eq!(adopted.action, "adopted");
        assert!(launcher.plugins.get("osc").unwrap().is_active);
        assert!(docker.executed().is_empty());
    }
}
