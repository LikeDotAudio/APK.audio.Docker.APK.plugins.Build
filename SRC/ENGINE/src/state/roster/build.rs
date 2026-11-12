// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The roster: every wire folded into one row per box.

use std::collections::BTreeMap;

use crate::net_utils::eui64_to_mac;
use crate::ping::PING_TTL_SECS;
use crate::state::roster::model::Placement;
use crate::state::{is_gateway_bus_resource, BenchDevice, DeviceService, DiscoveryState};

impl DiscoveryState {
    /// ── THE BENCH AS DEVICES, folded from the four observation maps.
    ///
    /// DERIVED, NEVER STORED. The listeners keep writing to `mdns_services`,
    /// `ptp_clocks`, `sap_sessions` and `devices` exactly as before — those are
    /// four honest records of four wires, and each is the right shape for the
    /// thing that writes it. This reads them as what a person actually has in
    /// front of them: boxes, each doing some number of things. Computing it on
    /// demand rather than maintaining a fifth map is the whole safety of it —
    /// a stored roster is a cache of four sources that can disagree with them,
    /// and the disagreement would show up as a device that is gone from every
    /// wire and still on the page.
    ///
    /// ⚠️ KEYED ON THE BOX, NOT THE ADDRESS. Keying on the address merged
    /// whatever had ever used it: after DHCP gave the Metro16's old .152 to a
    /// 33210A, one row at .152 was named "Agilent 33210A" and carried the Dante
    /// box's PTP clocks and `_netaudio` services. Each piece of evidence is now
    /// resolved to the MAC at its address (see `place`) and rows are keyed by
    /// MAC, falling back to the address when ARP has nothing. `address` stays
    /// the address; `address_current` says whether it is verified now.
    ///
    /// `ttl` is the silence past which a passive service stops counting toward
    /// a device being online; pass `presence_ttl_secs`.
    pub fn roster(&self, now: u64, ttl: u64) -> Vec<BenchDevice> {
        let mut rows: BTreeMap<String, BenchDevice> = BTreeMap::new();

        // Put one service on the row its placement names. Stale evidence is
        // shown (flagged) on its OWN box's row, never anyone else's, and never
        // makes that row online.
        let attach = |rows: &mut BTreeMap<String, BenchDevice>, p: &Placement, mut svc: DeviceService, live: bool| -> String {
            let row = rows.entry(p.key.clone()).or_insert_with(|| BenchDevice {
                key: p.key.clone(),
                address: p.address.clone(),
                addresses: Vec::new(),
                vendor: None,
                hostname: None,
                name: p.address.clone(),
                mac: p.mac.clone(),
                address_current: p.current,
                identity: None,
                models: Vec::new(),
                services: Vec::new(),
                first_seen: u64::MAX,
                last_seen: 0,
                is_online: false,
            });
            if p.current && !row.address_current {
                if row.name == row.address {
                    row.name = p.address.clone();
                }
                row.address = p.address.clone();
                row.address_current = true;
            }
            if row.mac.is_none() {
                row.mac = p.mac.clone();
            }
            svc.stale = p.stale;
            if live && !p.stale {
                row.is_online = true;
            }
            row.first_seen = row.first_seen.min(svc.first_seen);
            if !p.stale {
                row.last_seen = row.last_seen.max(svc.last_seen);
            }
            row.services.push(svc);
            p.key.clone()
        };
        let service = |wire: &str, kind: String, name: String, token: &str, heard: &str, first: u64, last: u64| DeviceService {
            wire: wire.to_string(),
            kind,
            name,
            plugin_token: token.to_string(),
            address: heard.trim().to_string(),
            first_seen: first,
            last_seen: last,
            stale: false,
        };

        // ── The probed instruments. These bring an IDENTITY as well as a
        // service: `*IDN?` is both "something is here" and "here is what it is".
        //
        // ⚠️ BUT A GPIB INSTRUMENT IS NOT A HOST. Everything on the E5810's bus
        //    shares 44.44.44.222, and keying on the address folded a 34401A
        //    and a 54641D into one row named after whichever came last. An
        //    instrument addressed THROUGH a gateway is its own row, keyed on
        //    its resource; the row still shows the gateway's address.
        //    A SERIAL INSTRUMENT IS NOT A HOST EITHER: its address is its port
        //    (`/dev/ttyUSB0`), which ARP has never heard of, and it is keyed on
        //    its resource the same way.
        for dev in self.devices.values().chain(self.serial_instruments.values().map(|s| &s.0)) {
            let fixed = (is_gateway_bus_resource(&dev.resource) || dev.resource.starts_with("ASRL"))
                .then_some(dev.resource.as_str());
            let mac = (!dev.mac.is_empty()).then_some(dev.mac.as_str());
            let Some(p) = self.place(&dev.ip, mac, dev.last_seen, fixed) else { continue };
            // An Unknown is named by where it sits on the bus — the one thing
            // known about it — so eight silent slots of a frame are eight rows
            // a reader can tell apart.
            let label = if dev.is_unidentified() {
                format!("Unknown @ {}", crate::scanner::gateway_device_name(&dev.resource).unwrap_or(&dev.resource))
            } else {
                format!("{} {}", dev.make, dev.model).trim().to_string()
            };
            let svc = service("visa", dev.resource.clone(), label.clone(), &dev.protocol, &dev.ip, dev.first_seen, dev.last_seen);
            let key = attach(&mut rows, &p, svc, self.device_trusted(dev, now));
            if !p.stale {
                // The instrument's own name wins over anything a passive wire
                // guessed: `*IDN?` is the device SAYING what it is.
                let row = rows.get_mut(&key).expect("just attached");
                row.name = label;
                row.identity = Some(dev.clone());
            }
        }

        // ── mDNS: the richest passive wire, and the only one that carries a
        // name a human chose ("Living Room", "Brother HL-L2405W").
        // A name heard more recently from ANOTHER address has moved there; the
        // older announcement is history, not a second box.
        for svc in self.mdns_services.values() {
            let named = !svc.device_name.trim().is_empty() && !svc.device_name.contains(&svc.source_ip);
            let moved = named
                && self.mdns_services.values().any(|o| {
                    o.plugin_token == svc.plugin_token
                        && o.device_name == svc.device_name
                        && o.source_ip != svc.source_ip
                        && o.last_seen > svc.last_seen
                });
            if moved {
                continue;
            }
            let Some(p) = self.place(&svc.source_ip, None, svc.last_seen, None) else { continue };
            if p.stale {
                continue;
            }
            let s = service("mdns", svc.service_type.clone(), svc.device_name.clone(), &svc.plugin_token, &svc.source_ip, svc.first_seen, svc.last_seen);
            let key = attach(&mut rows, &p, s, now.saturating_sub(svc.last_seen) <= ttl && self.trusted(svc.last_seen));
            // ONLY IF NOTHING BETTER, and only if the announcement is a name
            // rather than a restatement of the address: half of these arrive as
            // `chromecast:44.44.44.156`, which tells a reader nothing the
            // address column has not already said.
            //
            // THE BOX'S OWN INSTANCE OVER ONE IT HOSTS (ROAD-3726): a Cast box
            // leading a group announces both from one address, and whichever
            // came first named the row — .159, a Nest Mini, was the row
            // "Google-Cast-Group-4382…" and the page's lookup found the group's
            // part. A name the SRV record shows is hosted (served from another
            // instance's host) gives way to the box's own (`mdns::is_own_instance`).
            let row = rows.get_mut(&key).expect("just attached");
            let hosted_name = || {
                row.name != row.address
                    && crate::mdns::is_own_instance(&row.name) == Some(false)
                    && row.services.iter().any(|s| s.wire == "mdns" && s.plugin_token == svc.plugin_token && s.name == row.name)
            };
            if row.identity.is_none() && named
                && (row.name == row.address || (crate::mdns::is_own_instance(&svc.device_name) == Some(true) && hosted_name()))
            {
                row.name = svc.device_name.clone();
            }
        }

        // ── PTP: a clock, named by its identity and its domain. Its EUI-64
        // names the box's MAC, so a clock is never filed under whoever holds
        // the address it USED to send from.
        for clock in self.ptp_clocks.values() {
            let mac = eui64_to_mac(&clock.clock_identity);
            let Some(p) = self.place(&clock.source_ip, mac.as_deref(), clock.last_seen, None) else { continue };
            if p.stale && p.mac.is_none() {
                continue;
            }
            let s = service("ptp", format!("PTP domain {}", clock.domain), clock.clock_identity.clone(), "ptp", &clock.source_ip, clock.first_seen, clock.last_seen);
            attach(&mut rows, &p, s, now.saturating_sub(clock.last_seen) <= ttl && self.trusted(clock.last_seen));
        }

        // ── SAP: an AES67/Ravenna session being offered.
        for session in self.sap_sessions.values() {
            let Some(p) = self.place(&session.source_ip, None, session.last_seen, None) else { continue };
            if p.stale {
                continue;
            }
            let s = service("sap", "SAP session".to_string(), session.session_name.clone(), "sap", &session.source_ip, session.first_seen, session.last_seen);
            attach(&mut rows, &p, s, now.saturating_sub(session.last_seen) <= ttl && self.trusted(session.last_seen));
        }

        // ── PING: "hello, are you there?" answered. The only wire that finds a
        // box which announces nothing, so for many rows it is the only service.
        // Its MAC came from ARP at the moment it answered, so it files under
        // that MAC like any other evidence that names one.
        for seen in self.ping_hosts.values() {
            if now.saturating_sub(seen.last_seen) > PING_TTL_SECS * 4 {
                continue;
            }
            let h = &seen.host;
            let Some(p) = self.place(&h.ip, h.mac.as_deref(), seen.last_seen, None) else { continue };
            if p.stale {
                continue;
            }
            // No round trip means it answered ARP but not the echo.
            let rtt = h.rtt_ms.map(|ms| format!("{ms:.1} ms")).unwrap_or_else(|| "ARP only".to_string());
            let s = service("ping", "ping".to_string(), rtt, "ping", &h.ip, seen.first_seen, seen.last_seen);
            let live = now.saturating_sub(seen.last_seen) <= PING_TTL_SECS && self.trusted(seen.last_seen);
            let key = attach(&mut rows, &p, s, live);
            // Reverse DNS is a name somebody chose; better than a bare address,
            // worse than anything the device says about itself.
            let row = rows.get_mut(&key).expect("just attached");
            if row.vendor.is_none() {
                row.vendor = h.vendor.clone();
            }
            if row.hostname.is_none() {
                row.hostname = h.hostname.clone();
            }
            if let Some(name) = h.hostname.as_ref().filter(|_| row.identity.is_none() && row.name == row.address) {
                row.name = name.clone();
            }
        }

        // ── DANTE: what the controller read off the box itself — name,
        // manufacturer, channel counts. Filed under the address it is HEARD on
        // now (dante_current_address), by its MAC, so the box it announced and
        // the box it is controlling are one row with both services under it.
        let dante_ttl = self.dante_ttl();
        for dev in self.dante_devices.values() {
            let Some((address, verified)) = self.dante_current_address(dev, now) else { continue };
            let mac = (!dev.mac.is_empty()).then_some(dev.mac.as_str());
            let fresh = self.dante_freshness(dev);
            let Some(mut p) = self.place(&address, mac, fresh, None) else { continue };
            p.current &= verified;
            let live = dev.online && now.saturating_sub(fresh) <= dante_ttl && self.trusted(fresh);
            let mut key = p.key.clone();
            for kind in dev.service_kinds() {
                key = attach(&mut rows, &p, service("dante", kind, dev.name.clone(), "dante", &address, dev.first_seen, fresh), live);
            }
            // The Dante device name is what the device itself reports over
            // ARC — better than any mDNS guess, second only to `*IDN?`.
            if let Some(row) = rows.get_mut(&key) {
                if row.identity.is_none() && !dev.name.trim().is_empty() {
                    row.name = dev.name.clone();
                }
                if row.vendor.is_none() && !dev.manufacturer.trim().is_empty() {
                    row.vendor = Some(dev.manufacturer.trim().to_string());
                }
            }
        }

        // An address ARP knows nothing about may hold a row by address AND a
        // row by the MAC some evidence named. When exactly one MAC row claims
        // that address as current, they are the same box; with two, nothing
        // says which, and they stay apart.
        let addr_keys: Vec<String> = rows.keys().filter(|k| k.starts_with("addr:")).cloned().collect();
        for k in addr_keys {
            let address = rows[&k].address.clone();
            let owners: Vec<String> = rows
                .iter()
                .filter(|(key, r)| key.starts_with("mac:") && r.address == address && r.address_current)
                .map(|(key, _)| key.clone())
                .collect();
            if let [owner] = &owners[..] {
                let from = rows.remove(&k).expect("listed");
                let into = rows.get_mut(owner).expect("listed");
                if into.identity.is_none() && into.name == into.address && from.name != from.address {
                    into.name = from.name;
                }
                into.is_online |= from.is_online;
                if into.vendor.is_none() {
                    into.vendor = from.vendor;
                }
                if into.hostname.is_none() {
                    into.hostname = from.hostname;
                }
                into.first_seen = into.first_seen.min(from.first_seen);
                into.last_seen = into.last_seen.max(from.last_seen);
                into.services.extend(from.services);
            }
        }

        let mut roster: Vec<BenchDevice> = rows.into_values().collect();
        for device in &mut roster {
            if device.first_seen == u64::MAX {
                device.first_seen = device.last_seen;
            }
            // Past its TTL a row is history: the address is where it WAS.
            if !device.is_online {
                device.address_current = false;
            }
            // Newest service first, so the reason a device is on the page is
            // the first thing read under it.
            device.services.sort_by(|a, b| b.last_seen.cmp(&a.last_seen));
            if device.vendor.is_none() {
                device.vendor = device.identity.as_ref().map(|i| i.make.trim().to_string()).filter(|m| !m.is_empty());
            }
            let mut addresses = vec![device.address.clone()];
            for svc in &device.services {
                if !svc.address.is_empty() && !addresses.contains(&svc.address) {
                    addresses.push(svc.address.clone());
                }
            }
            device.addresses = addresses;
        }
        self.attach_models(&mut roster);
        // Instruments first (they are what the bench is FOR), then whatever was
        // heard most recently.
        roster.sort_by(|a, b| {
            b.identity
                .is_some()
                .cmp(&a.identity.is_some())
                .then(b.last_seen.cmp(&a.last_seen))
                .then(a.address.cmp(&b.address))
        });
        roster
    }
}
