// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The serial wire: every USB connection and every real serial port on this
//! machine, read out of sysfs.
//!
//! THE ONE LISTENER THAT IS NOT ON THE NETWORK. PTP, SAP and mDNS are heard off
//! the LAN; this is heard off the machine's own bus. It is still discovery in
//! the engine's sense — a thing appears, it is recorded, the plugin that serves
//! it (Plugin-SERIAL_COM) is raised, and when the last one is unplugged the
//! plugin has nothing left to serve.
//!
//! SYSFS AND NOTHING ELSE. `/sys` is the host's inside a container, so the
//! engine sees every port and every USB device without a single `devices:` entry
//! or a `/dev` mount. And it NEVER OPENS A PORT: opening a tty raises DTR, and
//! DTR is the reset line of every Arduino-shaped thing on a bench. Looking is
//! free; touching is the plugin's job, and only when asked.
//!
//! UNPLUGGED IS GONE. There is no TTL here: the kernel removes the sysfs node the
//! moment the cable comes out, so the next scan's absence is proof, not silence.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::Duration;

/// The plugin token — bus spelling, compose service and launcher key alike.
/// PLUGIN.SERIAL_COM publishes it as its service's `audio.apk.launcher` label;
/// `the_launcher_key_is_the_plugins_own_label` reads that label and fails when
/// the two part (a const, because statics and `match` arms name it).
pub const SERVICE: &str = "serial_com";

/// One interface of a USB device — where the drivers actually bind.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UsbInterface {
    /// sysfs name, e.g. `1-2:1.0`.
    pub id: String,
    pub number: u8,
    pub class_code: String,
    /// `bInterfaceSubClass` — what tells MIDI streaming (01.03) from the rest
    /// of Audio, or USBTMC (fe.03) from the rest of Application-Specific.
    #[serde(default)]
    pub subclass_code: String,
    pub class_name: String,
    /// The kernel driver bound to it, if any (`ftdi_sio`, `cdc_acm`, `usbhid`…).
    pub driver: Option<String>,
}

/// One USB device, hubs (and the root hubs that are the buses) included.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UsbDevice {
    /// The IDENTITY: `vid:pid:serial` when the device has a serial number,
    /// otherwise `vid:pid@port` — the physical socket is all there is to go by.
    pub key: String,
    /// sysfs name — the physical connection: `1-2.4` is bus 1, port 2, port 4.
    pub sysfs_id: String,
    pub bus: u32,
    pub devnum: u32,
    /// The port chain on the bus (`2.4`); empty for a root hub.
    pub port_path: String,
    pub vendor_id: String,
    pub product_id: String,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub serial: Option<String>,
    /// Negotiated speed in Mbit/s (1.5, 12, 480, 5000, 10000…).
    pub speed_mbps: Option<f64>,
    pub usb_version: Option<String>,
    pub class_code: String,
    /// The device class, or — when the device defers to its interfaces (00) —
    /// the distinct interface classes joined.
    pub class_name: String,
    pub is_hub: bool,
    pub is_root_hub: bool,
    pub max_power: Option<String>,
    pub interfaces: Vec<UsbInterface>,
    /// Serial ports this device provides (`ttyUSB0`, `ttyACM1`).
    pub tty_ports: Vec<String>,
}

/// One serial port the kernel has a real device behind.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SerialPort {
    /// `ttyUSB0`, `ttyACM0`, `ttyS0`, `ttyAMA0`…
    pub name: String,
    pub dev_path: String,
    /// usb-serial | usb-cdc-acm | onboard-uart | pci-uart | platform-uart | other
    pub kind: String,
    pub driver: Option<String>,
    /// The 8250 UART type number for onboard ports (4 = 16550A), else None.
    pub uart_type: Option<u32>,
    /// sysfs id of the USB device behind it, when there is one.
    pub usb_sysfs_id: Option<String>,
    pub usb_key: Option<String>,
    pub usb_interface: Option<String>,
    pub vendor_id: Option<String>,
    pub product_id: Option<String>,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub serial: Option<String>,
    /// `/dev/serial/by-id/…` — the stable name — when the engine can see /dev.
    pub by_id: Option<String>,
    pub by_path: Option<String>,
    /// Canonical sysfs path of the port's device.
    pub sysfs_path: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SerialScan {
    pub ports: Vec<SerialPort>,
    pub usb: Vec<UsbDevice>,
}

