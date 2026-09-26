// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! Active network scanner and continuous circling discovery loop.
//!
//! Circling architecture:
//! Every 30 seconds (or configured interval):
//! 1. Verify previously discovered / known devices first (quick targeted probe).
//! 2. Every [`unknown_every`]-th pass only (and on "Sweep Network Now"): a full
//!    scan / sweep on unknown devices (ARP cache + raw ARP + subnet port probe).
//! 3. Broadcast discovery presence & protocol topics onto MQTT.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::net_utils::{is_ignored_ip, list_host_ips, normalize_mac, read_arp_macs};
use crate::DiscoveryMsg;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiscoveredDevice {
    pub id: String,
    pub ip: String,
    pub port: u16,
    pub protocol: String,
    pub family: String,
    pub make: String,
    pub model: String,
    pub serial: String,
    pub firmware: String,
    pub raw_idn: String,
    pub resource: String,
    pub status: String,
    pub is_online: bool,
    pub first_seen: u64,
    /// The last moment it was VERIFIED AS ITSELF at `ip` — see VERIFIED_TTL_SECS.
    pub last_seen: u64,
    /// The MAC the ARP table held for `ip` when it was last verified there.
    /// For an instrument behind a gateway this is the gateway's.
    #[serde(default)]
    pub mac: String,
    /// When `*IDN?` last confirmed who it is. A gateway's listener list says
    /// SOMETHING answers at that bus address, not what — see REIDENTIFY_SECS.
    #[serde(default)]
    pub identified_at: u64,
}

/// ── A FINDING IS BELIEVED FOR FIVE MINUTES, THEN IT IS HISTORY.
///
/// DHCP reshuffled this bench under a running engine: the 33210A moved .155 →
/// .152 and a Google Cast group took .155. Anything remembered — the cache on
/// disk, a record from the last sweep — is a HINT of where to look, never a
/// statement that the device is there. Past this many seconds since it last
/// answered AS ITSELF at that address, a record is not online and its address
/// is last-known, not current. The cache loaded at boot starts already past it.
pub const VERIFIED_TTL_SECS: u64 = 300;

/// How often a GPIB instrument behind a gateway is asked `*IDN?` again. The
/// listener list is cheap and asked every pass, but it only says the address
/// is occupied; the name has to be asked inside VERIFIED_TTL_SECS or a healthy
/// instrument would decay. Half the TTL keeps one missed answer survivable
/// while costing the bus one exchange per instrument every couple of minutes.
pub const REIDENTIFY_SECS: u64 = VERIFIED_TTL_SECS / 2;

impl DiscoveredDevice {
    /// Listed on its gateway's bus but has never answered `*IDN?`.
    pub fn is_unidentified(&self) -> bool {
        self.raw_idn.trim().is_empty() && self.make == UNIDENTIFIED
    }

    /// Online AND verified as itself inside VERIFIED_TTL_SECS.
    pub fn verified_now(&self, now: u64) -> bool {
        self.is_online && now.saturating_sub(self.last_seen) <= VERIFIED_TTL_SECS
    }
}

/// ── IS THE THING THAT ANSWERED THE INSTRUMENT WE REMEMBER?
///
/// A usable serial decides alone. Without one (every 34401A says `0`), it is
/// the same make and model AND — when both are known — the same MAC at that
/// address. "Something answered `*IDN?` there" is not an identity: that is
/// how a Dante box inherited a function generator's name.
pub fn identity_matches(dev: &DiscoveredDevice, idn: &ScpiInfo, mac_now: Option<&str>) -> bool {
    let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
    if serial_is_usable(&dev.serial) {
        return serial_is_usable(&idn.serial) && same(&dev.serial, &idn.serial);
    }
    if serial_is_usable(&idn.serial) {
        return false;
    }
    let mac_ok = match (normalize_mac(&dev.mac), mac_now.and_then(normalize_mac)) {
        (Some(a), Some(b)) => a == b,
        _ => true,
    };
    mac_ok && same(&dev.make, &idn.make) && same(&dev.model, &idn.model)
}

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
}

