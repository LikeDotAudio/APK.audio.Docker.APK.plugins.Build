// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The serial/USB wire: this machine's ports and USB bus, read out of sysfs.

use serde::{Deserialize, Serialize};

use crate::serial::{self, SerialPort, SerialScan, UsbDevice};
use crate::state::{iso_now, now_secs, DeathRecord, DiscoveryState};

/// A serial port as the engine has held it: the sysfs reading plus when.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SerialPortEntry {
    #[serde(flatten)]
    pub port: SerialPort,
    pub first_seen: u64,
    pub last_seen: u64,
}

/// A USB device as the engine has held it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsbDeviceEntry {
    #[serde(flatten)]
    pub device: UsbDevice,
    pub first_seen: u64,
    pub last_seen: u64,
}

/// What one serial scan changed. Plugs are news; the unplugged come back as
/// death records the caller erases from the bus.
#[derive(Debug, Default)]
pub struct SerialChanges {
    pub plugged_ports: Vec<SerialPort>,
    pub plugged_usb: Vec<UsbDevice>,
    pub deaths: Vec<DeathRecord>,
}

impl SerialChanges {
    pub fn is_empty(&self) -> bool {
        self.plugged_ports.is_empty() && self.plugged_usb.is_empty() && self.deaths.is_empty()
    }
}

/// `ttyUSB0 — FTDI FT232R USB UART (SN A10KXYZ)`.
pub fn serial_label(p: &SerialPort) -> String {
    let what = [p.manufacturer.as_deref(), p.product.as_deref()]
        .iter()
        .flatten()
        .copied()
        .collect::<Vec<_>>()
        .join(" ");
    let mut label = p.dev_path.clone();
    if !what.is_empty() {
        label.push_str(&format!(" — {what}"));
    } else {
        label.push_str(&format!(" — {}", p.kind));
    }
    if let Some(sn) = &p.serial {
        label.push_str(&format!(" (SN {sn})"));
    }
    label
}

/// A USB device's human name, or its class when it has none.
pub fn usb_label(d: &UsbDevice) -> String {
    match (&d.manufacturer, &d.product) {
        (Some(m), Some(p)) if p.starts_with(m.as_str()) => p.clone(),
        (Some(m), Some(p)) => format!("{m} {p}"),
        (None, Some(p)) => p.clone(),
        (Some(m), None) => format!("{m} {}", d.class_name),
        (None, None) => d.class_name.clone(),
    }
}

/// A key as one topic segment: `/`, `+`, `#` and spaces are the bus's.
pub fn topic_segment(key: &str) -> String {
    key.chars().map(|c| if matches!(c, '/' | '+' | '#' | ' ') { '_' } else { c }).collect()
}

/// The identity of a PORT: the name and what is behind it. A different
/// adapter that takes over `ttyUSB0` is a different port.
pub fn serial_port_key(p: &SerialPort) -> String {
    format!("{}|{}", p.name, p.usb_key.as_deref().unwrap_or(&p.sysfs_path))
}

impl DiscoveryState {
    /// Fold one sysfs reading in. What is new is plugged; what is missing was
    /// UNPLUGGED — the kernel removed its node, so absence is proof and there
    /// is no TTL to wait out. The unplugged go to the graveyard like any death.
    pub fn record_serial(&mut self, scan: SerialScan) -> SerialChanges {
        self.record_serial_at(scan, now_secs())
    }