/// Where to look. Both are roots so a test can build a fake tree.
pub struct Roots {
    pub sys: PathBuf,
    pub dev: PathBuf,
}

impl Default for Roots {
    fn default() -> Self {
        Self {
            sys: PathBuf::from(std::env::var("APK_SYSFS_ROOT").unwrap_or_else(|_| "/sys".to_string())),
            dev: PathBuf::from(std::env::var("APK_DEV_ROOT").unwrap_or_else(|_| "/dev".to_string())),
        }
    }
}

fn read_trim(p: &Path) -> Option<String> {
    fs::read_to_string(p)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn link_name(p: &Path) -> Option<String> {
    fs::read_link(p)
        .ok()
        .and_then(|t| t.file_name().map(|n| n.to_string_lossy().to_string()))
}

pub fn usb_class_name(code: &str) -> &'static str {
    match code.to_ascii_lowercase().as_str() {
        "00" => "per-interface",
        "01" => "Audio",
        "02" => "CDC Communications",
        "03" => "HID",
        "05" => "Physical",
        "06" => "Imaging",
        "07" => "Printer",
        "08" => "Mass Storage",
        "09" => "Hub",
        "0a" => "CDC Data",
        "0b" => "Smart Card",
        "0d" => "Content Security",
        "0e" => "Video",
        "0f" => "Healthcare",
        "10" => "Audio/Video",
        "11" => "Billboard",
        "12" => "USB-C Bridge",
        "dc" => "Diagnostic",
        "e0" => "Wireless (Bluetooth)",
        "ef" => "Miscellaneous",
        "fe" => "Application-Specific",
        "ff" => "Vendor-Specific",
        _ => "Unknown",
    }
}

/// `vid:pid:serial`, or `vid:pid@port` without a serial. Identity is the
/// serial number, never where it happens to be plugged — unless there is none.
fn usb_key(vid: &str, pid: &str, serial: Option<&str>, sysfs_id: &str) -> String {
    match serial {
        Some(s) => format!("{vid}:{pid}:{s}"),
        None => format!("{vid}:{pid}@{sysfs_id}"),
    }
}

fn read_usb_device(dir: &Path) -> Option<UsbDevice> {
    let sysfs_id = dir.file_name()?.to_string_lossy().to_string();
    let vendor_id = read_trim(&dir.join("idVendor"))?;
    let product_id = read_trim(&dir.join("idProduct")).unwrap_or_default();
    let serial = read_trim(&dir.join("serial"));
    let class_code = read_trim(&dir.join("bDeviceClass")).unwrap_or_else(|| "00".to_string());
    let is_root_hub = sysfs_id.starts_with("usb");
    let bus = read_trim(&dir.join("busnum")).and_then(|s| s.parse().ok()).unwrap_or(0);
    let port_path = if is_root_hub {
        String::new()
    } else {
        sysfs_id.split_once('-').map(|(_, p)| p.to_string()).unwrap_or_default()
    };

    let mut interfaces = Vec::new();
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            // An interface is `<device>:<config>.<n>`.
            if !name.starts_with(&format!("{sysfs_id}:")) {
                continue;
            }
            let p = e.path();
            let code = read_trim(&p.join("bInterfaceClass")).unwrap_or_default();
            interfaces.push(UsbInterface {
                number: read_trim(&p.join("bInterfaceNumber"))
                    .and_then(|s| u8::from_str_radix(&s, 16).ok())
                    .unwrap_or(0),
                class_name: usb_class_name(&code).to_string(),
                subclass_code: read_trim(&p.join("bInterfaceSubClass")).unwrap_or_default(),
                class_code: code,
                driver: link_name(&p.join("driver")),
                id: name,
            });
        }
    }
    interfaces.sort_by(|a, b| a.id.cmp(&b.id));

    let class_name = if class_code == "00" || class_code == "ef" {
        let mut names: Vec<&str> = Vec::new();
        for i in &interfaces {
            if !names.contains(&i.class_name.as_str()) {
                names.push(&i.class_name);
            }
        }
        if names.is_empty() {
            usb_class_name(&class_code).to_string()
        } else {
            names.join(" + ")
        }
    } else {
        usb_class_name(&class_code).to_string()
    };

    Some(UsbDevice {
        key: usb_key(&vendor_id, &product_id, serial.as_deref(), &sysfs_id),
        bus,
        devnum: read_trim(&dir.join("devnum")).and_then(|s| s.parse().ok()).unwrap_or(0),
        port_path,
        manufacturer: read_trim(&dir.join("manufacturer")),
        product: read_trim(&dir.join("product")),
        serial,
        speed_mbps: read_trim(&dir.join("speed")).and_then(|s| s.parse().ok()),
        usb_version: read_trim(&dir.join("version")),
        is_hub: class_code == "09",
        class_name,
        class_code,
        is_root_hub,
        max_power: read_trim(&dir.join("bMaxPower")),
        interfaces,
        tty_ports: Vec::new(),
        vendor_id,
        product_id,
        sysfs_id,
    })
}