fn mark_offline(dev: &mut DiscoveredDevice, events: &mut Vec<ScannerEvent>, why: &str) {
    let was_online = dev.is_online;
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

#[derive(Debug, Clone)]
pub struct ScpiInfo {
    pub make: String,
    pub model: String,
    pub serial: String,
    pub firmware: String,
    pub raw_idn: String,
    pub family: String,
}

/// The make, model and family of a device found on a bus that has not said
/// what it is.
pub const UNIDENTIFIED: &str = "Unknown";

impl ScpiInfo {
    /// ── FOUND IS NOT THE SAME AS IDENTIFIED. The gateway's Find says
    /// something is listening at this bus address; `*IDN?` got no answer (a
    /// listen-only unit like the HP 3235, a frame's slot whose module speaks
    /// no 488.2, an instrument busy on its one bus). It was dropped with a log
    /// line, so a box the gateway could SEE was missing from every list. It is
    /// a device now, named Unknown, present while the gateway lists it, and
    /// asked again every GPIB_BUS_RESCAN_SECS; the first real answer replaces
    /// it (see reconcile_or_insert_device).
    pub fn unidentified() -> Self {
        ScpiInfo {
            make: UNIDENTIFIED.to_string(),
            model: UNIDENTIFIED.to_string(),
            serial: String::new(),
            firmware: String::new(),
            raw_idn: String::new(),
            family: UNIDENTIFIED.to_string(),
        }
    }

    fn is_unidentified(&self) -> bool {
        self.raw_idn.trim().is_empty() && self.make == UNIDENTIFIED
    }
}

#[derive(Debug, Clone)]
pub enum ScannerEvent {
    DeviceDiscovered(DiscoveredDevice),
    DeviceVerified(DiscoveredDevice),
    DeviceOffline(DiscoveredDevice),
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// ── WHAT KIND OF INSTRUMENT IT IS: THE SHARED KNOWLEDGE BASE FIRST.
///
/// `knownDevices.json` (via `apkaudio_visa::known_devices`) is the table the
/// VISA hunter reads, so the engine and the hunter agree: the 4263A is `LCR`
/// and the 54641D `Oscilloscope`, where the heuristic below called both
/// "Instrument". The heuristic answers only for a model the table lacks.
pub fn device_family(model: &str, make: &str) -> String {
    let model = model.trim();
    for key in [model.to_string(), model.to_ascii_uppercase()] {
        let (kind, _) = apkaudio_visa::known_devices::get_device_info(&key);
        if kind != "Unknown Instrument" && !kind.trim().is_empty() {
            return kind;
        }
    }
    infer_family(model, make)
}

fn infer_family(model: &str, _make: &str) -> String {
    let m = model.to_uppercase();
    if m.contains("33210")
        || m.contains("33220")
        || m.contains("33250")
        || m.contains("33500")
        || m.contains("AFG")
        || m.contains("DG")
        || m.contains("FGEN")
        || m.contains("AWG")
    {
        "Generator".to_string()
    } else if m.contains("DSO")
        || m.contains("MSO")
        || m.contains("SDS")
        || m.contains("TBS")
        || m.contains("TDS")
        || m.contains("SCOPE")
    {
        "Scope".to_string()
    } else if m.contains("34401")
        || m.contains("34461")
        || m.contains("DMM")
        || m.contains("2000")
        || m.contains("DM")
    {
        "Multimeter".to_string()
    } else if m.contains("E5810") || m.contains("GATEWAY") || m.contains("GPIB") {
        "Gateway".to_string()
    } else if m.contains("E3631")
        || m.contains("POWER")
        || m.contains("SPD")
        || m.contains("DP8")
        || m.contains("PSU")
    {
        "PowerSupply".to_string()
    } else if m.contains("N9340")
        || m.contains("SPECTRUM")
        || m.contains("RSA")
        || m.contains("FSH")
        || m.contains("N90")
    {
        "Spectrum".to_string()
    } else {
        "Instrument".to_string()
    }
}

/// Is this `*IDN?` serial field one instrument's own? `0`, `none` and `n/a`
/// are what a model with no serial number says — every unit alike.
pub fn serial_is_usable(serial: &str) -> bool {
    let s = serial.trim();
    !s.is_empty() && s != "0" && !s.eq_ignore_ascii_case("none") && !s.eq_ignore_ascii_case("n/a")
}

/// A VISA resource as an id segment: `TCPIP0::44.44.44.222::gpib7,4::INSTR`
/// → `tcpip0-44-44-44-222-gpib7-4-instr`.
fn resource_slug(resource: &str) -> String {
    let mut out = String::new();
    for c in resource.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

fn resolve_storage_path() -> PathBuf {
    let candidates = [
        "/var/lib/apkaudio/discovered_devices.json",
        "/storage/discovered_devices.json",
        "/tmp/discovered_devices.json",
    ];
    for c in candidates {
        let p = Path::new(c);
        if let Some(parent) = p.parent() {
            if parent.exists() {
                return p.to_path_buf();
            }
        }
    }
    PathBuf::from("/tmp/discovered_devices.json")
}

pub struct Scanner {
    pub known_devices: HashMap<String, DiscoveredDevice>,
    storage_path: PathBuf,
}

impl Scanner {
    pub fn new() -> Self {
        let storage_path = resolve_storage_path();
        let mut scanner = Self {
            known_devices: HashMap::new(),
            storage_path,
        };
        scanner.load();
        scanner
    }

    fn load(&mut self) {
        if self.storage_path.exists() {
            if let Ok(content) = fs::read_to_string(&self.storage_path) {
                if let Ok(devices) = serde_json::from_str::<HashMap<String, DiscoveredDevice>>(&content) {
                    println!(
                        "💾 [SCANNER] Loaded {} previously discovered device(s) from {}",
                        devices.len(),
                        self.storage_path.display()
                    );
                    self.known_devices = devices;
                }
            }
        }
        // ⚠️ THE CACHE IS WHERE TO LOOK, NOT WHAT IS THERE. Every record comes
        // off disk NOT online and not current: it was true when written, and
        // DHCP has had the whole downtime to move things. check_known_devices()
        // asks each one, at its remembered address, to prove it is itself.
        for dev in self.known_devices.values_mut() {
            dev.is_online = false;
            dev.status = "unverified".to_string();
        }

        // ⚠️ NOTHING IS SEEDED HERE ANY MORE, AND NOTHING MAY BE.
        // Two instruments used to be typed into this function — an N9340B at
        // 192.168.1.188 and another at 44.44.44.66 — inserted at every boot
        // with `is_online: false`. A DISCOVERY ENGINE THAT INVENTS DEVICES IS
        // NOT REPORTING A NETWORK, and the cost was not theoretical:
        //   · 192.168.1.188 is not on this bench at all. The bench is
        //     44.44.0.0/16 (what enp12s0 carries); that address was a row from
        //     another segment, frozen into a compiled binary where no check
        //     could see it. bench.json carries the same instrument WITH a
        //     `network` column, and `check.sh inventory-networks` refuses a row
        //     whose address is outside the network beside it — which is what
        //     that job looks like when it is done in the place that owns it.
        //   · Both were born offline, so the patrol probed them, failed, and
        //     buried them — erasing six retained topics each — on a loop, for
        //     as long as the engine ran. The graveyard filled with two devices
        //     that had never been discovered.
        // WHAT THE BENCH HAS is bench.json: forty curated rows, hand-editable,
        // with the network of each and a gate over it. WHAT ANSWERED TODAY is
        // this engine's job, and the two are deliberately not the same list —
        // "a scan that misses a device is a fact about the scan, not about the
        // bench". Seeding one into the other collapses that distinction in the
        // direction that loses information.
        // The cache loaded above is the only thing this map starts with, and
        // every entry in it got there by answering a probe at least once.
    }

    /// The remembered devices that are ANSWERING — what belongs in the live map.
    ///
    /// ⚠️ THIS IS A FILTER AND IT IS LOAD-BEARING. The sweep used to assign
    /// `st.devices = known_devices.clone()`, the whole map, offline entries and
    /// all — and that undid every burial the patrol performed:
    ///   1. the patrol probes a device in the live map, gets nothing, removes
    ///      it and writes a death — erasing every retained topic it owned;
    ///   2. thirty seconds later this line puts it straight back, still
    ///      offline, still carrying the `last_seen` it had when it was alive;
    ///   3. so it is instantly past its TTL again, and the patrol buries it
    ///      again, and erases the same six topics again. For ever.
    /// That loop is why the graveyard filled with the same two or three rows
    /// at one, two and four minutes ago, and why the Discovered Devices tab
    /// read `0` — the tab is the live map, and it had just been emptied by a
    /// burial pass that the next sweep would undo.
    /// THE TWO MAPS MEAN DIFFERENT THINGS and that is the point:
    ///   `known_devices` is what this engine has EVER identified, persisted
    ///   across restarts so it can be re-probed — an offline row in it is a
    ///   memory, and correct.
    ///   `st.devices` is what is ANSWERING NOW. A memory does not belong in it.
    /// A device that comes back sets `is_online` in check_known_devices() on
    /// the very next sweep and returns here by itself; nothing has to remember
    /// to re-add it.
    pub fn live_devices(&self) -> HashMap<String, DiscoveredDevice> {
        self.live_devices_at(now_secs())
    }

    /// live_devices() at a given clock: online AND verified inside
    /// VERIFIED_TTL_SECS. A record past it is a memory, whatever its flag says.
    pub fn live_devices_at(&self, now: u64) -> HashMap<String, DiscoveredDevice> {
        self.known_devices
            .iter()
            .filter(|(_, d)| d.verified_now(now))
            .map(|(k, d)| (k.clone(), d.clone()))
            .collect()
    }

    /// ── "SWEEP NETWORK NOW": every record back to unverified, at once.
    ///
    /// The records stay — their addresses are still the first place to look —
    /// but none is online and none has a confirmed name until it answers as
    /// itself again. What the gateways said about their buses is forgotten
    /// too, so every listed address is asked afresh. Returns how many were
    /// online.
    pub fn revoke_trust(&mut self) -> usize {
        let mut was_online = 0;
        for dev in self.known_devices.values_mut() {
            was_online += usize::from(dev.is_online);
            dev.is_online = false;
            dev.status = "unverified".to_string();
            dev.identified_at = 0;
        }
        unidentified_asked().lock().unwrap_or_else(|e| e.into_inner()).clear();
        gpib_walk_log().lock().unwrap_or_else(|e| e.into_inner()).clear();
        was_online
    }

    fn save(&self) {
        if let Ok(data) = serde_json::to_string_pretty(&self.known_devices) {
            let _ = fs::write(&self.storage_path, data);
        }
    }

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
                            // Listed and never identified: being listed IS its
                            // presence. `*IDN?` is retried on the slow clock —
                            // each miss holds the one bus for seconds.
                            Some(true) if dev.is_unidentified() => {
                                if unidentified_retry_due(&dev.ip, name, now) {
                                    ask().unwrap_or(Verdict::Itself(None))
                                } else {
                                    Verdict::Itself(None)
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

    fn reconcile_or_insert_device(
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
            dev.status = if unidentified { "unidentified" } else { "identified" }.to_string();
            dev.is_online = true;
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
                status: if unidentified { "unidentified" } else { "identified" }.to_string(),
                is_online: true,
                first_seen: now,
                last_seen: now,
                mac: mac_now.unwrap_or_default(),
                identified_at: if unidentified { 0 } else { now },
            };
            println!(
                "🎯 [DISCOVERY-SCAN] NEW EQUIPMENT DISCOVERED: {} {} (Serial: {}) at {}:{}",
                dev.make, dev.model, dev.serial, dev.ip, dev.port
            );
            self.known_devices.insert(id, dev.clone());
            dev
        }
    }

    /// Phase 2: Full scan on things it does not know
    pub fn scan_unknown(&mut self) -> Vec<ScannerEvent> {
        let mut events = Vec::new();
        let now = now_secs();

        // 1. Gather candidate IPs from ARP table and multiple candidate subnets
        let mut candidate_ips = Vec::new();

        // From /proc/net/arp
        for (ip, _mac, _dev) in parse_arp_table() {
            if !is_ignored_ip(&ip) && !candidate_ips.contains(&ip) {
                candidate_ips.push(ip);
            }
        }

        // Subnet sweep: detect local subnet prefix from host interfaces + candidate subnets
        let mut prefixes = Vec::new();
        for host_ip in list_host_ips() {
            let octets = host_ip.octets();
            let prefix = format!("{}.{}.{}.", octets[0], octets[1], octets[2]);
            if !prefixes.contains(&prefix) {
                prefixes.push(prefix);
            }
        }

        // Standard instrument candidate subnets
        for default_sub in [
            "192.168.1.",
            "192.168.0.",
            "192.168.2.",
            "192.168.10.",
            "192.168.32.",
            "44.44.44.",
            "44.44.0.",
            "44.44.1.",
            "44.44.2.",
            "10.0.0.",
            "10.0.1.",
        ] {
            let s = default_sub.to_string();
            if !prefixes.contains(&s) {
                prefixes.push(s);
            }
        }

        // Subnets from known devices
        for dev in self.known_devices.values() {
            if let Ok(ip) = dev.ip.parse::<std::net::Ipv4Addr>() {
                let oct = ip.octets();
                let prefix = format!("{}.{}.{}.", oct[0], oct[1], oct[2]);
                if !prefixes.contains(&prefix) {
                    prefixes.push(prefix);
                }
            }
        }

        // Configurable subnets or explicit IPs via environment
        let mut explicit_ips = Vec::new();
        if let Ok(env_subnets) = std::env::var("APK_DISCOVERY_SUBNETS") {
            for sub in env_subnets.split(',') {
                let s = sub.trim();
                if !s.is_empty() {
                    if let Ok(_ip) = s.parse::<std::net::Ipv4Addr>() {
                        explicit_ips.push(s.to_string());
                    } else {
                        let p = if s.ends_with('.') { s.to_string() } else { format!("{}.", s) };
                        if !prefixes.contains(&p) {
                            prefixes.push(p);
                        }
                    }
                }
            }
        }

        // Active Raw IP Sweep across all candidate subnets using AF_PACKET raw ARP
        let arp_responders = raw_arp_sweep(&prefixes);
        for ip in arp_responders {
            if !is_ignored_ip(&ip) && !candidate_ips.contains(&ip) {
                candidate_ips.push(ip);
            }
        }

        // Also trigger UDP discard probes across candidate subnets
        for prefix in &prefixes {
            trigger_raw_arp_sweep(prefix);
        }
        thread::sleep(Duration::from_millis(40));

        // From /proc/net/arp (now actively populated by the raw IP sweep)
        for (ip, _mac, _dev) in parse_arp_table() {
            if !is_ignored_ip(&ip) && !candidate_ips.contains(&ip) {
                candidate_ips.push(ip);
            }
        }

        // Sweep instrument ports across all subnets (including VXI-11 portmapper 111).
        // ⚠️ ONE THREAD PER SUBNET, BECAUSE THIS LOOP USED TO BE SERIAL AND THAT
        //    IS WHY THE FIRST SWEEP NEVER FINISHED. The arithmetic, measured on
        //    this bench: eleven prefixes × 254 addresses, and an address that
        //    answers NOTHING costs the full set of timeouts — 200ms on the UDP
        //    portmapper, 300ms connect plus 500ms read on the TCP one, then six
        //    TCP ports at 80ms — about 1.5s. sweep_subnet_ports spreads 254
        //    addresses over 50 threads, so six per thread, so ~9s for ONE
        //    prefix. Serially that is ~98s a pass against a 30s interval, and
        //    `st.devices` is only written when a pass ENDS: the Discovered
        //    Devices tab therefore sat at 0 not because devices were lost but
        //    because the first pass had not finished yet.
        //    Concurrently it is the slowest prefix, not their sum — ~9s.
        // WHY NOT DROP THE SUBNETS INSTEAD: ten of the eleven are not on any
        // interface of this host, and that is deliberate — a bench is not only
        // what its NICs are numbered for, and 192.168.32. holds gear that
        // announces here. Narrowing the list would trade a cost problem for a
        // coverage one. Widen it with APK_DISCOVERY_SUBNETS.
        // THREAD COUNT IS BOUNDED BY THE PREFIX LIST, which is a handful of
        // entries; each spawns the same 50 workers it always did, and every one
        // of them spends its life blocked on a socket timeout rather than
        // running.
        {
            let sweep_ports = [111u16, 1024, 5025, 5555, 80, 4880];
            let mut sweepers = Vec::with_capacity(prefixes.len());
            for prefix in &prefixes {
                let prefix = prefix.clone();
                let ports = sweep_ports.to_vec();
                sweepers.push(thread::spawn(move || sweep_subnet_ports(&prefix, &ports)));
            }
            // Joined in order, so the candidate list keeps the prefix ordering
            // it had when this was a for-loop — the probe phase below walks it
            // in order and a reordering would silently change which of two
            // addresses for one instrument is identified first.
            for sweeper in sweepers {
                let open_ips = match sweeper.join() {
                    Ok(ips) => ips,
                    // A panicked sweeper loses ITS subnet, not the sweep. The
                    // alternative is one bad interface taking the whole pass
                    // down, which on a discovery engine reads as "no devices".
                    Err(_) => {
                        println!("⚠️ [DISCOVERY-SWEEP] a subnet sweeper panicked; its subnet is skipped this pass");
                        Vec::new()
                    }
                };
                for ip in open_ips {
                    if !is_ignored_ip(&ip) && !candidate_ips.contains(&ip) {
                        candidate_ips.push(ip);
                    }
                }
            }
        }

        // Add explicit IPs and known devices' IPs so they are always evaluated
        for ip in explicit_ips {
            if !is_ignored_ip(&ip) && !candidate_ips.contains(&ip) {
                candidate_ips.push(ip);
            }
        }
        for dev in self.known_devices.values() {
            if !is_ignored_ip(&dev.ip) && !candidate_ips.contains(&dev.ip) {
                candidate_ips.push(dev.ip.clone());
            }
        }

        // 2. Filter out already-known devices that are currently online
        let unknown_candidates: Vec<String> = candidate_ips
            .into_iter()
            .filter(|ip| {
                !self.known_devices.values().any(|d| d.ip == *ip && d.is_online)
            })
            .collect();

        if !unknown_candidates.is_empty() {
            println!(
                "🔍 [DISCOVERY-SWEEP] Sweeping {} candidate IP(s) across {} subnet(s)...",
                unknown_candidates.len(),
                prefixes.len()
            );
        }

        // 3. Probe unknown candidates. The MAC now at each address is stamped
        // on what answers there — the roster keys boxes by it.
        let arp = read_arp_macs();
        for ip in unknown_candidates {
            let mac = arp.get(&ip).cloned().unwrap_or_default();
            // A. Check SCPI on port 5025 or 5555
            let mut scpi_found = probe_scpi(&ip, 5025);
            let mut scpi_port = 5025;
            if scpi_found.is_none() {
                scpi_found = probe_scpi(&ip, 5555);
                scpi_port = 5555;
            }
            if let Some(scpi) = scpi_found {
                let resource = format!("TCPIP0::{}::{}::SOCKET", ip, scpi_port);
                let dev = self.reconcile_or_insert_device(scpi, &ip, scpi_port, &resource, &mac, now);
                events.push(ScannerEvent::DeviceDiscovered(dev));
                continue;
            }

            // B. Check VXI-11 on UDP 111, TCP 111, or TCP 1024
            let vxi_port_opt = check_vxi11_udp(&ip)
                .or_else(|| check_vxi11_tcp(&ip))
                .or_else(|| {
                    let addr_str = format!("{}:1024", ip);
                    if let Ok(mut addrs) = addr_str.to_socket_addrs() {
                        if let Some(socket_addr) = addrs.next() {
                            if TcpStream::connect_timeout(&socket_addr, Duration::from_millis(200)).is_ok() {
                                return Some(1024);
                            }
                        }
                    }
                    None
                });

            if let Some(vxi_port) = vxi_port_opt {
                // Said out loud because the two outcomes below are the
                // difference between "an instrument" and "a gateway with a
                // bench behind it", and when the bus walk finds nothing this
                // line is the only evidence the endpoint was even tried.
                println!("🔌 [VXI-11] endpoint at {}:{} — asking for inst0", ip, vxi_port);
                if let Some(scpi) = probe_vxi11(&ip, vxi_port) {
                    let resource = format!("TCPIP0::{}::INSTR", ip);
                    let dev = self.reconcile_or_insert_device(scpi, &ip, 111, &resource, &mac, now);
                    events.push(ScannerEvent::DeviceDiscovered(dev));
                    continue;
                }

                // ── `inst0` DID NOT ANSWER, WHICH IS WHAT A GATEWAY LOOKS LIKE.
                // An instrument that IS the LAN endpoint answers above and this
                // never runs. A LAN/GPIB gateway refuses `inst0` — it is not an
                // instrument — and carries its instruments on a bus behind it.
                // That refusal used to end the probe, and every instrument
                // behind every gateway on this bench was invisible for it.
                // Each one found is a device in its OWN right, at its own VISA
                // resource, reconciled by serial like any other: two 34401As
                // that both report serial `0` stay two devices because their
                // resources differ.
                println!(
                    "🔌 [VXI-11] {}:{} refused inst0 — that is what a LAN/GPIB gateway does. Walking its bus…",
                    ip, vxi_port
                );
                for (resource, info) in enumerate_gpib_bus(&ip, vxi_port) {
                    let dev = self.reconcile_or_insert_device(info, &ip, vxi_port, &resource, &mac, now);
                    events.push(ScannerEvent::DeviceDiscovered(dev));
                }
            }

            // C. Check HTTP LXI on port 80
            if let Some(lxi) = probe_http_lxi(&ip, 80) {
                let resource = format!("TCPIP0::{}::INSTR", ip);
                let dev = self.reconcile_or_insert_device(lxi, &ip, 80, &resource, &mac, now);
                events.push(ScannerEvent::DeviceDiscovered(dev));
            }
        }

        if !events.is_empty() {
            self.save();
        }

        events
    }
}

/// ONE PROBE AT A TIME PER INSTRUMENT, and it is not an optimisation.
///
/// A SCPI instrument's raw socket is frequently SINGLE-SESSION. Measured on the
/// 33220A at 44.44.44.33: one `*IDN?` to :5025 while it is idle answers
/// `Agilent Technologies,33220A,MY44044028,2.07-…`, and a second socket opened
/// while the first is still live simply times out. There is no error and no
/// refusal — the instrument is busy, so the prober reads silence as death.
/// This engine has two probers on independent timers (the scanner's circling
/// loop and the Killer's patrol) and they were taking turns winning that
/// socket, so a healthy generator was logged `verified ONLINE` and buried,
/// alternately, for as long as the engine ran.
/// The TTL rule in Killer::patrol removes the usual collision; this removes the
/// rest of them — a sweep probing a candidate while the patrol probes the same
/// address, two sweeps overlapping, anything future.
/// KEYED ON THE ADDRESS, NOT THE PORT: it is the INSTRUMENT that has one
/// session, and 5025 and 111 are two doors into the same box.
/// The map only grows by one entry per address ever seen, and holds a mutex
/// each — a bench is tens of addresses, not thousands.
fn probe_lock_for(ip: &str) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    let locks = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = locks.lock().unwrap_or_else(|e| e.into_inner());
    Arc::clone(
        guard
            .entry(ip.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(()))),
    )
}

pub fn probe_device_liveness(ip: &str, port: u16, protocol: &str) -> bool {
    let lock = probe_lock_for(ip);
    // `unwrap_or_else(into_inner)`: a prober that panicked mid-probe poisons
    // this mutex, and refusing every later probe of that address would turn one
    // panic into a permanently dead-looking instrument.
    let _session = lock.lock().unwrap_or_else(|e| e.into_inner());

    if protocol == "visa" {
        if port == 111 || port == 1024 {
            // Safe VXI-11 check:
            // Query UDP 111 portmapper
            if let Some(vxi_port) = check_vxi11_udp(ip) {
                let addr_str = format!("{}:{}", ip, vxi_port);
                if let Ok(mut addrs) = addr_str.to_socket_addrs() {
                    if let Some(socket_addr) = addrs.next() {
                        return TcpStream::connect_timeout(&socket_addr, Duration::from_millis(400)).is_ok();
                    }
                }
                return true;
            }
            // Query TCP 111 portmapper
            if let Some(vxi_port) = check_vxi11_tcp(ip) {
                let addr_str = format!("{}:{}", ip, vxi_port);
                if let Ok(mut addrs) = addr_str.to_socket_addrs() {
                    if let Some(socket_addr) = addrs.next() {
                        return TcpStream::connect_timeout(&socket_addr, Duration::from_millis(400)).is_ok();
                    }
                }
                return true;
            }
            // If portmappers didn't reply, check TCP 1024 directly
            let addr_str = format!("{}:1024", ip);
            if let Ok(mut addrs) = addr_str.to_socket_addrs() {
                if let Some(socket_addr) = addrs.next() {
                    return TcpStream::connect_timeout(&socket_addr, Duration::from_millis(400)).is_ok();
                }
            }
            return false;
        } else if port == 5025 || port == 5555 {
            let addr_str = format!("{}:{}", ip, port);
            let Ok(mut addrs) = addr_str.to_socket_addrs() else { return false; };
            let Some(socket_addr) = addrs.next() else { return false; };
            let Ok(mut stream) = TcpStream::connect_timeout(&socket_addr, Duration::from_millis(600)) else { return false; };
            let _ = stream.set_read_timeout(Some(Duration::from_millis(800)));
            let _ = stream.set_write_timeout(Some(Duration::from_millis(800)));
            if stream.write_all(b"*IDN?\n").is_ok() {
                let mut buf = [0u8; 256];
                if let Ok(n) = stream.read(&mut buf) {
                    return n > 0;
                }
            }
            return false;
        }
    }

    let addr_str = format!("{}:{}", ip, port);
    let Ok(mut addrs) = addr_str.to_socket_addrs() else {
        return false;
    };
    let Some(socket_addr) = addrs.next() else {
        return false;
    };
    TcpStream::connect_timeout(&socket_addr, Duration::from_millis(600)).is_ok()
}

/// `*IDN?` the instrument a known record names, at the record's address and
/// over the record's own door — the identity half of re-verification.
///
/// UNDER probe_lock_for(ip), like probe_device_liveness: this is the ONE
/// session a pass opens to the box, not an extra one. A gateway instrument is
/// asked by its bus name; a SOCKET one on its port; an LXI page is read again;
/// an `inst0` endpoint through the core port its portmapper hands out now.
pub fn probe_resource_identity(ip: &str, port: u16, resource: &str) -> Option<ScpiInfo> {
    let lock = probe_lock_for(ip);
    let _session = lock.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(name) = gateway_device_name(resource) {
        return probe_vxi11_device(ip, port, name);
    }
    if resource.to_ascii_uppercase().ends_with("::SOCKET") || port == 5025 || port == 5555 {
        return probe_scpi(ip, port);
    }
    if port == 80 {
        return probe_http_lxi(ip, 80);
    }
    let core = check_vxi11_udp(ip).or_else(|| check_vxi11_tcp(ip)).unwrap_or(1024);
    probe_vxi11(ip, core)
}

pub fn probe_scpi(ip: &str, port: u16) -> Option<ScpiInfo> {
    let addr_str = format!("{}:{}", ip, port);
    let socket_addr = addr_str.to_socket_addrs().ok()?.next()?;
    let mut stream = TcpStream::connect_timeout(&socket_addr, Duration::from_millis(400)).ok()?;
    stream.set_read_timeout(Some(Duration::from_millis(1000))).ok()?;
    stream.set_write_timeout(Some(Duration::from_millis(1000))).ok()?;

    stream.write_all(b"*IDN?\n").ok()?;
    let mut buf = [0u8; 1024];
    let n = stream.read(&mut buf).ok()?;
    if n == 0 {
        return None;
    }
    let raw = String::from_utf8_lossy(&buf[..n]).trim().to_string();
    if raw.is_empty() {
        return None;
    }

    let parts: Vec<&str> = raw.split(',').map(|s| s.trim()).collect();
    if parts.len() >= 2 {
        let make = parts[0].to_string();
        let model = parts[1].to_string();
        let serial = parts.get(2).unwrap_or(&"").to_string();
        let firmware = parts.get(3).unwrap_or(&"").to_string();
        let family = device_family(&model, &make);
        Some(ScpiInfo {
            make,
            model,
            serial,
            firmware,
            raw_idn: raw,
            family,
        })
    } else {
        Some(ScpiInfo {
            make: "Unknown".to_string(),
            model: raw.clone(),
            serial: "".to_string(),
            firmware: "".to_string(),
            raw_idn: raw,
            family: "Instrument".to_string(),
        })
    }
}

pub fn probe_http_lxi(ip: &str, port: u16) -> Option<ScpiInfo> {
    let addr_str = format!("{}:{}", ip, port);
    let socket_addr = addr_str.to_socket_addrs().ok()?.next()?;
    let mut stream = TcpStream::connect_timeout(&socket_addr, Duration::from_millis(400)).ok()?;
    stream.set_read_timeout(Some(Duration::from_millis(800))).ok()?;
    stream.set_write_timeout(Some(Duration::from_millis(800))).ok()?;

    let req = format!(
        "GET / HTTP/1.0\r\nHost: {}\r\nUser-Agent: apk-discovery\r\nConnection: close\r\n\r\n",
        ip
    );
    stream.write_all(req.as_bytes()).ok()?;
    let mut buf = [0u8; 2048];
    let n = stream.read(&mut buf).ok()?;
    if n == 0 {
        return None;
    }
    let resp = String::from_utf8_lossy(&buf[..n]);

    if let Some(start) = resp.find("<title>") {
        if let Some(end) = resp[start..].find("</title>") {
            let title = resp[start + 7..start + end].trim();
            let title_lower = title.to_lowercase();
            if title_lower.contains("agilent")
                || title_lower.contains("keysight")
                || title_lower.contains("e5810")
                || title_lower.contains("lxi")
                || title_lower.contains("tektronix")
            {
                let make = if title.contains("Agilent") {
                    "Agilent Technologies"
                } else if title.contains("Keysight") {
                    "Keysight Technologies"
                } else if title.contains("Tektronix") {
                    "Tektronix"
                } else {
                    "Unknown"
                };

                let model = if title.contains("E5810") {
                    "E5810"
                } else {
                    title.split_whitespace().nth(1).unwrap_or("LXI-Device")
                };

                let serial = if let Some(p1) = title.find('(') {
                    if let Some(p2) = title[p1..].find(')') {
                        title[p1 + 1..p1 + p2].trim().replace('-', "")
                    } else {
                        "".to_string()
                    }
                } else {
                    "".to_string()
                };

                return Some(ScpiInfo {
                    make: make.to_string(),
                    model: model.to_string(),
                    serial,
                    firmware: "".to_string(),
                    raw_idn: title.to_string(),
                    family: device_family(model, make),
                });
            }
        }
    }
    None
}

fn send_rpc_record(stream: &mut TcpStream, body: &[u8]) -> Result<(), std::io::Error> {
    let len = body.len() as u32;
    let header = (0x8000_0000u32 | len).to_be_bytes();
    stream.write_all(&header)?;
    stream.write_all(body)?;
    stream.flush()?;
    Ok(())
}

fn recv_rpc_record(stream: &mut TcpStream) -> Result<Vec<u8>, std::io::Error> {
    let mut header = [0u8; 4];
    stream.read_exact(&mut header)?;
    let hdr_val = u32::from_be_bytes(header);
    let len = (hdr_val & 0x7FFF_FFFF) as usize;
    if len > 65536 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "RPC record too large",
        ));
    }
    let mut body = vec![0u8; len];
    stream.read_exact(&mut body)?;
    Ok(body)
}