    pub fn record_serial_at(&mut self, scan: SerialScan, now: u64) -> SerialChanges {
        let mut changes = SerialChanges::default();
        let first_scan = self.serial_scans == 0;
        self.serial_scans += 1;
        self.serial_last_scan = Some(now);

        let mut seen_ports = std::collections::BTreeSet::new();
        for port in scan.ports {
            let key = serial_port_key(&port);
            seen_ports.insert(key.clone());
            match self.serial_ports.get_mut(&key) {
                Some(e) => {
                    e.port = port;
                    e.last_seen = now;
                }
                None => {
                    changes.plugged_ports.push(port.clone());
                    self.serial_ports.insert(key, SerialPortEntry { port, first_seen: now, last_seen: now });
                }
            }
        }
        let mut seen_usb = std::collections::BTreeSet::new();
        for dev in scan.usb {
            let key = dev.key.clone();
            seen_usb.insert(key.clone());
            match self.usb_devices.get_mut(&key) {
                Some(e) => {
                    e.device = dev;
                    e.last_seen = now;
                }
                None => {
                    changes.plugged_usb.push(dev.clone());
                    self.usb_devices.insert(key, UsbDeviceEntry { device: dev, first_seen: now, last_seen: now });
                }
            }
        }

        let gone_ports: Vec<String> = self.serial_ports.keys().filter(|k| !seen_ports.contains(*k)).cloned().collect();
        let gone_usb: Vec<String> = self.usb_devices.keys().filter(|k| !seen_usb.contains(*k)).cloned().collect();
        let ports_left = !self.serial_ports.is_empty() && gone_ports.len() < self.serial_ports.len();
        let iso = iso_now();
        for key in gone_ports {
            let e = self.serial_ports.remove(&key).unwrap();
            changes.deaths.push(DeathRecord {
                id: key.clone(),
                kind: "serial".to_string(),
                protocol: serial::SERVICE.to_string(),
                label: serial_label(&e.port),
                ip: "—".to_string(),
                first_seen: e.first_seen,
                last_seen: e.last_seen,
                died_at: now,
                iso_died: iso.clone(),
                silent_secs: 0,
                reason: "unplugged — its node left sysfs".to_string(),
                // Nothing retained to erase: the engine says no presence for
                // ports or USB devices (coordinator/serial.rs).
                topics: Vec::new(),
                orphaned_service: if ports_left { None } else { Some(serial::SERVICE.to_string()) },
            });
        }
        for key in gone_usb {
            let e = self.usb_devices.remove(&key).unwrap();
            let d = &e.device;
            changes.deaths.push(DeathRecord {
                id: key.clone(),
                kind: "usb".to_string(),
                protocol: "usb".to_string(),
                label: format!("{} (USB {}:{} at {})", usb_label(d), d.vendor_id, d.product_id, d.sysfs_id),
                ip: "—".to_string(),
                first_seen: e.first_seen,
                last_seen: e.last_seen,
                died_at: now,
                iso_died: iso.clone(),
                silent_secs: 0,
                reason: "unplugged — its node left sysfs".to_string(),
                // Nothing retained to erase: the engine says no presence for
                // ports or USB devices (coordinator/serial.rs).
                topics: Vec::new(),
                orphaned_service: None,
            });
        }

        // THE FIRST SCAN IS AN INVENTORY, NOT A HOTPLUG STORM: one line for
        // what was already there, then one line per plug or unplug.
        if first_scan {
            let summary = format!(
                "Serial inventory: {} port(s) [{}], {} USB device(s)",
                self.serial_ports.len(),
                self.serial_ports.values().map(|e| e.port.name.as_str()).collect::<Vec<_>>().join(", "),
                self.usb_devices.values().filter(|e| !e.device.is_root_hub).count()
            );
            self.add_event("serial", serial::SERVICE, &summary, serde_json::json!({"action": "inventory"}));
        } else {
            for p in &changes.plugged_ports {
                self.add_event(
                    "serial",
                    serial::SERVICE,
                    &format!("Serial port appeared: {}", serial_label(p)),
                    serde_json::json!({"action": "plugged", "port": p.name, "by_id": p.by_id}),
                );
            }
            for d in &changes.plugged_usb {
                self.add_event(
                    "serial",
                    "usb",
                    &format!("USB plugged in: {} ({}:{} at {})", usb_label(d), d.vendor_id, d.product_id, d.sysfs_id),
                    serde_json::json!({"action": "plugged", "usb": d.key}),
                );
            }
        }
        for rec in &changes.deaths {
            self.deaths_total += 1;
            self.add_event(
                "death",
                &rec.protocol,
                &format!("UNPLUGGED: {}", rec.label),
                serde_json::json!({"action": "death", "kind": rec.kind, "id": rec.id,
                                   "orphaned_service": rec.orphaned_service}),
            );
            self.deaths.insert(0, rec.clone());
        }
        if self.deaths.len() > 50 {
            self.deaths.truncate(50);
        }
        changes
    }

