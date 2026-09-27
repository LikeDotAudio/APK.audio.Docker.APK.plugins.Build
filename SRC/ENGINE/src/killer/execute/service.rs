// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `Killer::execute_death_for_service` — unspin a service's container through
//! the launcher (or kill it directly when the launcher does not know it), kill
//! its host processes, and record the event.

use super::super::naming::container_name_for_service;
use super::super::sentinel::Killer;
use super::{blow_up_docker_container, shut_off_host_processes};

impl Killer {
    /// Unspins and blows up Docker containers and shuts off host processes for a service.
    pub fn execute_death_for_service(&self, service_name: &str, reason: &str) {
        let container_name = container_name_for_service(service_name);
        println!(
            "💣 [KILLER] Unspinning and blowing up '{}' (container: {}) — reason: {}",
            service_name, container_name, reason
        );

        // 1. Unspin and execute Docker container via Launcher supervisor
        let ev_opt = {
            let mut l = self.launcher.lock().unwrap();
            l.on_source_death(service_name, reason)
        };

        if let Some(ev) = ev_opt {
            self.reporter.publish_lifecycle(
                &ev.service_name,
                &ev.container_name,
                ev.action,
                &ev.reason,
            );
        } else {
            // Direct execution fallback if not registered in Launcher
            blow_up_docker_container(&*self.docker, &container_name);
            self.reporter.publish_lifecycle(
                service_name,
                &container_name,
                "executed",
                &format!("{reason}; container SIGKILLed and removed"),
            );
        }

        // 2. Shut off any associated host processes mercilessly
        shut_off_host_processes(service_name);

        // 3. Record death event in state
        let plugins = self.launcher.lock().unwrap().status_snapshot();
        {
            let mut st = self.state.lock().unwrap();
            st.plugins = plugins;
            st.add_event(
                "death",
                service_name,
                &format!("💥 BLOWN UP: Container {} unspun and killed ({})", container_name, reason),
                serde_json::json!({
                    "action": "killed",
                    "service": service_name,
                    "container": container_name,
                    "reason": reason,
                }),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::test_support::rig;

    #[test]
    fn test_execute_death_for_service_blows_up_docker() {
        let rig = rig();

        rig.killer.execute_death_for_service("ptp", "all clocks dead");

        let executed = rig.docker.executed.lock().unwrap().clone();
        assert!(executed.contains(&"Plugin-PTP".to_string()));

        let st = rig.state.lock().unwrap();
        assert!(st.events.iter().any(|e| e.category == "death" && e.protocol == "ptp"));
    }
}