pub fn check_vxi11_udp(ip: &str) -> Option<u16> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.set_read_timeout(Some(Duration::from_millis(200))).ok()?;
    socket.set_write_timeout(Some(Duration::from_millis(200))).ok()?;

    // RPC PMAPPROC_GETPORT (prog=100000, vers=2, proc=3)
    // Querying for prog=395183 (DEVICE_CORE), vers=1, prot=6 (IPPROTO_TCP)
    let mut req = Vec::with_capacity(56);
    req.extend_from_slice(&0x12345678u32.to_be_bytes()); // XID
    req.extend_from_slice(&0u32.to_be_bytes());          // CALL
    req.extend_from_slice(&2u32.to_be_bytes());          // RPC vers 2
    req.extend_from_slice(&100000u32.to_be_bytes());     // PMAPPROG
    req.extend_from_slice(&2u32.to_be_bytes());          // PMAPVERS
    req.extend_from_slice(&3u32.to_be_bytes());          // PMAPPROC_GETPORT
    req.extend_from_slice(&0u32.to_be_bytes());          // auth null
    req.extend_from_slice(&0u32.to_be_bytes());
    req.extend_from_slice(&0u32.to_be_bytes());          // verf null
    req.extend_from_slice(&0u32.to_be_bytes());
    req.extend_from_slice(&395183u32.to_be_bytes());     // DEVICE_CORE
    req.extend_from_slice(&1u32.to_be_bytes());          // vers 1
    req.extend_from_slice(&6u32.to_be_bytes());          // IPPROTO_TCP
    req.extend_from_slice(&0u32.to_be_bytes());          // port 0

    let target = format!("{}:111", ip);
    socket.send_to(&req, &target).ok()?;

    let mut buf = [0u8; 512];
    let (len, _) = socket.recv_from(&mut buf).ok()?;
    if len >= 28 {
        let port = u32::from_be_bytes([buf[len - 4], buf[len - 3], buf[len - 2], buf[len - 1]]);
        if port > 0 && port < 65536 {
            return Some(port as u16);
        }
    }
    None
}