    /// The Serial tab: ports in name order, USB devices bus by bus with the
    /// root hub first — the order the cables are plugged in, not the order seen.
    pub fn serial_json(&self) -> serde_json::Value {
        let mut ports: Vec<&SerialPortEntry> = self.serial_ports.values().collect();
        ports.sort_by_key(|e| serial::natural_key(&e.port.name));
        let mut usb: Vec<&UsbDeviceEntry> = self.usb_devices.values().collect();
        usb.sort_by_key(|e| serial::usb_order(&e.device));
        serde_json::json!({
            "scans": self.serial_scans,
            "last_scan": self.serial_last_scan,
            "ports": ports,
            "usb": usb,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usb_port(name: &str, serial: &str) -> SerialPort {
        SerialPort {
            name: name.to_string(),
            dev_path: format!("/dev/{name}"),
            kind: "usb-serial".to_string(),
            usb_key: Some(format!("0403:6001:{serial}")),
            usb_sysfs_id: Some("1-2".to_string()),
            manufacturer: Some("FTDI".to_string()),
            product: Some("FT232R USB UART".to_string()),
            serial: Some(serial.to_string()),
            ..Default::default()
        }
    }

    #[test]
    fn test_serial_plug_and_unplug() {
        let mut st = DiscoveryState::new(8120, "127.0.0.1".into(), 1883, 30, 300, 120, "x".into());
        let dev = UsbDevice { key: "0403:6001:A1".into(), sysfs_id: "1-2".into(), vendor_id: "0403".into(), product_id: "6001".into(), ..Default::default() };

        // First scan: an inventory, not a plug event per port.
        let c = st.record_serial_at(SerialScan { ports: vec![usb_port("ttyUSB0", "A1")], usb: vec![dev.clone()] }, 100);
        assert_eq!(c.plugged_ports.len(), 1);
        assert!(st.events[0].summary.starts_with("Serial inventory: 1 port(s) [ttyUSB0]"));

        // The same reading again changes nothing.
        let c = st.record_serial_at(SerialScan { ports: vec![usb_port("ttyUSB0", "A1")], usb: vec![dev.clone()] }, 102);
        assert!(c.is_empty());
        assert_eq!(st.serial_ports.values().next().unwrap().first_seen, 100);

        // A DIFFERENT adapter on ttyUSB0 is a different port: one death, one plug.
        let c = st.record_serial_at(SerialScan { ports: vec![usb_port("ttyUSB0", "B2")], usb: vec![dev.clone()] }, 104);
        assert_eq!(c.plugged_ports.len(), 1);
        assert_eq!(c.deaths.len(), 1);
        assert_eq!(c.deaths[0].orphaned_service, None, "a port is still there");

        // Everything unplugged: the last port orphans the plugin.
        let c = st.record_serial_at(SerialScan::default(), 106);
        assert_eq!(c.deaths.len(), 2);
        let port_death = c.deaths.iter().find(|d| d.kind == "serial").unwrap();
        assert_eq!(port_death.orphaned_service.as_deref(), Some("serial_com"));
        assert!(port_death.topics.is_empty(), "no presence document was ever written for it");
        assert!(st.serial_ports.is_empty() && st.usb_devices.is_empty());
        assert_eq!(st.deaths.len(), 3);
    }
}
