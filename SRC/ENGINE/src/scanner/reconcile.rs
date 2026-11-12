// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Filing one `*IDN?` answer under the right record — or a new one.

use crate::net_utils::normalize_mac;

use super::device::{resource_slug, serial_is_usable, DiscoveredDevice};
use super::idn::ScpiInfo;
use super::store::Scanner;

impl Scanner {
    pub(in crate::scanner) fn reconcile_or_insert_device(
        &mut self,
        scpi: ScpiInfo,
        ip: &str,
        port: u16,
        resource: &str,
        mac: &str,
        now: u64,
    ) -> DiscoveredDevice {
        // ⚠️ A SERIAL OF "0" IS NOT AN IDENTITY. Every HP 34401A on this bench
        //    answers `HEWLETT-PACKARD,34401A,0,11-5-3`, so matching on it filed
        //    the three behind the E5810 as ONE device (`34401a-0`), each walk
        //    "relocating" it between gpib7,2 / ,4 / ,5. Without a usable
        //    serial the RESOURCE is the identity — the rule the VISA hunter
        //    and `apkaudio_contracts::identity` already use.
        // ⚠️ AND A SHARED ADDRESS IS NOT ONE EITHER. A serial-less record is
        //    only this answer if the model matches and the MAC does not
        //    contradict it; the old "same model, currently offline" guess is
        //    gone — it handed one unit's history to another.
        let unidentified = scpi.is_unidentified();
        if !unidentified {
            let retired: Vec<String> = self
                .known_devices
                .iter()
                .filter(|(_, d)| d.is_unidentified() && d.resource.eq_ignore_ascii_case(resource))
                .map(|(k, _)| k.clone())
                .collect();
            for k in retired {
                println!("🪪 [GPIB] {resource} was Unknown — it has now said what it is");
                self.known_devices.remove(&k);
            }
        }
        // A known instrument that merely missed this `*IDN?` (busy on its
        // one bus) is still that instrument — never an Unknown beside it.
        if unidentified {
            if let Some(known) = self
                .known_devices
                .values()
                .find(|d| !d.is_unidentified() && d.resource.eq_ignore_ascii_case(resource))
            {
                return known.clone();
            }
        }
        let usable = serial_is_usable(&scpi.serial);
        let mac_now = normalize_mac(mac);
        let existing_key = self.known_devices.iter().find_map(|(k, d)| {
            let matched = if usable {
                d.serial.trim().eq_ignore_ascii_case(scpi.serial.trim())
            } else {
                !serial_is_usable(&d.serial)
                    && d.resource.eq_ignore_ascii_case(resource)
                    && d.model.trim().eq_ignore_ascii_case(scpi.model.trim())
                    && match (normalize_mac(&d.mac), &mac_now) {
                        (Some(a), Some(b)) => a == *b,
                        _ => true,
                    }
            };
            matched.then(|| k.clone())
        });

        if let Some(old_key) = existing_key {
            let mut dev = self.known_devices.remove(&old_key).unwrap();
            println!(
                "🎯 [DISCOVERY-RECONCILE] Device relocated/updated: {} {} (Serial: {}) moved from {}:{} to {}:{}",
                dev.make, dev.model, dev.serial, dev.ip, dev.port, ip, port
            );
            dev.ip = ip.to_string();
            dev.port = port;
            dev.resource = resource.to_string();
            // An Unknown is LISTED (kinda), never online — see `listed_now`.
            dev.status = if unidentified { super::device::LISTED } else { "identified" }.to_string();
            dev.is_online = !unidentified;
            dev.last_seen = now;
            if !unidentified {
                dev.identified_at = now;
            }
            dev.mac = mac_now.unwrap_or_default();
            if !scpi.make.is_empty() && scpi.make != "Unknown" {
                dev.make = scpi.make;
            }
            if !scpi.model.is_empty() {
                dev.model = scpi.model;
            }
            if !scpi.serial.is_empty() {
                dev.serial = scpi.serial;
            }
            if !scpi.firmware.is_empty() {
                dev.firmware = scpi.firmware;
            }
            if !scpi.raw_idn.is_empty() {
                dev.raw_idn = scpi.raw_idn;
            }
            self.known_devices.insert(dev.id.clone(), dev.clone());
            dev
        } else {
            let mut id = format!(
                "{}-{}",
                scpi.model.to_lowercase().replace(' ', "-"),
                if usable {
                    scpi.serial.to_lowercase().replace(' ', "-")
                } else {
                    resource_slug(resource)
                }
            );
            // Same model at the same resource but a different box (the MAC
            // says so): a new record, never an overwrite of the old one.
            if self.known_devices.contains_key(&id) {
                id = format!("{}-{}", id, mac_now.as_deref().unwrap_or("x").replace(':', ""));
            }
            let dev = DiscoveredDevice {
                id: id.clone(),
                ip: ip.to_string(),
                port,
                protocol: "visa".to_string(),
                family: scpi.family,
                make: scpi.make,
                model: scpi.model,
                serial: scpi.serial,
                firmware: scpi.firmware,
                raw_idn: scpi.raw_idn,
                resource: resource.to_string(),
                status: if unidentified { super::device::LISTED } else { "identified" }.to_string(),
                is_online: !unidentified,
                first_seen: now,
                last_seen: now,
                mac: mac_now.unwrap_or_default(),
                identified_at: if unidentified { 0 } else { now },
                ..Default::default()
            };
            println!(
                "🎯 [DISCOVERY-SCAN] NEW EQUIPMENT DISCOVERED: {} {} (Serial: {}) at {}:{}",
                dev.make, dev.model, dev.serial, dev.ip, dev.port
            );
            self.known_devices.insert(id, dev.clone());
            dev
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::path::PathBuf;

    /// SERIAL "0" IS EVERY 34401A. Three of them behind one gateway are three
    /// devices, each keyed by its own resource — and walking the bus again
    /// finds each one back in its own record rather than relocating one.
    #[test]
    fn test_serial_zero_instruments_are_not_merged() {
        let mut scanner = Scanner {
            known_devices: HashMap::new(),
            storage_path: PathBuf::from("/tmp/test_storage_serial0.json"),
        };
        let idn = || ScpiInfo {
            make: "HEWLETT-PACKARD".to_string(),
            model: "34401A".to_string(),
            serial: "0".to_string(),
            firmware: "11-5-3".to_string(),
            raw_idn: "HEWLETT-PACKARD,34401A,0,11-5-3".to_string(),
            family: "Multimeter".to_string(),
        };
        let resources = [
            "TCPIP0::44.44.44.222::gpib7,2::INSTR",
            "TCPIP0::44.44.44.222::gpib7,4::INSTR",
            "TCPIP0::44.44.44.222::gpib7,5::INSTR",
        ];
        for pass in 0..2 {
            for r in resources {
                scanner.reconcile_or_insert_device(idn(), "44.44.44.222", 1024, r, "", 100 + pass);
            }
        }
        assert_eq!(scanner.known_devices.len(), 3, "{:?}", scanner.known_devices.keys().collect::<Vec<_>>());
        assert!(scanner.known_devices.contains_key("34401a-tcpip0-44-44-44-222-gpib7-4-instr"));
        assert!(!serial_is_usable("0") && !serial_is_usable(" N/A ") && serial_is_usable("MY42000785"));
    }

    #[test]
    fn test_reconcile_relocated_device() {
        let mut scanner = Scanner {
            known_devices: HashMap::new(),
            storage_path: PathBuf::from("/tmp/test_storage.json"),
        };
        // Seed historical device with old IP
        let dev = DiscoveredDevice {
            id: "n9340b-cn09004321".to_string(),
            ip: "192.168.1.188".to_string(),
            port: 111,
            protocol: "visa".to_string(),
            family: "Spectrum".to_string(),
            make: "Agilent".to_string(),
            model: "N9340B".to_string(),
            serial: "CN09004321".to_string(),
            firmware: "A.02.05".to_string(),
            raw_idn: "Agilent,N9340B,CN09004321,A.02.05".to_string(),
            resource: "TCPIP0::192.168.1.188::INSTR".to_string(),
            status: "offline".to_string(),
            is_online: false,
            first_seen: 100,
            last_seen: 100,
            ..Default::default()
        };
        scanner.known_devices.insert(dev.id.clone(), dev);

        // Simulate discovery of this device on a new IP (e.g. 44.44.44.66)
        let scpi = ScpiInfo {
            make: "Agilent".to_string(),
            model: "N9340B".to_string(),
            serial: "CN09004321".to_string(),
            firmware: "A.02.05".to_string(),
            raw_idn: "Agilent,N9340B,CN09004321,A.02.05".to_string(),
            family: "Spectrum".to_string(),
        };
        let updated = scanner.reconcile_or_insert_device(
            scpi,
            "44.44.44.66",
            111,
            "TCPIP0::44.44.44.66::INSTR",
            "",
            200,
        );

        assert_eq!(updated.ip, "44.44.44.66");
        assert_eq!(updated.resource, "TCPIP0::44.44.44.66::INSTR");
        assert!(updated.is_online);
        assert_eq!(updated.status, "identified");
        assert_eq!(updated.last_seen, 200);
        // Ensure known_devices was updated in place
        assert_eq!(scanner.known_devices.len(), 1);
        let in_map = scanner.known_devices.get("n9340b-cn09004321").unwrap();
        assert_eq!(in_map.ip, "44.44.44.66");
        assert!(in_map.is_online);
    }
}