pub fn check_vxi11_tcp(ip: &str) -> Option<u16> {
    let addr_str = format!("{}:111", ip);
    let socket_addr = addr_str.to_socket_addrs().ok()?.next()?;
    let mut stream = TcpStream::connect_timeout(&socket_addr, Duration::from_millis(300)).ok()?;
    stream.set_read_timeout(Some(Duration::from_millis(500))).ok()?;
    stream.set_write_timeout(Some(Duration::from_millis(500))).ok()?;

    let mut req = Vec::with_capacity(56);
    req.extend_from_slice(&0x12345678u32.to_be_bytes()); // XID
    req.extend_from_slice(&0u32.to_be_bytes());          // CALL
    req.extend_from_slice(&2u32.to_be_bytes());          // RPC vers 2
    req.extend_from_slice(&100000u32.to_be_bytes());     // PMAPPROG
    req.extend_from_slice(&2u32.to_be_bytes());          // PMAPVERS
    req.extend_from_slice(&3u32.to_be_bytes());          // PMAPPROC_GETPORT
    req.extend_from_slice(&0u32.to_be_bytes());          // auth null
    req.extend_from_slice(&0u32.to_be_bytes());
    req.extend_from_slice(&0u32.to_be_bytes());          // verf null
    req.extend_from_slice(&0u32.to_be_bytes());
    req.extend_from_slice(&395183u32.to_be_bytes());     // DEVICE_CORE
    req.extend_from_slice(&1u32.to_be_bytes());          // vers 1
    req.extend_from_slice(&6u32.to_be_bytes());          // IPPROTO_TCP
    req.extend_from_slice(&0u32.to_be_bytes());          // port 0

    send_rpc_record(&mut stream, &req).ok()?;
    let resp = recv_rpc_record(&mut stream).ok()?;
    if resp.len() >= 28 {
        let port = u32::from_be_bytes([resp[resp.len() - 4], resp[resp.len() - 3], resp[resp.len() - 2], resp[resp.len() - 1]]);
        if port > 0 && port < 65536 {
            return Some(port as u16);
        }
    }
    None
}

fn parse_mac_bytes(s: &str) -> Option<[u8; 6]> {
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() != 6 {
        return None;
    }
    let mut bytes = [0u8; 6];
    for (i, p) in parts.iter().enumerate() {
        bytes[i] = u8::from_str_radix(p.trim(), 16).ok()?;
    }
    Some(bytes)
}

/// Executes a raw Layer 2 ARP sweep using AF_PACKET raw sockets across all
/// active physical network interfaces. Sends raw Ethernet broadcast frames
/// (ethertype ETH_P_ARP 0x0806) and listens for responses.
pub fn raw_arp_sweep(prefixes: &[String]) -> Vec<String> {
    let mut responding_ips = Vec::new();

    let net_dir = match fs::read_dir("/sys/class/net") {
        Ok(d) => d,
        Err(_) => return responding_ips,
    };

    for entry in net_dir.flatten() {
        let ifname = entry.file_name().to_string_lossy().to_string();
        if ifname == "lo"
            || ifname.starts_with("docker")
            || ifname.starts_with("br-")
            || ifname.starts_with("veth")
        {
            continue;
        }

        let operstate = fs::read_to_string(entry.path().join("operstate")).unwrap_or_default();
        let state_clean = operstate.trim().to_lowercase();
        if state_clean != "up" && state_clean != "unknown" {
            continue;
        }

        let ifindex_str = match fs::read_to_string(entry.path().join("ifindex")) {
            Ok(s) => s,
            Err(_) => continue,
        };
        let ifindex: i32 = match ifindex_str.trim().parse() {
            Ok(idx) => idx,
            Err(_) => continue,
        };

        let mac_str = match fs::read_to_string(entry.path().join("address")) {
            Ok(s) => s,
            Err(_) => continue,
        };
        let if_mac = match parse_mac_bytes(mac_str.trim()) {
            Some(b) => b,
            None => continue,
        };

        let if_ips = sweep_interface_arp(&ifname, ifindex, &if_mac, prefixes);
        for ip in if_ips {
            if !responding_ips.contains(&ip) {
                responding_ips.push(ip);
            }
        }
    }

    responding_ips
}