/// Every name in `dir` that is a symlink resolving to `/dev/<tty>`.
fn dev_alias(dir: &Path, tty: &str) -> Option<String> {
    let rd = fs::read_dir(dir).ok()?;
    for e in rd.flatten() {
        if let Ok(target) = fs::read_link(e.path()) {
            if target.file_name().map(|n| n == tty).unwrap_or(false) {
                return Some(e.path().to_string_lossy().to_string());
            }
        }
    }
    None
}

fn read_serial_port(tty_dir: &Path, roots: &Roots) -> Option<SerialPort> {
    let name = tty_dir.file_name()?.to_string_lossy().to_string();
    // No `device` link: a virtual terminal, a pty, the console — not a port.
    let device = fs::canonicalize(tty_dir.join("device")).ok()?;
    let uart_type = read_trim(&tty_dir.join("type")).and_then(|s| s.parse::<u32>().ok());
    // THE 8250 DRIVER RESERVES SLOTS. ttyS1…ttyS31 exist on every PC whether or
    // not a UART is behind them; type 0 (PORT_UNKNOWN) is the kernel saying the
    // slot is empty. Listing them would be 31 ports nobody can talk to.
    if name.starts_with("ttyS") && uart_type == Some(0) {
        return None;
    }

    // The USB device is the nearest ancestor with an idVendor; the interface
    // is the nearest one named `x-y:c.i`.
    let mut usb_dir = None;
    let mut iface = None;
    let mut cur = Some(device.as_path());
    while let Some(p) = cur {
        if p.join("idVendor").is_file() {
            usb_dir = Some(p.to_path_buf());
            break;
        }
        if iface.is_none() && p.join("bInterfaceNumber").is_file() {
            iface = p.file_name().map(|n| n.to_string_lossy().to_string());
        }
        cur = p.parent();
    }

    // The serial core puts `port` and `ctrl` shims between an 8250 tty and its
    // real driver; the name worth showing is the first ancestor's that is not.
    let mut driver = None;
    let mut cur = Some(device.as_path());
    while let Some(p) = cur {
        if let Some(d) = link_name(&p.join("driver")).filter(|d| d != "port" && d != "ctrl") {
            driver = Some(d);
            break;
        }
        cur = p.parent();
    }
    let device_str = device.to_string_lossy().to_string();
    let kind = if usb_dir.is_some() {
        if name.starts_with("ttyACM") { "usb-cdc-acm" } else { "usb-serial" }
    } else if device_str.contains("/pnp") || device_str.contains("serial8250") {
        "onboard-uart"
    } else if device_str.contains("/pci") {
        "pci-uart"
    } else if device_str.contains("/platform/") {
        "platform-uart"
    } else {
        "other"
    };

    let mut port = SerialPort {
        dev_path: format!("/dev/{name}"),
        kind: kind.to_string(),
        driver,
        uart_type: if usb_dir.is_none() { uart_type } else { None },
        usb_interface: iface,
        by_id: dev_alias(&roots.dev.join("serial/by-id"), &name),
        by_path: dev_alias(&roots.dev.join("serial/by-path"), &name),
        sysfs_path: device_str,
        name,
        ..Default::default()
    };
    if let Some(u) = usb_dir {
        let vid = read_trim(&u.join("idVendor")).unwrap_or_default();
        let pid = read_trim(&u.join("idProduct")).unwrap_or_default();
        let serial = read_trim(&u.join("serial"));
        let sysfs_id = u.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        port.usb_key = Some(usb_key(&vid, &pid, serial.as_deref(), &sysfs_id));
        port.usb_sysfs_id = Some(sysfs_id);
        port.vendor_id = Some(vid);
        port.product_id = Some(pid);
        port.manufacturer = read_trim(&u.join("manufacturer"));
        port.product = read_trim(&u.join("product"));
        port.serial = serial;
    }
    Some(port)
}

