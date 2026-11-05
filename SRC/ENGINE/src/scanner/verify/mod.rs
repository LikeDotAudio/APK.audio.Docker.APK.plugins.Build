// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Phase 1: re-verifying each known device as itself, at its remembered address.

use std::collections::HashMap;

use crate::net_utils::read_arp_macs;
use crate::state::now_secs;

use super::device::{identity_matches, DiscoveredDevice, ScannerEvent, LISTED, REIDENTIFY_SECS};
use super::gpib::gateway::gateway_listeners;
use super::gpib::names::gateway_device_name;
use super::gpib::walk::unidentified_retry_due;
use super::idn::ScpiInfo;
use super::probe::session::probe_resource_identity;
use super::store::Scanner;

#[cfg(test)]
mod tests;

/// What one re-verification found at a remembered address.
enum Verdict {
    /// It answered as itself. `Some` when `*IDN?` was asked this pass.
    Itself(Option<ScpiInfo>),
    /// A DIFFERENT instrument answered there. The remembered one is not there.
    Other(ScpiInfo),
    /// Nothing answered as an instrument.
    Absent,
    /// Listed on its gateway's bus but `*IDN?` got no answer this pass: not
    /// refreshed and not condemned — it decays on VERIFIED_TTL_SECS.
    Unconfirmed,
    /// Listed on its gateway's bus and never identified: KINDA — seen, not
    /// online (see `DiscoveredDevice::listed_now`).
    Listed,
}

fn mark_offline(dev: &mut DiscoveredDevice, events: &mut Vec<ScannerEvent>, why: &str) {
    // A listed Unknown leaving the listing is a change worth telling, too.
    let was_online = dev.is_online || dev.status == LISTED;
    dev.is_online = false;
    dev.status = "offline".to_string();
    if was_online {
        println!(
            "⚠️ [DISCOVERY-CIRCLING] Known device went OFFLINE at {}:{}: {} {} ({}) — {}",
            dev.ip, dev.port, dev.make, dev.model, dev.serial, why
        );
        events.push(ScannerEvent::DeviceOffline(dev.clone()));
    }
}

impl Scanner {
    /// Phase 1: Verify previously discovered devices — AS THEMSELVES.
    pub fn check_known_devices(&mut self) -> Vec<ScannerEvent> {
        let arp = read_arp_macs();
        self.check_known_devices_with(now_secs(), &arp, &gateway_listeners, &probe_resource_identity)
    }