fn sweep_interface_arp(
    ifname: &str,
    ifindex: i32,
    if_mac: &[u8; 6],
    prefixes: &[String],
) -> Vec<String> {
    let mut ips = Vec::new();

    unsafe {
        let sock = libc::socket(
            libc::AF_PACKET,
            libc::SOCK_RAW,
            (libc::ETH_P_ARP as u16).to_be() as i32,
        );
        if sock < 0 {
            return ips;
        }

        let flags = libc::fcntl(sock, libc::F_GETFL, 0);
        if flags >= 0 {
            libc::fcntl(sock, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }

        let mut sll: libc::sockaddr_ll = std::mem::zeroed();
        sll.sll_family = libc::AF_PACKET as u16;
        sll.sll_protocol = (libc::ETH_P_ARP as u16).to_be();
        sll.sll_ifindex = ifindex;

        if libc::bind(
            sock,
            &sll as *const libc::sockaddr_ll as *const libc::sockaddr,
            std::mem::size_of::<libc::sockaddr_ll>() as libc::socklen_t,
        ) < 0
        {
            libc::close(sock);
            return ips;
        }

        let bcast_mac = [0xffu8; 6];
        let sender_ip = [44, 44, 44, 166];

        for prefix in prefixes {
            let p_str = if prefix.ends_with('.') {
                prefix.as_str()
            } else {
                prefix
            };
            for i in 1..255 {
                let target_str = format!("{}{}", p_str, i);
                let Ok(target_ip) = target_str.parse::<std::net::Ipv4Addr>() else {
                    continue;
                };
                let target_octets = target_ip.octets();

                let mut frame = [0u8; 42];
                frame[0..6].copy_from_slice(&bcast_mac);
                frame[6..12].copy_from_slice(if_mac);
                frame[12..14].copy_from_slice(&0x0806u16.to_be_bytes());

                frame[14..16].copy_from_slice(&1u16.to_be_bytes());
                frame[16..18].copy_from_slice(&0x0800u16.to_be_bytes());
                frame[18] = 6;
                frame[19] = 4;
                frame[20..22].copy_from_slice(&1u16.to_be_bytes()); // ARP Request
                frame[22..28].copy_from_slice(if_mac);
                frame[28..32].copy_from_slice(&sender_ip);
                frame[38..42].copy_from_slice(&target_octets);

                let mut to_sll: libc::sockaddr_ll = std::mem::zeroed();
                to_sll.sll_family = libc::AF_PACKET as u16;
                to_sll.sll_protocol = (libc::ETH_P_ARP as u16).to_be();
                to_sll.sll_ifindex = ifindex;
                to_sll.sll_halen = 6;
                to_sll.sll_addr[0..6].copy_from_slice(&bcast_mac);

                libc::sendto(
                    sock,
                    frame.as_ptr() as *const libc::c_void,
                    frame.len(),
                    0,
                    &to_sll as *const libc::sockaddr_ll as *const libc::sockaddr,
                    std::mem::size_of::<libc::sockaddr_ll>() as libc::socklen_t,
                );
            }
        }

        let start = Instant::now();
        let timeout = Duration::from_millis(350);
        let mut buf = [0u8; 1024];

        while start.elapsed() < timeout {
            let n = libc::recv(sock, buf.as_mut_ptr() as *mut libc::c_void, buf.len(), 0);
            if n >= 42 {
                let ethertype = u16::from_be_bytes([buf[12], buf[13]]);
                if ethertype == 0x0806 {
                    let oper = u16::from_be_bytes([buf[20], buf[21]]);
                    if oper == 2 {
                        let sha = &buf[22..28];
                        let spa = &buf[28..32];
                        let ip = format!("{}.{}.{}.{}", spa[0], spa[1], spa[2], spa[3]);
                        let mac = format!(
                            "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
                            sha[0], sha[1], sha[2], sha[3], sha[4], sha[5]
                        );
                        if !ips.contains(&ip) {
                            println!("📡 [RAW-ARP] Device responded on {}: IP={} MAC={}", ifname, ip, mac);
                            ips.push(ip);
                        }
                    }
                }
            } else {
                std::thread::sleep(Duration::from_millis(4));
            }
        }

        libc::close(sock);
    }

    ips
}

/// Triggers active Layer 2 ARP resolution across a /24 subnet prefix.
pub fn trigger_raw_arp_sweep(prefix: &str) {
    let p = if prefix.ends_with('.') { prefix.to_string() } else { format!("{}.", prefix) };
    let _ = raw_arp_sweep(&[p]);
    if let Ok(socket) = UdpSocket::bind("0.0.0.0:0") {
        let _ = socket.set_nonblocking(true);
        let dummy = [0u8; 1];
        for i in 1..255 {
            let target = format!("{}{}:9", prefix, i);
            let _ = socket.send_to(&dummy, &target);
        }
    }
}

/// XDR string: a 4-byte length, the bytes, then zero padding to the next
/// multiple of four. The device name used to be the literal `"inst0"` with its
/// padding typed out by hand, which is why only one device per gateway could
/// ever be addressed — see `probe_vxi11_device`.
fn xdr_string(out: &mut Vec<u8>, value: &str) {
    let bytes = value.as_bytes();
    out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    out.extend_from_slice(bytes);
    let padding = (4 - (bytes.len() % 4)) % 4;
    out.extend_from_slice(&vec![0u8; padding]);
}

/// The VXI-11 device name an instrument on a GPIB gateway's bus answers to.
/// `gpib0,22` is primary address 22 on the gateway's first GPIB interface —
/// the form `TCPIP0::<gateway>::gpib0,22::INSTR` names in VISA.
pub fn gpib_device_name(primary_address: u8) -> String {
    format!("gpib0,{}", primary_address)
}

/// `*IDN?` over VXI-11 against ONE named device on the far end.
///
/// `device` is the VXI-11 device name: `inst0` for an instrument that IS the
/// LAN endpoint, or `gpib0,<n>` for one sitting on the GPIB bus of a gateway
/// that is. THAT DISTINCTION IS THE WHOLE POINT — this bench's DMM, LCR meter,
/// distortion analyser and load are GPIB instruments behind an Agilent E5810 at
/// 44.44.44.222, so they have no address of their own to sweep for and were
/// invisible to a scanner that only ever asked for `inst0`.
pub fn probe_vxi11_device(ip: &str, port: u16, device: &str) -> Option<ScpiInfo> {
    let addr_str = format!("{}:{}", ip, port);
    let socket_addr = addr_str.to_socket_addrs().ok()?.next()?;
    // ⚠️ THESE TIMEOUTS ARE MEASURED, NOT GUESSED, AND THE OLD ONES WERE TOO
    //    TIGHT BY A WHISKER. CREATE_LINK against a real instrument on a GPIB
    //    gateway's bus takes the gateway time to address the device on the bus:
    //    timed against `gpib7,4` (a 34401A behind the E5810 at 44.44.44.222) it
    //    is 1364ms, while the write and read after it are 2ms and 15ms. The
    //    read timeout was 1500ms, so the one exchange that matters sat 136ms
    //    inside the limit and missed it whenever the bus was busy — which is
    //    why a walk that finds five instruments by hand found none from here.
    //    An address with NOTHING on it does not fail fast either: the gateway
    //    waits for a device that never answers, so the timeout is what ends it.
    //    That is affordable only because enumerate_gpib_bus walks the whole bus
    //    CONCURRENTLY — thirty addresses cost one timeout, not thirty.
    let mut stream = TcpStream::connect_timeout(&socket_addr, Duration::from_millis(1500)).ok()?;
    stream.set_read_timeout(Some(Duration::from_millis(5000))).ok()?;
    stream.set_write_timeout(Some(Duration::from_millis(5000))).ok()?;

    // 1. CREATE_LINK (device named by the caller, proc 10)
    let mut create_req = Vec::new();
    create_req.extend_from_slice(&1u32.to_be_bytes()); // XID = 1
    create_req.extend_from_slice(&0u32.to_be_bytes()); // CALL
    create_req.extend_from_slice(&2u32.to_be_bytes()); // RPC vers 2
    create_req.extend_from_slice(&395183u32.to_be_bytes()); // DEVICE_CORE
    create_req.extend_from_slice(&1u32.to_be_bytes()); // vers 1
    create_req.extend_from_slice(&10u32.to_be_bytes()); // proc 10: CREATE_LINK
    create_req.extend_from_slice(&0u32.to_be_bytes()); // auth null
    create_req.extend_from_slice(&0u32.to_be_bytes());
    create_req.extend_from_slice(&0u32.to_be_bytes()); // verf null
    create_req.extend_from_slice(&0u32.to_be_bytes());
    // Args: clientId = 0, lockDevice = 0, lock_timeout = 2000, device = "inst0" (padded to 8 bytes)
    create_req.extend_from_slice(&0i32.to_be_bytes());
    create_req.extend_from_slice(&0u32.to_be_bytes());
    create_req.extend_from_slice(&2000u32.to_be_bytes());
    xdr_string(&mut create_req, device);

    send_rpc_record(&mut stream, &create_req).ok()?;
    let resp = recv_rpc_record(&mut stream).ok()?;
    if resp.len() < 28 {
        return None;
    }
    let verf_len = u32::from_be_bytes([resp[16], resp[17], resp[18], resp[19]]) as usize;
    let base = 20 + ((verf_len + 3) / 4) * 4;
    if resp.len() < base + 12 {
        return None;
    }
    let accept_stat = u32::from_be_bytes([resp[base], resp[base + 1], resp[base + 2], resp[base + 3]]);
    let err = i32::from_be_bytes([resp[base + 4], resp[base + 5], resp[base + 6], resp[base + 7]]);
    if accept_stat != 0 || err != 0 {
        return None;
    }
    let link_id = i32::from_be_bytes([resp[base + 8], resp[base + 9], resp[base + 10], resp[base + 11]]);

    let destroy_link = |stream: &mut TcpStream, link: i32| {
        let mut req = Vec::new();
        req.extend_from_slice(&4u32.to_be_bytes());
        req.extend_from_slice(&0u32.to_be_bytes());
        req.extend_from_slice(&2u32.to_be_bytes());
        req.extend_from_slice(&395183u32.to_be_bytes());
        req.extend_from_slice(&1u32.to_be_bytes());
        req.extend_from_slice(&23u32.to_be_bytes()); // proc 23: DESTROY_LINK
        req.extend_from_slice(&0u32.to_be_bytes());
        req.extend_from_slice(&0u32.to_be_bytes());
        req.extend_from_slice(&0u32.to_be_bytes());
        req.extend_from_slice(&0u32.to_be_bytes());
        req.extend_from_slice(&link.to_be_bytes());
        let _ = send_rpc_record(stream, &req);
    };

    // 2. DEVICE_WRITE (proc 11, *IDN?\n)
    let mut write_req = Vec::new();
    write_req.extend_from_slice(&2u32.to_be_bytes());
    write_req.extend_from_slice(&0u32.to_be_bytes());
    write_req.extend_from_slice(&2u32.to_be_bytes());
    write_req.extend_from_slice(&395183u32.to_be_bytes());
    write_req.extend_from_slice(&1u32.to_be_bytes());
    write_req.extend_from_slice(&11u32.to_be_bytes()); // proc 11: DEVICE_WRITE
    write_req.extend_from_slice(&0u32.to_be_bytes());
    write_req.extend_from_slice(&0u32.to_be_bytes());
    write_req.extend_from_slice(&0u32.to_be_bytes());
    write_req.extend_from_slice(&0u32.to_be_bytes());
    write_req.extend_from_slice(&link_id.to_be_bytes());
    write_req.extend_from_slice(&2000u32.to_be_bytes()); // io_timeout
    write_req.extend_from_slice(&2000u32.to_be_bytes()); // lock_timeout
    write_req.extend_from_slice(&8u32.to_be_bytes());    // flags = 8 (END)
    write_req.extend_from_slice(&6u32.to_be_bytes());    // data len = 6
    write_req.extend_from_slice(b"*IDN?\n\0\0");

    if send_rpc_record(&mut stream, &write_req).is_err() {
        destroy_link(&mut stream, link_id);
        return None;
    }
    let _ = recv_rpc_record(&mut stream); // Acknowledge write

    // 3. DEVICE_READ (proc 12)
    let mut read_req = Vec::new();
    read_req.extend_from_slice(&3u32.to_be_bytes());
    read_req.extend_from_slice(&0u32.to_be_bytes());
    read_req.extend_from_slice(&2u32.to_be_bytes());
    read_req.extend_from_slice(&395183u32.to_be_bytes());
    read_req.extend_from_slice(&1u32.to_be_bytes());
    read_req.extend_from_slice(&12u32.to_be_bytes()); // proc 12: DEVICE_READ
    read_req.extend_from_slice(&0u32.to_be_bytes());
    read_req.extend_from_slice(&0u32.to_be_bytes());
    read_req.extend_from_slice(&0u32.to_be_bytes());
    read_req.extend_from_slice(&0u32.to_be_bytes());
    read_req.extend_from_slice(&link_id.to_be_bytes());
    read_req.extend_from_slice(&1024u32.to_be_bytes()); // requestSize
    read_req.extend_from_slice(&2000u32.to_be_bytes()); // io_timeout
    read_req.extend_from_slice(&2000u32.to_be_bytes()); // lock_timeout
    read_req.extend_from_slice(&0u32.to_be_bytes());    // flags
    read_req.extend_from_slice(&10u32.to_be_bytes());   // termChar = '\n'

    if send_rpc_record(&mut stream, &read_req).is_err() {
        destroy_link(&mut stream, link_id);
        return None;
    }

    // ⚠️ `?` HERE WAS A LINK LEAK, AND IT TOOK A GATEWAY DOWN.
    // A VXI-11 link is a RESOURCE ON THE FAR END, and an E5810 has a small
    // fixed number of them. `recv_rpc_record(...).ok()?` returned on a read
    // timeout WITHOUT sending DESTROY_LINK, so every address whose instrument
    // was slow or absent left a link open on the gateway. Walked thirty
    // addresses at a time, twice a minute, that exhausted the device: it kept
    // answering pings and accepting TCP on 1024 while its web server and its
    // portmapper stopped responding altogether.
    // SO EVERY PATH OUT OF HERE DESTROYS THE LINK, and the read result is
    // handled rather than propagated.
    let read_resp = match recv_rpc_record(&mut stream) {
        Ok(resp) => resp,
        Err(_) => {
            destroy_link(&mut stream, link_id);
            return None;
        }
    };
    destroy_link(&mut stream, link_id);

    if read_resp.len() < 28 {
        return None;
    }
    let verf_len = u32::from_be_bytes([read_resp[16], read_resp[17], read_resp[18], read_resp[19]]) as usize;
    let base = 20 + ((verf_len + 3) / 4) * 4;
    if read_resp.len() < base + 16 {
        return None;
    }
    let accept_stat = u32::from_be_bytes([read_resp[base], read_resp[base + 1], read_resp[base + 2], read_resp[base + 3]]);
    let err = i32::from_be_bytes([read_resp[base + 4], read_resp[base + 5], read_resp[base + 6], read_resp[base + 7]]);
    if accept_stat != 0 || err != 0 {
        return None;
    }
    let data_len = u32::from_be_bytes([read_resp[base + 12], read_resp[base + 13], read_resp[base + 14], read_resp[base + 15]]) as usize;
    let data_start = base + 16;
    if read_resp.len() < data_start + data_len {
        return None;
    }

    let raw = String::from_utf8_lossy(&read_resp[data_start..data_start + data_len]).trim().to_string();
    if raw.is_empty() {
        return None;
    }

    let parts: Vec<&str> = raw.split(',').map(|s| s.trim()).collect();
    if parts.len() >= 2 {
        let make = parts[0].to_string();
        let model = parts[1].to_string();
        let serial = parts.get(2).unwrap_or(&"").to_string();
        let firmware = parts.get(3).unwrap_or(&"").to_string();
        let family = device_family(&model, &make);
        Some(ScpiInfo {
            make,
            model,
            serial,
            firmware,
            raw_idn: raw,
            family,
        })
    } else {
        Some(ScpiInfo {
            make: "Unknown".to_string(),
            model: raw.clone(),
            serial: "".to_string(),
            firmware: "".to_string(),
            raw_idn: raw,
            family: "Instrument".to_string(),
        })
    }
}

/// The instrument that IS the LAN endpoint — the ordinary case, and what every
/// existing caller means. Kept as its own name so those call sites read the
/// same as before.
pub fn probe_vxi11(ip: &str, port: u16) -> Option<ScpiInfo> {
    probe_vxi11_device(ip, port, "inst0")
}

/// ── EVERY INSTRUMENT ON A GPIB GATEWAY'S BUS.
///
/// ⚠️ THIS IS THE HALF OF THE BENCH THAT HAD NO ADDRESS TO SWEEP FOR.
/// A subnet sweep finds hosts, and a GPIB instrument is not a host: two 34401A
/// meters, a 4263A LCR meter and two 54641D scopes on this bench sit on a bus
/// behind ONE LAN endpoint — an Agilent E5810 at 44.44.44.222. The scanner
/// found the gateway (its portmapper answers on 111), asked it for `inst0`,
/// got "device not accessible" because a gateway is not an instrument, and
/// moved on. Five instruments that are switched on and answering `*IDN?` all
/// day were never asked.
///
/// ⚠️ THE INTERFACE NAME IS NOT `gpib0`, AND MUST NOT BE ASSUMED. This E5810
///    answers on `gpib7` — 7 is the classic HP-IB select code and it is what
///    the unit is configured with; `gpib0,4` is refused instantly with error 3
///    while `gpib7,4` returns a 34401A. So the names are TRIED, in order, and
///    the first that links is the one this gateway uses. Its own status page
///    (http://<gw>/html/statuspage.html) prints the name it is serving under,
///    which is how this one was found.
///
/// ⚠️ AN EMPTY ADDRESS TIMES OUT, IT DOES NOT FAIL FAST. A wrong INTERFACE is
///    refused immediately, but a valid interface with no instrument at that
///    address makes the gateway wait for a device that never answers. Serially
///    that is 30 × the timeout — over a minute for one gateway, on a sweep with
///    a 30s interval. So every address is walked CONCURRENTLY, one connection
///    each, and the walk costs one timeout rather than thirty.
///
/// EACH ANSWER IS A DEVICE IN ITS OWN RIGHT, at
/// `TCPIP0::<gateway>::gpib7,<n>::INSTR` — the string VISA uses and the one
/// bench.json records.
pub const GPIB_INTERFACE_NAMES: [&str; 3] = ["gpib7", "gpib0", "hpib7"];

/// GPIB primary addresses an instrument may sit at. 0 is conventionally the
/// controller and 31 is the untalk/unlisten address, so neither is swept.
pub const GPIB_ADDRESSES: std::ops::RangeInclusive<u8> = 1..=30;

/// How long a gateway's bus reading is trusted before it is walked again.
///
/// ⚠️ A GPIB BUS IS NOT A NETWORK AND DOES NOT CHANGE EVERY THIRTY SECONDS.
/// Instruments on it are racked, cabled and switched on; one appearing is a
/// person walking into the room. Re-walking it on every sweep bought nothing
/// and cost the gateway a full bus scan twice a minute, which is most of how
/// this engine flattened an E5810. Ten minutes is far more often than the bus
/// changes and far less often than the sweep.
/// LIVENESS IS NOT AFFECTED: each instrument found becomes a device in its own
/// right and is verified by check_known_devices() on the ordinary cadence, so
/// one being switched off is still noticed within a sweep.
pub const GPIB_BUS_RESCAN_SECS: u64 = 600;

/// ── WHO IS ON THE BUS: ASK THE GATEWAY, DON'T GUESS 30 ADDRESSES.
///
/// An E5810 answers "Find" from its own Instruments page with the SICL
/// address of every listener on its bus — `gpib7,2 gpib7,4 gpib7,5 gpib7,6
/// gpib7,11 gpib7,16` on this bench — in ~0.2s, because the GATEWAY does a
/// bus-level find rather than opening a link per address. Opening links is
/// what the walk below does, and measured it is the wrong tool: an EMPTY
/// address costs the gateway 3–4s to give up on, and the bus serves one
/// transaction at a time, so four walkers queued real instruments behind
/// empty ones until their reads timed out (34401A at gpib7,5 → error 15 while
/// gpib7,3/7/8 were in flight). The 4-wide walk found 2 of 6; one at a time it
/// found all 6 but took 97s.
pub const GATEWAY_FIND_PATH: &str = "/html/instrumentspage.html?whichbutton=find&timeout=2";

/// The GPIB device names a gateway reports as present, from its Find page.
/// `None` when the gateway has no such page (not an E5810-style unit) or did
/// not answer; `Some(empty)` is a real answer — nothing is on the bus.
pub fn gateway_listeners(ip: &str) -> Option<Vec<String>> {
    let socket_addr = format!("{ip}:80").to_socket_addrs().ok()?.next()?;
    let mut stream = TcpStream::connect_timeout(&socket_addr, Duration::from_millis(800)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    stream.set_write_timeout(Some(Duration::from_secs(2))).ok()?;
    let req = format!(
        "GET {GATEWAY_FIND_PATH} HTTP/1.0\r\nHost: {ip}\r\nUser-Agent: apk-discovery\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).ok()?;
    let mut body = Vec::new();
    let _ = stream.take(256 * 1024).read_to_end(&mut body);
    parse_listeners(&String::from_utf8_lossy(&body))
}

/// The `<select name="devices">` options of an E5810 Instruments page that
/// name a GPIB listener (`gpib7,4`). The page's other entries — `COM1,488`,
/// its serial port — are not instruments on the bus.
pub fn parse_listeners(html: &str) -> Option<Vec<String>> {
    let lower = html.to_ascii_lowercase();
    let start = lower.find("name=\"devices\"")?;
    let end = lower[start..].find("</select>").map(|e| start + e).unwrap_or(lower.len());
    let mut out = Vec::new();
    for chunk in html[start..end].split("<option").skip(1) {
        let Some(gt) = chunk.find('>') else { continue };
        let name: String = chunk[gt + 1..].chars().take_while(|c| *c != '<' && *c != '\n').collect();
        let name = name.trim();
        if is_gpib_device_name(name) && !out.iter().any(|n| n == name) {
            out.push(name.to_string());
        }
    }
    // Every address listed is a bus with NOTHING powered on it — the lines
    // float and all thirty "respond". See apkaudio_visa::scanner::bus_is_dark.
    if apkaudio_visa::scanner::bus_is_dark(&out) {
        return Some(Vec::new());
    }
    Some(out)
}

/// `gpib7,4`, `hpib7,22`, `gpib0,5` — an interface and a primary address —
/// or `gpib7,30,1`: a SECONDARY address, one module in a frame (an HP 66000A
/// power-supply mainframe answers at 30 and each slot at 30,0 … 30,7).
fn is_gpib_device_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let mut parts = lower.split(',');
    let iface = parts.next().unwrap_or("");
    let addrs: Vec<&str> = parts.collect();
    (iface.starts_with("gpib") || iface.starts_with("hpib"))
        && iface[4..].chars().all(|c| c.is_ascii_digit())
        && (1..=2).contains(&addrs.len())
        && addrs.iter().all(|a| !a.is_empty() && a.chars().all(|c| c.is_ascii_digit()))
}

/// The VXI-11 device name inside a gateway resource:
/// `TCPIP0::44.44.44.222::gpib7,4::INSTR` → `gpib7,4`.
pub fn gateway_device_name(resource: &str) -> Option<&str> {
    resource.split("::").find(|part| is_gpib_device_name(part))
}

/// A listed address that would not identify (a listen-only unit such as the
/// HP 3235 answers nothing) is asked again only every GPIB_BUS_RESCAN_SECS,
/// not every pass — each miss holds the bus for seconds.
fn unidentified_asked() -> &'static Mutex<HashMap<String, u64>> {
    static ASKED: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
    ASKED.get_or_init(Default::default)
}

fn unidentified_retry_due(ip: &str, name: &str, now: u64) -> bool {
    let mut asked = unidentified_asked().lock().unwrap_or_else(|e| e.into_inner());
    let key = format!("{ip}/{name}");
    match asked.get(&key) {
        Some(&last) if now.saturating_sub(last) < GPIB_BUS_RESCAN_SECS => false,
        _ => {
            asked.insert(key, now);
            true
        }
    }
}

/// `*IDN?` each named listener, ONE AT A TIME — the bus is one bus.
fn identify_listeners(ip: &str, port: u16, names: &[String]) -> Vec<(String, ScpiInfo)> {
    let mut out = Vec::new();
    for device in names {
        match probe_vxi11_device(ip, port, device) {
            Some(info) => {
                println!("🎯 [GPIB] {} {} ({}) at {} on {}", info.make, info.model, info.serial, device, ip);
                out.push((format!("TCPIP0::{ip}::{device}::INSTR"), info));
            }
            None => {
                println!("❔ [GPIB] {device} on {ip} is listed by the gateway but did not answer *IDN? — recorded as Unknown");
                out.push((format!("TCPIP0::{ip}::{device}::INSTR"), ScpiInfo::unidentified()));
            }
        }
    }
    out
}

/// The gateways already walked, and when. Keyed by address.
fn gpib_walk_log() -> &'static Mutex<HashMap<String, u64>> {
    static WALKED: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
    WALKED.get_or_init(|| Mutex::new(HashMap::new()))
}