/// One full reading of the machine: every USB device and every real port.
pub fn scan(roots: &Roots) -> SerialScan {
    let mut usb: Vec<UsbDevice> = fs::read_dir(roots.sys.join("bus/usb/devices"))
        .map(|rd| {
            rd.flatten()
                // Interfaces live here too (`1-2:1.0`); devices have no colon.
                .filter(|e| !e.file_name().to_string_lossy().contains(':'))
                .filter_map(|e| fs::canonicalize(e.path()).ok())
                .filter_map(|p| read_usb_device(&p))
                .collect()
        })
        .unwrap_or_default();

    let mut ports: Vec<SerialPort> = fs::read_dir(roots.sys.join("class/tty"))
        .map(|rd| rd.flatten().filter_map(|e| read_serial_port(&e.path(), roots)).collect())
        .unwrap_or_default();
    ports.sort_by(|a, b| natural_key(&a.name).cmp(&natural_key(&b.name)));

    for p in &ports {
        if let Some(id) = &p.usb_sysfs_id {
            if let Some(d) = usb.iter_mut().find(|d| &d.sysfs_id == id) {
                d.tty_ports.push(p.name.clone());
            }
        }
    }
    usb.sort_by_key(usb_order);
    SerialScan { ports, usb }
}

/// Bus by bus, root hub first, then ports numerically: `1-6` before `1-11`,
/// and a hub's children straight after it.
pub fn usb_order(d: &UsbDevice) -> (u32, bool, Vec<u32>) {
    let chain = d.port_path.split('.').filter_map(|n| n.parse().ok()).collect();
    (d.bus, !d.is_root_hub, chain)
}

/// `ttyUSB10` after `ttyUSB9`.
pub fn natural_key(name: &str) -> (String, u64) {
    let split = name.find(|c: char| c.is_ascii_digit()).unwrap_or(name.len());
    (name[..split].to_string(), name[split..].parse().unwrap_or(0))
}