    /// check_known_devices() with the clock, the ARP table and the two network
    /// probes handed in, so the identity rule is testable without a bench.
    ///
    /// ⚠️ "SOMETHING ANSWERED" IS NOT "IT IS HERE". This used to open 5025 and
    /// call any reply a verification, so after DHCP moved the 33210A off .155
    /// whatever held .155 next kept it "online" there. Now each remembered
    /// address is asked `*IDN?` and the answer must be the SAME instrument
    /// (identity_matches). A different instrument answering means the
    /// remembered one is NOT there: it goes offline at that address and the
    /// sweep's reconcile-by-serial finds it wherever it went. The instrument
    /// that did answer is recorded as what it is.
    /// STILL ONE SESSION PER BOX: the `*IDN?` replaces the old liveness poke,
    /// under the same per-address lock, and an address another verified
    /// instrument already holds is not asked on a stale record's behalf.
    pub fn check_known_devices_with(
        &mut self,
        now: u64,
        arp: &HashMap<String, String>,
        listers: &dyn Fn(&str) -> Option<Vec<String>>,
        idn: &dyn Fn(&str, u16, &str) -> Option<ScpiInfo>,
    ) -> Vec<ScannerEvent> {
        let mut events = Vec::new();

        // A GPIB INSTRUMENT IS CONNECTED WHEN ITS GATEWAY SAYS IT IS ON THE
        // BUS — not when the gateway's own port answers, which is what this
        // used to check, so a meter unplugged from the bus stayed "online" for
        // as long as the E5810 was powered. One Find per gateway per pass.
        let mut gateways: HashMap<String, u16> = HashMap::new();
        for d in self.known_devices.values() {
            if gateway_device_name(&d.resource).is_some() {
                gateways.entry(d.ip.clone()).or_insert(d.port);
            }
        }
        let listed: HashMap<String, Option<Vec<String>>> =
            gateways.keys().map(|ip| (ip.clone(), listers(ip))).collect();

        // Where a VERIFIED instrument already stands: a gateway bus address by
        // resource, anything else by IP. A stale record pointing there is not
        // probed — the answer is known, and it is someone else.
        let held_by = |d: &DiscoveredDevice| -> String {
            if gateway_device_name(&d.resource).is_some() {
                d.resource.to_ascii_lowercase()
            } else {
                d.ip.clone()
            }
        };
        let mut occupied: HashMap<String, Vec<String>> = HashMap::new();
        for d in self.known_devices.values().filter(|d| d.verified_now(now)) {
            occupied.entry(held_by(d)).or_default().push(d.id.clone());
        }

        let mut answered_instead: Vec<(ScpiInfo, String, u16, String)> = Vec::new();
        let mut ids: Vec<String> = self.known_devices.keys().cloned().collect();
        ids.sort();
        for id in ids {
            let dev = self.known_devices[&id].clone();
            let mac_now = arp.get(&dev.ip).map(String::as_str);
            let ask = || match idn(&dev.ip, dev.port, &dev.resource) {
                Some(info) if identity_matches(&dev, &info, mac_now) => Some(Verdict::Itself(Some(info))),
                Some(info) => Some(Verdict::Other(info)),
                None => None,
            };
            let someone_else_there = occupied.get(&held_by(&dev)).is_some_and(|holders| !holders.contains(&id));
            let verdict = if someone_else_there {
                Verdict::Absent
            } else {
                match gateway_device_name(&dev.resource) {
                    Some(name) => {
                        let on_bus = listed
                            .get(&dev.ip)
                            .and_then(|l| l.as_ref())
                            .map(|l| l.iter().any(|n| n.eq_ignore_ascii_case(name)));
                        match on_bus {
                            Some(false) => Verdict::Absent,
                            // Listed, and its name was confirmed recently.
                            Some(true)
                                if dev.verified_now(now)
                                    && now.saturating_sub(dev.identified_at) < REIDENTIFY_SECS =>
                            {
                                Verdict::Itself(None)
                            }
                            // Listed and never identified: being listed is NOT
                            // presence, only "something is there" — kinda.
                            // `*IDN?` is retried on the slow clock — each miss
                            // holds the one bus for seconds.
                            Some(true) if dev.is_unidentified() => {
                                if unidentified_retry_due(&dev.ip, name, now) {
                                    ask().unwrap_or(Verdict::Listed)
                                } else {
                                    Verdict::Listed
                                }
                            }
                            // Listed, but who it is must be asked again.
                            Some(true) => ask().unwrap_or(Verdict::Unconfirmed),
                            // The gateway has no list: `*IDN?` is the only word.
                            None => ask().unwrap_or(Verdict::Absent),
                        }
                    }
                    None => ask().unwrap_or(Verdict::Absent),
                }
            };

            let dev = self.known_devices.get_mut(&id).expect("id from this map");
            match verdict {
                Verdict::Itself(info) => {
                    dev.is_online = true;
                    dev.status = if dev.is_unidentified() { "unidentified" } else { "identified" }.to_string();
                    dev.last_seen = now;
                    if info.is_some() {
                        dev.identified_at = now;
                    }
                    if let Some(mac) = mac_now {
                        dev.mac = mac.to_string();
                    }
                    println!(
                        "🔄 [DISCOVERY-CIRCLING] Known device verified AS ITSELF: {} {} ({}) at {}:{}",
                        dev.make, dev.model, dev.serial, dev.ip, dev.port
                    );
                    events.push(ScannerEvent::DeviceVerified(dev.clone()));
                }
                Verdict::Other(info) => {
                    println!(
                        "🚫 [DISCOVERY-CIRCLING] {} {} ({}) is NOT at {} — {} {} ({}) answered there instead",
                        dev.make, dev.model, dev.serial, dev.resource, info.make, info.model, info.serial
                    );
                    answered_instead.push((info, dev.ip.clone(), dev.port, dev.resource.clone()));
                    // An Unknown that finally answered is not a device that
                    // left: reconcile below replaces it with what it said.
                    if !dev.is_unidentified() {
                        mark_offline(dev, &mut events, "a different instrument answers at that address");
                    }
                }
                Verdict::Absent => mark_offline(dev, &mut events, "not answering as itself"),
                Verdict::Unconfirmed => {}
                Verdict::Listed => {
                    dev.is_online = false;
                    dev.status = LISTED.to_string();
                    dev.last_seen = now;
                    if let Some(mac) = mac_now {
                        dev.mac = mac.to_string();
                    }
                }
            }
        }

        // THE FIVE-MINUTE RULE, applied to whatever was not refreshed above.
        for dev in self.known_devices.values_mut() {
            if dev.is_online && !dev.verified_now(now) {
                mark_offline(dev, &mut events, "not verified within VERIFIED_TTL_SECS");
            }
        }

        // What DID answer at an address a remembered device no longer holds.
        // Reconciled like any sweep find: by serial it may be a known device
        // that moved here, otherwise it is new.
        for (info, ip, port, resource) in answered_instead {
            let mac = arp.get(&ip).cloned().unwrap_or_default();
            let dev = self.reconcile_or_insert_device(info, &ip, port, &resource, &mac, now);
            events.push(ScannerEvent::DeviceDiscovered(dev));
        }

        // Listeners the gateway reports that are not a known device yet: the
        // instrument somebody just plugged into the bus. The IP sweep cannot
        // find it — it skips an address that already has a device online.
        for (ip, names) in &listed {
            let Some(names) = names else { continue };
            let fresh: Vec<String> = names
                .iter()
                .filter(|n| {
                    !self.known_devices.values().any(|d| {
                        d.ip == *ip
                            && gateway_device_name(&d.resource).is_some_and(|k| k.eq_ignore_ascii_case(n))
                    })
                })
                .filter(|n| unidentified_retry_due(ip, n, now))
                .cloned()
                .collect();
            let port = gateways[ip];
            let mac = arp.get(ip).cloned().unwrap_or_default();
            for name in fresh {
                let resource = format!("TCPIP0::{ip}::{name}::INSTR");
                match idn(ip, port, &resource) {
                    Some(info) => {
                        println!("🎯 [GPIB] {} {} ({}) at {} on {}", info.make, info.model, info.serial, name, ip);
                        let dev = self.reconcile_or_insert_device(info, ip, port, &resource, &mac, now);
                        events.push(ScannerEvent::DeviceDiscovered(dev));
                    }
                    None => {
                        println!("❔ [GPIB] {name} on {ip} is listed by the gateway but did not answer *IDN? — recorded as Unknown");
                        let dev = self.reconcile_or_insert_device(ScpiInfo::unidentified(), ip, port, &resource, &mac, now);
                        events.push(ScannerEvent::DeviceDiscovered(dev));
                    }
                }
            }
        }

        if !events.is_empty() {
            self.save();
        }

        events
    }
}