/// True when this gateway is due a bus walk, and records that it is being done.
fn gpib_walk_due(ip: &str, now: u64) -> bool {
    let mut log = gpib_walk_log().lock().unwrap_or_else(|e| e.into_inner());
    match log.get(ip) {
        Some(&last) if now.saturating_sub(last) < GPIB_BUS_RESCAN_SECS => false,
        _ => {
            log.insert(ip.to_string(), now);
            true
        }
    }
}

pub fn enumerate_gpib_bus(ip: &str, port: u16) -> Vec<(String, ScpiInfo)> {
    // The gateway's own list first: cheap enough to ask on every pass.
    if let Some(listeners) = gateway_listeners(ip) {
        println!("🔌 [GPIB] {} lists {} listener(s): {}", ip, listeners.len(), listeners.join(" "));
        return identify_listeners(ip, port, &listeners);
    }
    if !gpib_walk_due(ip, now_secs()) {
        return Vec::new();
    }

    // WHICH INTERFACE THIS GATEWAY SERVES UNDER, decided once against a couple
    // of addresses rather than by walking every name: a wrong name is refused
    // in milliseconds, so this costs almost nothing, and it keeps the walk
    // below to ONE name instead of three.
    let mut interface: Option<&str> = None;
    'names: for name in GPIB_INTERFACE_NAMES {
        for probe_address in [4u8, 1, 22] {
            if probe_vxi11_link_opens(ip, port, &format!("{}, {}", name, probe_address).replace(", ", ",")) {
                interface = Some(name);
                break 'names;
            }
        }
    }
    let interface = match interface {
        Some(name) => name,
        // Not a gateway, or none of the names it uses. Not an error: most
        // VXI-11 endpoints are instruments, and they have no bus.
        None => return Vec::new(),
    };

    // ⚠️ A FEW AT A TIME, NOT THIRTY. A LAN/GPIB gateway is a small embedded
    //    device with a handful of VXI-11 sessions, and one GPIB bus that every
    //    one of them has to take a turn on — thirty concurrent links is not
    //    thirty times faster, it is a denial of service against the thing being
    //    asked. Measured on an E5810: a 30-wide walk repeated every sweep left
    //    it answering pings with its web server and portmapper dead.
    //    Four is enough to hide the timeouts of empty addresses behind each
    //    other without ever asking the gateway for more than it has.
    //    AND ONE, NOT FOUR: the bus serves one transaction at a time, so a
    //    second walker only queues a real instrument behind an empty address
    //    until its read times out — see GATEWAY_FIND_PATH. This walk is the
    //    fallback for a gateway that cannot list its own bus.
    const WALKERS: usize = 1;
    let found = Arc::new(Mutex::new(Vec::new()));
    let next = Arc::new(Mutex::new(*GPIB_ADDRESSES.start()));
    let last = *GPIB_ADDRESSES.end();
    let mut walkers = Vec::new();
    for _ in 0..WALKERS {
        let ip = ip.to_string();
        let interface = interface.to_string();
        let found = Arc::clone(&found);
        let next = Arc::clone(&next);
        walkers.push(thread::spawn(move || loop {
            let primary = {
                let mut n = next.lock().unwrap_or_else(|e| e.into_inner());
                if *n > last {
                    return;
                }
                let taken = *n;
                *n += 1;
                taken
            };
            let device = format!("{},{}", interface, primary);
            if let Some(info) = probe_vxi11_device(&ip, port, &device) {
                let resource = format!("TCPIP0::{}::{}::INSTR", ip, device);
                println!(
                    "🎯 [GPIB] {} {} ({}) at {} on {}",
                    info.make, info.model, info.serial, device, ip
                );
                found.lock().unwrap_or_else(|e| e.into_inner()).push((resource, info));
            }
        }));
    }
    for walker in walkers {
        let _ = walker.join();
    }
    let mut out = Arc::try_unwrap(found)
        .map(|m| m.into_inner().unwrap_or_else(|e| e.into_inner()))
        .unwrap_or_default();
    // Threads finish in whatever order the bus answers; sort so `Dev<n>` is the
    // same instrument on every sweep.
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Does a VXI-11 link OPEN for this device name? Used to settle which interface
/// name a gateway serves under without paying for a full `*IDN?` exchange.
fn probe_vxi11_link_opens(ip: &str, port: u16, device: &str) -> bool {
    probe_vxi11_device(ip, port, device).is_some()
}

pub fn parse_arp_table() -> Vec<(String, String, String)> {
    let mut entries = Vec::new();
    if let Ok(content) = fs::read_to_string("/proc/net/arp") {
        for line in content.lines().skip(1) {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 6 {
                let ip = parts[0];
                let flags = parts[2];
                let mac = parts[3];
                let iface = parts[5];
                if flags != "0x0"
                    && !iface.starts_with("br-")
                    && !iface.starts_with("docker")
                    && !iface.starts_with("veth")
                    && iface != "lo"
                {
                    entries.push((ip.to_string(), mac.to_string(), iface.to_string()));
                }
            }
        }
    }
    entries
}

fn sweep_subnet_ports(prefix: &str, ports: &[u16]) -> Vec<String> {
    let mut handles = Vec::new();
    let responsive = Arc::new(Mutex::new(Vec::new()));

    // Chunk 1..254 into 50 concurrent worker threads
    let ips: Vec<String> = (1..255).map(|i| format!("{}{}", prefix, i)).collect();
    let chunk_size = (ips.len() + 49) / 50;

    for chunk in ips.chunks(chunk_size) {
        let chunk = chunk.to_vec();
        let responsive = Arc::clone(&responsive);
        let ports = ports.to_vec();

        let handle = thread::spawn(move || {
            for ip in chunk {
                // 1. Check UDP portmapper on port 111 (fast single packet)
                if check_vxi11_udp(&ip).is_some() {
                    let mut res = responsive.lock().unwrap();
                    if !res.contains(&ip) {
                        res.push(ip.clone());
                    }
                    continue;
                }

                // 2. Check TCP portmapper on port 111
                if check_vxi11_tcp(&ip).is_some() {
                    let mut res = responsive.lock().unwrap();
                    if !res.contains(&ip) {
                        res.push(ip.clone());
                    }
                    continue;
                }

                // 3. Check specified TCP ports
                for &port in &ports {
                    let addr_str = format!("{}:{}", ip, port);
                    if let Ok(mut addrs) = addr_str.to_socket_addrs() {
                        if let Some(socket_addr) = addrs.next() {
                            if TcpStream::connect_timeout(&socket_addr, Duration::from_millis(80)).is_ok() {
                                let mut res = responsive.lock().unwrap();
                                if !res.contains(&ip) {
                                    res.push(ip.clone());
                                }
                                break;
                            }
                        }
                    }
                }
            }
        });
        handles.push(handle);
    }

    for h in handles {
        let _ = h.join();
    }

    let res = responsive.lock().unwrap().clone();
    res
}

/// How many circling passes between two UNKNOWN-device sweeps.
///
/// THE UNKNOWN SWEEP IS THE WHOLE IDLE COST OF THIS ENGINE (PLAN-3319.01). Phase
/// 1 asks the handful of known devices; phase 2 raw-ARPs and then TCP-connects
/// six ports on every address of every candidate prefix — eleven-plus /24s,
/// ~17 000 connects, on 50 threads per prefix — and on a bench where nothing is
/// new it finds nothing, every 30 s. Known devices keep their 30 s
/// verification (their presence TTL is counted from it); a NEW device waits at
/// most `interval × every` to be found (2 min at the defaults), inside the
/// bench's five-minute trust window, and "Sweep Network Now" still sweeps at
/// once. Plug-in latency for the loud protocols is unchanged: mDNS, PTP, SAP,
/// Dante and plugin:PING are heard, not swept. `APK_DISCOVERY_UNKNOWN_EVERY=1`
/// restores a full sweep on every pass.
pub fn unknown_every() -> u64 {
    std::env::var("APK_DISCOVERY_UNKNOWN_EVERY")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(4)
        .max(1)
}

/// Whether pass `pass` (0 = the first after boot) sweeps for unknown devices.
/// The first pass always does — a fresh engine knows nothing — and so does a
/// pass the operator forced.
pub fn unknown_sweep_due(pass: u64, every: u64, forced: bool) -> bool {
    forced || pass % every.max(1) == 0
}