/// Read the machine every `interval` and hand each scan to the engine. The
/// state decides what changed; a scan that changed nothing costs one compare.
pub fn start_watching<T: Send + 'static>(tx: Sender<T>, wrap: fn(SerialScan) -> T, interval: Duration) {
    std::thread::Builder::new()
        .name("serial-watch".to_string())
        .spawn(move || {
            let roots = Roots::default();
            println!(
                "🔌 [SERIAL] watching {} for USB devices and serial ports every {}s",
                roots.sys.display(),
                interval.as_secs()
            );
            loop {
                if tx.send(wrap(scan(&roots))).is_err() {
                    break;
                }
                std::thread::sleep(interval);
            }
        })
        .expect("spawn serial watcher");
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_launcher_key_is_the_plugins_own_label() {
        let compose = include_str!("../../members/PLUGIN.SERIAL_COM/../Docker/docker-compose.yml");
        let label = compose
            .lines()
            .find_map(|l| l.trim().strip_prefix("audio.apk.launcher:"))
            .map(|v| v.trim().trim_matches('"').to_string())
            .expect("PLUGIN.SERIAL_COM's compose names an audio.apk.launcher label");
        assert_eq!(label, SERVICE);
    }

    use super::*;
    use std::os::unix::fs::symlink;

    fn w(p: &Path, s: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, s).unwrap();
    }

    /// A fake /sys: one root hub, one FTDI adapter on port 2, one onboard
    /// 16550A, and one empty 8250 slot.
    fn fake_tree() -> (PathBuf, Roots) {
        let base = std::env::temp_dir().join(format!(
            "apk-serial-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&base);
        let sys = base.join("sys");
        let dev = base.join("dev");
        let pci = sys.join("devices/pci0000:00/0000:00:14.0");

        let root = pci.join("usb1");
        w(&root.join("idVendor"), "1d6b\n");
        w(&root.join("idProduct"), "0002\n");
        w(&root.join("bDeviceClass"), "09\n");
        w(&root.join("busnum"), "1\n");
        w(&root.join("devnum"), "1\n");
        w(&root.join("speed"), "480\n");

        let ftdi = root.join("1-2");
        w(&ftdi.join("idVendor"), "0403\n");
        w(&ftdi.join("idProduct"), "6001\n");
        w(&ftdi.join("bDeviceClass"), "00\n");
        w(&ftdi.join("busnum"), "1\n");
        w(&ftdi.join("devnum"), "5\n");
        w(&ftdi.join("speed"), "12\n");
        w(&ftdi.join("manufacturer"), "FTDI\n");
        w(&ftdi.join("product"), "FT232R USB UART\n");
        w(&ftdi.join("serial"), "A10KXYZ\n");
        let iface = ftdi.join("1-2:1.0");
        w(&iface.join("bInterfaceClass"), "ff\n");
        w(&iface.join("bInterfaceNumber"), "00\n");
        let usbport = iface.join("ttyUSB0");
        fs::create_dir_all(&usbport).unwrap();
        let drv = sys.join("bus/usb-serial/drivers/ftdi_sio");
        fs::create_dir_all(&drv).unwrap();
        symlink(&drv, usbport.join("driver")).unwrap();

        let pnp = sys.join("devices/pnp0/00:01/00:01:0/00:01:0.0");
        fs::create_dir_all(&pnp).unwrap();
        let slot = sys.join("devices/platform/serial8250/serial8250:0/serial8250:0.1");
        fs::create_dir_all(&slot).unwrap();

        let usbdevs = sys.join("bus/usb/devices");
        fs::create_dir_all(&usbdevs).unwrap();
        symlink(&root, usbdevs.join("usb1")).unwrap();
        symlink(&ftdi, usbdevs.join("1-2")).unwrap();
        symlink(&iface, usbdevs.join("1-2:1.0")).unwrap();

        let class = sys.join("class/tty");
        for (name, target, ty) in [("ttyUSB0", &usbport, None), ("ttyS0", &pnp, Some("4")), ("ttyS1", &slot, Some("0"))] {
            let d = class.join(name);
            fs::create_dir_all(&d).unwrap();
            symlink(target, d.join("device")).unwrap();
            if let Some(t) = ty {
                w(&d.join("type"), t);
            }
        }
        // A virtual console: no device link.
        fs::create_dir_all(class.join("tty0")).unwrap();

        let byid = dev.join("serial/by-id");
        fs::create_dir_all(&byid).unwrap();
        symlink("../../ttyUSB0", byid.join("usb-FTDI_FT232R_USB_UART_A10KXYZ-if00-port0")).unwrap();

        (base, Roots { sys, dev })
    }

    #[test]
    fn test_scan_finds_real_ports_and_every_usb_device() {
        let (base, roots) = fake_tree();
        let s = scan(&roots);

        let names: Vec<&str> = s.ports.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["ttyS0", "ttyUSB0"], "empty 8250 slot and the VT are not ports");

        let usb0 = s.ports.iter().find(|p| p.name == "ttyUSB0").unwrap();
        assert_eq!(usb0.kind, "usb-serial");
        assert_eq!(usb0.driver.as_deref(), Some("ftdi_sio"));
        assert_eq!(usb0.vendor_id.as_deref(), Some("0403"));
        assert_eq!(usb0.serial.as_deref(), Some("A10KXYZ"));
        assert_eq!(usb0.usb_interface.as_deref(), Some("1-2:1.0"));
        assert!(usb0.by_id.as_deref().unwrap().ends_with("usb-FTDI_FT232R_USB_UART_A10KXYZ-if00-port0"));

        let s0 = s.ports.iter().find(|p| p.name == "ttyS0").unwrap();
        assert_eq!(s0.kind, "onboard-uart");
        assert_eq!(s0.uart_type, Some(4));

        assert_eq!(s.usb.len(), 2);
        assert!(s.usb[0].is_root_hub && s.usb[0].is_hub);
        let ftdi = &s.usb[1];
        assert_eq!(ftdi.key, "0403:6001:A10KXYZ", "identity is the serial number");
        assert_eq!(ftdi.port_path, "2");
        assert_eq!(ftdi.class_name, "Vendor-Specific", "class 00 reads its interfaces");
        assert_eq!(ftdi.tty_ports, vec!["ttyUSB0"]);
        assert_eq!(ftdi.speed_mbps, Some(12.0));

        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn test_usb_key_falls_back_to_the_socket_without_a_serial() {
        assert_eq!(usb_key("046d", "c52b", None, "1-11"), "046d:c52b@1-11");
    }

    #[test]
    fn test_natural_order() {
        let mut v = vec!["ttyUSB10", "ttyUSB9", "ttyACM0"];
        v.sort_by_key(|n| natural_key(n));
        assert_eq!(v, vec!["ttyACM0", "ttyUSB9", "ttyUSB10"]);
    }
}
