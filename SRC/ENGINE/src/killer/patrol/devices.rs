// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The device arm of the patrol: actively probed devices (VISA, SCPI, LXI).
//! A device seen inside its TTL is alive; past it, the liveness probe
//! decides. A dead device is buried, and its plugin is unspun when no other
//! online device speaks its protocol.

use super::super::probe::probe_host_liveness;
use super::super::sentinel::Killer;
use crate::state::DeathRecord;

/// What the patrol reads of one device, cloned under the state lock.
struct DeviceRow {
    id: String,
    ip: String,
    port: u16,
    protocol: String,
    make: String,
    model: String,
    last_seen: u64,
    was_online: bool,
}

impl Killer {
    pub(super) fn patrol_devices(&self, now: u64, confirmed_deaths: &mut Vec<DeathRecord>) {
        let (device_ttl, devices_snapshot) = self.snapshot_devices();

        for row in devices_snapshot {
            // ⚠️ A DEVICE SEEN WITHIN ITS TTL IS ALIVE AND IS NOT PROBED AGAIN.
            // This is the rule the mDNS arm (mdns.rs) has always had, and the
            // device arm not having it cost a real instrument:
            //   THE 33220A ON THIS BENCH TAKES ONE SCPI SESSION AT A TIME.
            //   Measured — one `*IDN?` to 44.44.44.33:5025 while it is idle
            //   answers `Agilent Technologies,33220A,MY44044028,2.07-…`; a
            //   second socket opened while the first is live times out.
            //   The scanner's check_known_devices() probes it on the 30s
            //   circling loop and this patrol probed it on its own timer, so
            //   whichever arrived while the other held the socket got nothing
            //   and called a healthy generator DEAD. The engine logged it
            //   `verified ONLINE` ten times and buried it ten times, alternating
            //   — and the Discovered Devices tab flickered between 1 and 0,
            //   which is what somebody watching it reports as "empty".
            // SO THE PROBE IS THE FALLBACK, NOT THE FIRST MOVE. The scanner has
            // just talked to this device; a second opinion taken 200ms later
            // adds no information and, on a single-session instrument, destroys
            // the one that was already correct.
            let silent = now.saturating_sub(row.last_seen);
            let is_alive = if silent <= device_ttl {
                true
            } else {
                probe_host_liveness(&row.ip, Some(row.port), &row.protocol)
            };

            if !is_alive {
                confirmed_deaths.extend(self.reap_device(now, row));
            } else if !row.was_online {
                // ⚠️ NO REVIVAL HERE. A port answering is not the device
                // answering AS ITSELF — after a DHCP move it is whoever holds
                // that address now. Only the scanner's identity check
                // (check_known_devices) may put a device back online.
            }
        }
    }

    /// THE TTL COMES OUT WITH THE SNAPSHOT so the freshness rule uses the
    /// same number the reaper does, read under the same lock.
    fn snapshot_devices(&self) -> (u64, Vec<DeviceRow>) {
        let st = self.state.lock().unwrap();
        (st.presence_ttl_secs, st.devices
            .values()
            .map(|d| DeviceRow {
                id: d.id.clone(),
                ip: d.ip.clone(),
                port: d.port,
                protocol: d.protocol.clone(),
                make: d.make.clone(),
                model: d.model.clone(),
                last_seen: d.last_seen,
                was_online: d.is_online,
            })
            .collect())
    }

    /// Declare one device dead: off the live table into the graveyard, its
    /// presence topic erased, and its plugin unspun when no other online
    /// device speaks its protocol. (A device kind serves no plugin in the
    /// lifecycle's sense — it is the scanner's — so this arm keeps its own
    /// rule for the protocol's plugin.)
    fn reap_device(&self, now: u64, row: DeviceRow) -> Option<DeathRecord> {
        let DeviceRow { id, ip, port, protocol, make, model, .. } = row;
        println!("💀 [KILLER] Device {} {} [{}:{}] is DEAD / unresponsive!", make, model, ip, port);
        let reason = format!("liveness probe failed at {}:{}; device powered off or unreachable", ip, port);
        let rec = self.bury_one(|st| st.devices.retract(&id, now, reason))?;

        // Unspin container & shut off process if no other live device uses this protocol
        let other_devices_live = {
            let st = self.state.lock().unwrap();
            st.devices.values().any(|d| d.protocol == protocol && d.is_online)
        };
        if !other_devices_live {
            self.execute_death_for_service(&protocol, &format!("all {} devices are dead", protocol));
        }
        Some(rec)
    }
}