/// Spawns the continuous circling discovery loop.
pub fn start_circling_loop(
    tx: Sender<DiscoveryMsg>,
    interval_secs: u64,
    state: Arc<Mutex<crate::state::DiscoveryState>>,
    trigger_rx: Receiver<()>,
) {
    thread::Builder::new()
        .name("discovery-circler".to_string())
        .spawn(move || {
            let mut scanner = Scanner::new();
            println!(
                "🔄 [DISCOVERY-CIRCLER] Circling loop started! Interval: {}s",
                interval_secs
            );

            // Populate initial state from loaded cache — THE LIVE ONES ONLY.
            // See live_devices() for why the filter is the whole fix.
            {
                let mut st = state.lock().unwrap();
                st.devices = scanner.live_devices();
            }

            let every = unknown_every();
            println!("🔄 [DISCOVERY-CIRCLER] unknown-device sweep every {} pass(es)", every);
            let mut pass: u64 = 0;
            let mut forced = false;
            loop {
                let start = Instant::now();

                // "SWEEP NETWORK NOW" REVOKED ALL TRUST (the HTTP handler did
                // the shared state already): the scanner's own records go
                // unverified BEFORE this sweep, so it starts from a clean slate
                // and only what answers as itself comes back.
                let revoke = {
                    let mut st = state.lock().unwrap();
                    st.sweep_in_progress = true;
                    std::mem::take(&mut st.revoke_pending)
                };
                let revoked = if revoke {
                    let n = scanner.revoke_trust();
                    scanner.save();
                    state.lock().unwrap().devices = scanner.live_devices();
                    Some(n)
                } else {
                    None
                };

                // Phase 1: Verify previously discovered devices
                let verify_events = scanner.check_known_devices();
                for ev in verify_events {
                    let _ = tx.send(DiscoveryMsg::Scanner(ev));
                }

                // Phase 2: Sweep & scan unknown devices — not every pass; see
                // unknown_every(). A revoke is a forced sweep too: it just
                // emptied the table, and only a sweep can refill it.
                if unknown_sweep_due(pass, every, forced || revoke) {
                    let scan_events = scanner.scan_unknown();
                    for ev in scan_events {
                        let _ = tx.send(DiscoveryMsg::Scanner(ev));
                    }
                }
                pass = pass.wrapping_add(1);

                let now = now_secs();
                {
                    let mut st = state.lock().unwrap();
                    // Only what answered since trust was last revoked: a pass
                    // already in flight when "Sweep Network Now" was pressed
                    // must not put back what it verified BEFORE the press.
                    let epoch = st.trust_epoch;
                    st.devices = scanner.live_devices().into_iter().filter(|(_, d)| d.last_seen >= epoch).collect();
                    st.sweep_in_progress = false;
                    st.last_sweep_at = Some(now);
                    st.sweep_count += 1;
                    st.update_network_info();
                }
                // The hunter is told AFTER this sweep, not before: both re-ask
                // every instrument on the E5810's one GPIB bus, and measured,
                // two probers at once make each other's *IDN? time out — the
                // hunter's rescan lost all six gateway instruments that way.
                if let Some(n) = revoked {
                    let _ = tx.send(DiscoveryMsg::TrustRevoked(n));
                }

                let elapsed = start.elapsed();
                let sleep_duration = if elapsed < Duration::from_secs(interval_secs) {
                    Duration::from_secs(interval_secs) - elapsed
                } else {
                    Duration::from_secs(1)
                };

                // Wait for interval OR immediate trigger from HTTP POST /api/scan,
                // and a trigger is a full sweep whatever pass it lands on.
                forced = trigger_rx.recv_timeout(sleep_duration).is_ok();
            }
        })
        .expect("spawn discovery-circler");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The unknown sweep runs on the first pass, every `every`-th after it,
    /// and whenever the operator forces one — never skipped when asked for.
    #[test]
    fn the_unknown_sweep_runs_first_every_nth_and_when_forced() {
        let due: Vec<bool> = (0..9).map(|p| unknown_sweep_due(p, 4, false)).collect();
        assert_eq!(due, vec![true, false, false, false, true, false, false, false, true]);
        assert!(unknown_sweep_due(3, 4, true), "a forced pass sweeps");
        assert!((0..5).all(|p| unknown_sweep_due(p, 1, false)), "every=1 is the old behaviour");
        assert!(unknown_sweep_due(7, 0, false), "every=0 is clamped to 1, never a divide by zero");
    }

    /// The engine's family is the knowledge base's, as the hunter's is.
    #[test]
    fn test_device_family_comes_from_the_knowledge_base() {
        assert_eq!(device_family("4263A", "HEWLETT-PACKARD"), "LCR");
        assert_eq!(device_family("54641D", "AGILENT TECHNOLOGIES"), "Oscilloscope");
        assert_eq!(device_family("34401A", "HEWLETT-PACKARD"), "DMM");
        assert_eq!(device_family("33220A", "Agilent Technologies"), "Generator");
        assert_eq!(device_family("33210A", "Agilent Technologies"), "Generator");
        // Not in the table: the heuristic still answers.
        assert_eq!(device_family("E5810", "Agilent"), "Gateway");
    }

    #[test]
    fn test_infer_family() {
        assert_eq!(infer_family("33220A", "Agilent"), "Generator");
        assert_eq!(infer_family("33250A", "Agilent"), "Generator");
        assert_eq!(infer_family("E5810", "Agilent"), "Gateway");
        assert_eq!(infer_family("34401A", "HP"), "Multimeter");
        assert_eq!(infer_family("DSO-X 2002A", "Keysight"), "Scope");
        assert_eq!(infer_family("E3631A", "Agilent"), "PowerSupply");
        assert_eq!(infer_family("N9340B", "Agilent"), "Spectrum");
        assert_eq!(infer_family("N9340B", "Keysight Technologies"), "Spectrum");
    }

    /// The burial loop, pinned shut. An offline device must NOT be handed to
    /// the live map, because the patrol buries what is in that map and the
    /// next sweep used to put it straight back — six retained topics erased
    /// every thirty seconds, for ever, over a device that was simply off.
    #[test]
    fn test_offline_devices_do_not_re_enter_the_live_map() {
        let mut scanner = Scanner {
            known_devices: HashMap::new(),
            storage_path: PathBuf::from("/tmp/test_live_devices.json"),
        };
        let make = |id: &str, ip: &str, online: bool| DiscoveredDevice {
            id: id.to_string(),
            ip: ip.to_string(),
            port: 5025,
            protocol: "visa".to_string(),
            family: "Spectrum".to_string(),
            make: "Agilent".to_string(),
            model: "N9340B".to_string(),
            serial: id.to_string(),
            firmware: "A.02.05".to_string(),
            raw_idn: String::new(),
            resource: format!("TCPIP0::{ip}::INSTR"),
            status: if online { "identified" } else { "offline" }.to_string(),
            is_online: online,
            first_seen: 100,
            last_seen: 100,
            ..Default::default()
        };
        let here = make("answering", "44.44.44.66", true);
        let gone = make("switched-off", "44.44.44.33", false);
        scanner.known_devices.insert(here.id.clone(), here);
        scanner.known_devices.insert(gone.id.clone(), gone);

        let live = scanner.live_devices_at(100);
        assert_eq!(live.len(), 1, "only the answering device is live");
        assert!(live.contains_key("answering"));
        assert!(
            !live.contains_key("switched-off"),
            "an offline device in the live map is a device the patrol will bury again"
        );
        // AND IT IS STILL REMEMBERED. The filter must not delete the memory —
        // that map is what re-probes it, and what lets it come back by itself.
        assert_eq!(scanner.known_devices.len(), 2);
    }

    /// Nothing is invented at construction. An engine that seeds devices is
    /// reporting its source code rather than the network.
    #[test]
    fn test_scanner_invents_no_devices() {
        let mut scanner = Scanner {
            known_devices: HashMap::new(),
            storage_path: PathBuf::from("/tmp/test_no_such_cache_file.json"),
        };
        scanner.load();
        assert!(
            scanner.known_devices.is_empty(),
            "load() with no cache on disk must leave the map empty, got {:?}",
            scanner.known_devices.keys().collect::<Vec<_>>()
        );
    }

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

    /// The E5810's own Instruments page, as it answered on this bench: the
    /// six GPIB listeners come back, its serial port does not.
    #[test]
    fn test_parse_listeners_reads_the_e5810_find_page() {
        let html = r#"<form method="GET" name="deviceform">
                           <select name="devices" size="14">
                       <option style="font-family:monospace">COM1,488
                       <option style="font-family:monospace">gpib7,2
                       <option style="font-family:monospace">gpib7,4
                       <option style="font-family:monospace">gpib7,5
                       <option style="font-family:monospace">gpib7,6
                       <option style="font-family:monospace">gpib7,11
                       <option style="font-family:monospace">gpib7,16
                           </select>
                 <input type="text" size="4" maxlength="4" name="timeout" value="2">"#;
        assert_eq!(
            parse_listeners(html).unwrap(),
            ["gpib7,2", "gpib7,4", "gpib7,5", "gpib7,6", "gpib7,11", "gpib7,16"]
        );
    }

    /// Thirty listeners is a dark bus, not thirty instruments.
    #[test]
    fn test_every_address_listed_means_nothing_is_on() {
        let options: String = (0..=30).filter(|a| *a != 21)
            .map(|a| format!("<option style=\"font-family:monospace\">gpib7,{a}\n")).collect();
        let html = format!(r#"<select name="devices" size="14"><option>COM1,488
{options}</select>"#);
        assert_eq!(parse_listeners(&html), Some(vec![]));
    }

    #[test]
    fn test_an_empty_bus_is_an_answer_and_a_foreign_page_is_not() {
        assert_eq!(parse_listeners(r#"<select name="devices" size="14"></select>"#), Some(vec![]));
        assert_eq!(parse_listeners("<html><title>not a gateway</title></html>"), None);
    }

    #[test]
    fn test_a_frame_s_secondary_addresses_are_device_names() {
        assert_eq!(gateway_device_name("TCPIP0::44.44.44.222::gpib7,30,1::INSTR"), Some("gpib7,30,1"));
        let html = "<select name=\"devices\"><option>COM1,488\n<option>gpib7,4\n<option>gpib7,30,0\n<option>gpib7,30,7\n</select>";
        assert_eq!(parse_listeners(html).unwrap(), vec!["gpib7,4", "gpib7,30,0", "gpib7,30,7"]);
        assert!(!is_gpib_device_name("gpib7,30,1,2"));
        assert!(!is_gpib_device_name("gpib7,,1"));
    }

    /// Listed on the bus, silent to `*IDN?`: a device named Unknown, alive
    /// while the gateway lists it, replaced by what it says when it answers.
    #[test]
    fn test_a_listed_address_that_will_not_identify_is_an_unknown_device() {
        let mut sc = scanner_at("/tmp/apk-test-unidentified.json");
        let gw = "44.44.44.222";
        let r = "TCPIP0::44.44.44.222::gpib7,30,1::INSTR";
        let t0 = 1_000_000;
        let listed = |_: &str| Some(vec!["gpib7,30,1".to_string()]);
        let silent = |_: &str, _: u16, _: &str| None;

        // Found through the gateway's Find with a known gateway on the list.
        sc.reconcile_or_insert_device(idn_of("HEWLETT-PACKARD", "34401A", "0"), gw, 1024, "TCPIP0::44.44.44.222::gpib7,4::INSTR", "", t0);
        sc.check_known_devices_with(t0, &HashMap::new(), &listed, &silent);
        let unknown: Vec<_> = sc.known_devices.values().filter(|d| d.resource == r).cloned().collect();
        assert_eq!(unknown.len(), 1, "the silent listener is on the list");
        assert!(unknown[0].is_unidentified() && unknown[0].is_online);
        assert_eq!(unknown[0].status, "unidentified");

        // Still listed, still silent, well past the TTL: still present.
        let later = t0 + VERIFIED_TTL_SECS * 3;
        sc.check_known_devices_with(later, &HashMap::new(), &listed, &silent);
        assert!(sc.known_devices.values().any(|d| d.resource == r && d.is_online));

        // A busy known instrument does not grow an Unknown twin.
        let twin = sc.reconcile_or_insert_device(ScpiInfo::unidentified(), gw, 1024, "TCPIP0::44.44.44.222::gpib7,4::INSTR", "", later);
        assert_eq!(twin.model, "34401A");

        // It answers: the Unknown is gone and the power supply is there.
        let answers = |_: &str, _: u16, _: &str| Some(idn_of("HEWLETT-PACKARD", "66312A", "US12345678"));
        sc.check_known_devices_with(later + GPIB_BUS_RESCAN_SECS, &HashMap::new(), &listed, &answers);
        let at: Vec<_> = sc.known_devices.values().filter(|d| d.resource == r).collect();
        assert_eq!(at.len(), 1);
        assert_eq!(at[0].model, "66312A");
        assert!(!at[0].is_unidentified());

        // Unplugged from the bus: absent, like any instrument.
        let empty = |_: &str| Some(Vec::new());
        sc.check_known_devices_with(later + GPIB_BUS_RESCAN_SECS + 1, &HashMap::new(), &empty, &silent);
        assert!(!sc.known_devices.values().any(|d| d.resource == r && d.is_online));
    }

    #[test]
    fn test_gateway_device_name() {
        assert_eq!(gateway_device_name("TCPIP0::44.44.44.222::gpib7,4::INSTR"), Some("gpib7,4"));
        assert_eq!(gateway_device_name("TCPIP::44.44.44.222::gpib7,16::INSTR"), Some("gpib7,16"));
        assert_eq!(gateway_device_name("TCPIP0::44.44.44.33::5025::SOCKET"), None);
        assert_eq!(gateway_device_name("TCPIP0::44.44.44.66::inst0::INSTR"), None);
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

    /// A gateway's bus is walked once and then left alone for a good while —
    /// the guard that stops a sweep cadence turning into a bus scan every 30s.
    #[test]
    fn test_gpib_bus_is_not_rewalked_every_sweep() {
        let gw = "203.0.113.7";           // TEST-NET-3; nothing is contacted.
        let t0 = 1_000_000u64;
        assert!(gpib_walk_due(gw, t0), "never walked before, so it is due");
        assert!(!gpib_walk_due(gw, t0 + 30), "a sweep later it is NOT due again");
        assert!(
            !gpib_walk_due(gw, t0 + GPIB_BUS_RESCAN_SECS - 1),
            "still inside the window"
        );
        assert!(
            gpib_walk_due(gw, t0 + GPIB_BUS_RESCAN_SECS),
            "and due again once the window has passed"
        );
        // A different gateway has its own clock.
        assert!(gpib_walk_due("203.0.113.8", t0 + 1));
    }

    /// The device name a GPIB address is addressed by, and the resource string
    /// it becomes. These two strings are what VISA and bench.json both use, so
    /// they are worth pinning.
    #[test]
    fn test_gpib_device_and_resource_naming() {
        assert_eq!(gpib_device_name(22), "gpib0,22");
        // The interface name is not assumed — this bench's E5810 serves gpib7,
        // and the list is tried in order with the first that links winning.
        assert_eq!(GPIB_INTERFACE_NAMES[0], "gpib7");
        assert!(GPIB_INTERFACE_NAMES.contains(&"gpib0"));
        // 0 is the controller and 31 is untalk/unlisten; neither is an instrument.
        assert_eq!(*GPIB_ADDRESSES.start(), 1);
        assert_eq!(*GPIB_ADDRESSES.end(), 30);
    }

    // ── IT SHOULD NOT TRUST ANYTHING ─────────────────────────────────────────

    fn scanner_at(path: &str) -> Scanner {
        Scanner { known_devices: HashMap::new(), storage_path: PathBuf::from(path) }
    }

    fn idn_of(make: &str, model: &str, serial: &str) -> ScpiInfo {
        ScpiInfo {
            make: make.to_string(),
            model: model.to_string(),
            serial: serial.to_string(),
            firmware: "1.0".to_string(),
            raw_idn: format!("{make},{model},{serial},1.0"),
            family: infer_family(model, make),
        }
    }

    fn agilent_33210a() -> ScpiInfo {
        idn_of("Agilent Technologies", "33210A", "MY48000299")
    }

    fn no_listers(_: &str) -> Option<Vec<String>> {
        None
    }

    /// DHCP moved the 33210A .155 → .152 and a Google Cast group took .155.
    /// At .155 nothing answers `*IDN?`, so it is NOT there — and the sweep's
    /// reconcile-by-serial files it at .152 with the new resource.
    #[test]
    fn test_moved_instrument_goes_offline_at_the_old_ip_and_relocates() {
        let mut sc = scanner_at("/tmp/test_moved_instrument.json");
        let t0 = 10_000;
        sc.reconcile_or_insert_device(agilent_33210a(), "44.44.44.155", 5025, "TCPIP0::44.44.44.155::5025::SOCKET", "00:30:d3:0a:be:d9", t0);

        let arp: HashMap<String, String> =
            [("44.44.44.155".to_string(), "f4:f5:d8:00:00:01".to_string())].into();
        let nothing = |_: &str, _: u16, _: &str| None;
        let events = sc.check_known_devices_with(t0 + 30, &arp, &no_listers, &nothing);
        assert!(events.iter().any(|e| matches!(e, ScannerEvent::DeviceOffline(d) if d.serial == "MY48000299")));
        assert!(sc.live_devices_at(t0 + 30).is_empty(), "not online at .155 any more");

        // The sweep finds it at .152.
        let moved = sc.reconcile_or_insert_device(agilent_33210a(), "44.44.44.152", 5025, "TCPIP0::44.44.44.152::5025::SOCKET", "00:30:d3:0a:be:d9", t0 + 40);
        assert_eq!(sc.known_devices.len(), 1, "one instrument, one record");
        assert_eq!(moved.ip, "44.44.44.152");
        assert_eq!(moved.resource, "TCPIP0::44.44.44.152::5025::SOCKET");
        let live = sc.live_devices_at(t0 + 40);
        assert_eq!(live.len(), 1);
        assert!(live.values().all(|d| d.ip == "44.44.44.152"));
    }

    /// A DIFFERENT INSTRUMENT ANSWERING IS NOT A VERIFICATION. The old record
    /// goes offline; the one that answered is recorded as itself.
    #[test]
    fn test_a_different_instrument_at_a_known_ip_does_not_verify_the_old_one() {
        let mut sc = scanner_at("/tmp/test_other_instrument.json");
        let t0 = 10_000;
        sc.reconcile_or_insert_device(agilent_33210a(), "44.44.44.152", 5025, "TCPIP0::44.44.44.152::5025::SOCKET", "", t0);
        let other = |_: &str, _: u16, _: &str| Some(idn_of("Agilent Technologies", "33220A", "MY44044028"));
        let events = sc.check_known_devices_with(t0 + 30, &HashMap::new(), &no_listers, &other);

        assert!(!events.iter().any(|e| matches!(e, ScannerEvent::DeviceVerified(d) if d.serial == "MY48000299")));
        assert!(!sc.known_devices["33210a-my48000299"].is_online);
        assert!(events.iter().any(|e| matches!(e, ScannerEvent::DeviceDiscovered(d) if d.serial == "MY44044028")));
        let live = sc.live_devices_at(t0 + 30);
        assert_eq!(live.len(), 1);
        assert!(live.contains_key("33220a-my44044028"));

        // And the same instrument answering IS a verification.
        let same = |_: &str, _: u16, _: &str| Some(agilent_33210a());
        let mut sc = scanner_at("/tmp/test_same_instrument.json");
        sc.reconcile_or_insert_device(agilent_33210a(), "44.44.44.152", 5025, "TCPIP0::44.44.44.152::5025::SOCKET", "", t0);
        let events = sc.check_known_devices_with(t0 + 30, &HashMap::new(), &no_listers, &same);
        assert!(matches!(&events[..], [ScannerEvent::DeviceVerified(d)] if d.last_seen == t0 + 30));
    }

    /// A serial-less GPIB instrument is who its gateway lists AND what that
    /// name answers: a 34401A swapped for a 54641D at gpib7,4 is not the 34401A.
    #[test]
    fn test_gateway_listing_needs_the_same_model_to_reidentify() {
        let mut sc = scanner_at("/tmp/test_gateway_reidentify.json");
        let t0 = 10_000;
        let r = "TCPIP0::44.44.44.222::gpib7,4::INSTR";
        sc.reconcile_or_insert_device(idn_of("HEWLETT-PACKARD", "34401A", "0"), "44.44.44.222", 1024, r, "", t0);
        sc.known_devices.values_mut().for_each(|d| d.is_online = false); // e.g. loaded from disk
        let listed = |_: &str| Some(vec!["gpib7,4".to_string()]);
        let scope = |_: &str, _: u16, _: &str| Some(idn_of("AGILENT TECHNOLOGIES", "54641D", "0"));
        sc.check_known_devices_with(t0 + 30, &HashMap::new(), &listed, &scope);
        assert!(!sc.known_devices["34401a-tcpip0-44-44-44-222-gpib7-4-instr"].is_online);
        assert!(sc.known_devices["54641d-tcpip0-44-44-44-222-gpib7-4-instr"].is_online);
        assert_eq!(sc.live_devices_at(t0 + 30).len(), 1);
    }

    /// Nothing off disk is online: the cache is where to look, not what is there.
    #[test]
    fn test_the_cache_loads_as_unverified() {
        let path = std::env::temp_dir().join(format!("apk_cache_unverified_{}.json", std::process::id()));
        let mut sc = scanner_at(path.to_str().unwrap());
        sc.reconcile_or_insert_device(agilent_33210a(), "44.44.44.155", 5025, "TCPIP0::44.44.44.155::5025::SOCKET", "", now_secs());
        sc.save();
        let mut reloaded = scanner_at(path.to_str().unwrap());
        reloaded.load();
        let _ = fs::remove_file(&path);
        assert_eq!(reloaded.known_devices.len(), 1, "remembered, as a hint");
        let d = &reloaded.known_devices["33210a-my48000299"];
        assert!(!d.is_online);
        assert_eq!(d.status, "unverified");
        assert!(reloaded.live_devices().is_empty(), "nothing loaded is live until it answers as itself");
    }

    /// THE FIVE-MINUTE RULE. A gateway instrument refreshed by its listing
    /// alone still has to answer `*IDN?` within the TTL, or it decays.
    #[test]
    fn test_a_finding_decays_after_verified_ttl() {
        let mut sc = scanner_at("/tmp/test_decay.json");
        let t0 = 10_000;
        let r = "TCPIP0::44.44.44.222::gpib7,4::INSTR";
        sc.reconcile_or_insert_device(idn_of("HEWLETT-PACKARD", "34401A", "0"), "44.44.44.222", 1024, r, "", t0);
        assert_eq!(sc.live_devices_at(t0 + VERIFIED_TTL_SECS).len(), 1, "trusted up to the TTL");
        assert!(sc.live_devices_at(t0 + VERIFIED_TTL_SECS + 1).is_empty(), "and not a second past it");

        let listed = |_: &str| Some(vec!["gpib7,4".to_string()]);
        let silent = |_: &str, _: u16, _: &str| None;
        // Listed, recently identified: refreshed without a bus exchange.
        sc.check_known_devices_with(t0 + 100, &HashMap::new(), &listed, &silent);
        assert_eq!(sc.known_devices.values().next().unwrap().last_seen, t0 + 100);
        // Due a re-identify that gets no answer: NOT refreshed...
        sc.check_known_devices_with(t0 + 200, &HashMap::new(), &listed, &silent);
        assert_eq!(sc.known_devices.values().next().unwrap().last_seen, t0 + 100);
        assert_eq!(sc.live_devices_at(t0 + 200).len(), 1, "...not condemned yet either");
        // ...and five minutes after the last verification it is history.
        let events = sc.check_known_devices_with(t0 + 100 + VERIFIED_TTL_SECS + 1, &HashMap::new(), &listed, &silent);
        assert!(matches!(&events[..], [ScannerEvent::DeviceOffline(_)]));
        assert!(sc.live_devices_at(t0 + 100 + VERIFIED_TTL_SECS + 1).is_empty());
    }

    #[test]
    fn test_identity_matches() {
        let mut dev = DiscoveredDevice { make: "HEWLETT-PACKARD".into(), model: "34401A".into(), serial: "0".into(), mac: "00:30:d3:00:00:01".into(), ..Default::default() };
        let hp = idn_of("HEWLETT-PACKARD", "34401A", "0");
        assert!(identity_matches(&dev, &hp, Some("00:30:d3:00:00:01")));
        assert!(identity_matches(&dev, &hp, None), "no ARP entry is no contradiction");
        assert!(!identity_matches(&dev, &hp, Some("00:30:d3:00:00:02")), "same model, another box");
        dev.serial = "MY48000299".into();
        assert!(!identity_matches(&dev, &hp, None));
        assert!(identity_matches(&dev, &agilent_33210a(), Some("aa:bb:cc:dd:ee:ff")), "a usable serial decides alone");
    }

    /// The scanner's half of "Sweep Network Now": every record unverified,
    /// kept as a hint, and back only when it answers as itself.
    #[test]
    fn test_revoke_trust_leaves_nothing_live_until_reverified() {
        let mut sc = scanner_at("/tmp/test_revoke_trust.json");
        let t0 = 10_000;
        sc.reconcile_or_insert_device(agilent_33210a(), "44.44.44.152", 5025, "TCPIP0::44.44.44.152::5025::SOCKET", "", t0);
        assert_eq!(sc.revoke_trust(), 1);
        assert!(sc.live_devices_at(t0).is_empty());
        assert_eq!(sc.known_devices["33210a-my48000299"].status, "unverified");
        let same = |_: &str, _: u16, _: &str| Some(agilent_33210a());
        sc.check_known_devices_with(t0 + 1, &HashMap::new(), &no_listers, &same);
        assert_eq!(sc.live_devices_at(t0 + 1).len(), 1);
    }
}
