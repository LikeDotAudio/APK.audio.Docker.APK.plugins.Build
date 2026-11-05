// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The Scanner: its cache file on disk and the live view of it.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::state::now_secs;

use super::device::DiscoveredDevice;
use super::gpib::walk::{gpib_walk_log, unidentified_asked};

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
    pub(in crate::scanner) storage_path: PathBuf,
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

    pub(in crate::scanner) fn load(&mut self) {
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
        //     `network` column, and the old `check.sh inventory-networks` lane
        //     refused a row whose address is outside the network beside it —
        //     which is what that job looks like when it is done in the place
        //     that owns it. (That lane is retired; nothing checks it now.)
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
            // A LISTED Unknown is not answering, and it is still on the bus
            // NOW: carried (offline, status `listed`) so the page can say so.
            .filter(|(_, d)| d.verified_now(now) || d.listed_now(now))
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

    pub(in crate::scanner) fn save(&self) {
        if let Ok(data) = serde_json::to_string_pretty(&self.known_devices) {
            let _ = fs::write(&self.storage_path, data);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scanner::test_support::{agilent_33210a, no_listers, scanner_at};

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
