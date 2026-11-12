# Delivery — DISCOVERY.Engine

← [Wiki home](../README.md)

## Built

`Docker/Dockerfile`, context the monorepo root, trimmed by the root `.dockerignore`.

- Stage `build` (`rust:1.94-bookworm`): copies the workspace and every member crate, runs `cargo build --release --locked --bins --keep-going [-p $PLUGIN]`, records failed crates in `/out/FAILED` and replaces their binaries with "not built" stubs.
- Stage `bench`: the build stage, for tests in the image.
- Stage `plugins` (`debian:bookworm-slim`): the binaries in `/usr/local/bin`, `setcap` on `apk-milan`, `apk-ptp`, `apk-discovery-engine`, `apk-aes67`, `apk-ping`. Image `apk-plugins:local`.

`Docker/Dockerfile.python`, same context — the Python plugins' image `apk-plugins-python:local` (LOOSE-bluetooth-no-runtime): `debian:bookworm-slim` + `python3`, `python3-paho-mqtt`, `RUNNER/python` (`apk_plugin_runner`, `apk_plugin_api`), `contracts/python`, `PLUGINS/` whole, all at their checkout paths under `/src`, and `RUNNER/python/apk_plugin_health.py` as `/usr/local/bin/apk-plugin-health`. No cargo: it builds in seconds and independently of `apk-plugins:local`. Service `plugins-python-image` (profile `build`) builds it; plugins reach it through `plugin-base.yml`'s `plugin-host-python`.

```bash
docker compose -f 'PODS/POD.THICK/DISCOVERY.Engine/Docker/docker-compose.yml' --profile build build   # from the root
PODS/POD.manager/MANAGER.Docktor/K8/up-stack.sh DISCOVERY.Engine                                     # build + mount
```

## Runs

`APK-Discovery-Engine` (host network, `:8120`; Docker through DockTor on the bus, so DockTor must be up) under `COMPOSE_PROFILES=discovery`; every plugin container from the same image (Python ones from `apk-plugins-python:local`) under its own profile. On the bench: `http://127.0.0.1:8120/`. There is no public URL.

## Tested

```bash
SRC/check.sh    # the repo's gate, all of the below plus the volume and include checks
cd SRC
cargo test -p apk-discovery-engine -p apk-plugin-runner          # 137 + 70 (2026-10-31)
python3 RUNNER/python/check-api-shape.py
python3 -m unittest discover -s RUNNER/python -p 'test_*.py'   # 26 (2026-10-31): the Python runner and panel book against the Rust sources and RUNNER/vectors/panels.json
```

`K8/naming.sh` runs `K8/plugin-includes.sh`, which fails when the `include:` list and the `PLUGINS/` folders disagree or an included service has no profile. `python3 .apk.scripts/smoke.py PODS/POD.THICK/DISCOVERY.Engine` (root) checks the repo is pushed and each plugin container is up — [SMOKE.md](../%F0%9F%A7%A9Manual%20and%20Artifacts/SMOKE.md).

## Not automated

- No CI builds the image or runs the tests — kept by design (PRINCIPLES): the repo cannot build alone, so its gate is `SRC/check.sh`, run by hand before a push; the pre-build gates (`K8/test-gates.sh`) do not cover this workspace.
- `--keep-going` means a broken plugin crate does not fail the build; read `/usr/local/bin/FAILED` in the image.
- `check-api-shape.py` runs by hand here (in `SRC/check.sh`) and in every plugin repo's plugin-ci.yml step 3.

## Delivered 2026-11-04: one status page, the SDK look, the image builds again

- `status.html` and the OS window's copy had drifted ~1,450 lines apart; a three-way merge (base `8c25094`) put both sides here and the OS copy is now generated (`.apk.scripts/sync_discovery_page.py`, lane `discoverypage`, 13 tests).
- The 900-line inline heatmap and the table kit are linked and served (`routes/assets.rs`); colours come from the brand/state tokens; the last 16 raw tables draw through APKTable; no second brand bar inside an OS window.
- `Docker/Dockerfile` copies `contracts/problems` (`problems.rs` `include_str!`s it) — without it no image of this workspace built.
- Verified: `cargo test` 181 passed; image built and mounted; `:8120` and `/discovery/` serve the page and its four files; headless, 65 tables drawn standalone and in an OS window (1080×700).

## Delivered 2026-10-31: portable file names (no `:` `|` or case twins)

- The monorepo now checks out on Windows and macOS: no tracked name holds `<>:"|?*`, a trailing dot or space, a device name or a case-only twin. Colon folders became dot folders (the POD.x convention).
- `SRC/members/PLUGIN.APPLETV` and `PLUGIN.CHROMECAST` re-pointed at `SRC/Discovery.AppleTV` / `SRC/Discovery.ChromeCast` (the plugin folders lost their colon); comments naming `ORCHESTRATOR.hunter.VISA` follow.
- Verified: `cargo check -p apkaudio-appletv -p apkaudio-chromecast`.
- Reaching a running node needs `up-stack.sh DISCOVERY.Engine` (the image still carries the old names until rebuilt).

## Delivered from the 2026-10-30 audit

- **Engine links the catalogue, not the VISA driver** — `ENGINE/Cargo.toml` depends on `apkaudio-known-devices` (INSTRUMENTS `_komand`) instead of `apkaudio-visa`; `scanner/idn.rs` `catalogue_kind` parses `KNOWN_DEVICES_JSON` once; `bus_is_dark` (+ `DARK_BUS_LISTENERS`) moved into `scanner/gpib/gateway.rs` with a test. Verified: `cargo test -p apk-discovery-engine` (135), and `docker build … --target plugins` (46 binaries built, 0 stubbed).
- **Topic roots from the contract** — new `ENGINE/src/bus_topics.rs` builds `PROTOCOLS`, `DISCOVERY`, device/presence prefixes and `ALL_MODULE_API` from `apkaudio_contracts::topics` / `baremetal_io`; `capture.rs`, `midi_bus.rs`, `ravenna_bus.rs`, `ptp_bus.rs`, `visa_bus.rs`, `ping.rs`, `dante/topics.rs`, `reporter.rs`, `http_server/routes/visa.rs`, the patrol and the graveyard take their roots from it, and `launcher/docker/bus.rs` uses W01's `container_manager_docker_request` / `_reply_wildcard`. No topic root is spelled in non-test engine code; `the_roots_are_the_contracts_and_the_wire_is_unchanged` pins the wire.
- **A gate for this repo** — `SRC/check.sh`: engine + runner `cargo test`, the Python runner tests, `check-api-shape.py`, plugin-base vs plugin-volumes declarations, and DockTor's `K8/plugin-includes.sh`. A `.github/workflows` here is kept out by design (the repo cannot build alone; PRINCIPLES "Kept by design"). On 2026-10-30 the last step reports PLUGIN.SNMP not in `members` — another session's in-flight PLUGIN.SNMP change, not this repo's.
- **The docker.sock fallback stated** — README says it is the one bare-host exception; the engine logs `🐳 Docker: …` at start-up with the path it took (`launcher/docker/socket.rs` `route`).
- **Members and [patch] tables** — Kept by design: `.apk.scripts/plugin_standalone.py`'s rationale, written down in PRINCIPLES.
- **Foundation: one MQTT session constructor** (`RUNNER/src/session.rs`) — `Session::new(token, role)…connect()/spawn_drained()`, credentials from `broker_auth`, `broker_backoff` pacing (`session::paced`), optional retained last will, packet ceiling, and per-node/per-process client ids. Dogfooded by the runner's session, the presence session, `republish::publisher` and the engine's reporter and DockTor transport (which also takes `APK_DOCKER_BUS_MQTT_USERNAME`/`_PASSWORD`, passed through `Docker/docker-compose.yml`, for W06's operator ACL). For the ~45 plugin/worker crates in the plugin image and POD.workers.
- **Foundation: unkept statements** (`RUNNER/src/unkept.rs`) — `say`, `try_say`, `forget`, `restate` (any `{topic: payload}` map or list), `report`, `report_first`, `publications_of`: the twelve private copies' semantics, one copy.
- **Foundation: the worker job loop** (`RUNNER/src/jobs.rs`) — `JobWorker` / `run_job_agent`, `JobLane`, `failure`, `job_id_of`: the seven workers' loop with the job off the session thread. Tests moved with it.
- **Foundation: Python panel builder** (`RUNNER/python/apk_plugin_panels.py`) — the `panels.rs` `Book` in Python, wired into `apk_plugin_runner.main(…, panels=[family])`; `RUNNER/vectors/panels.json` is run by `panels.rs` `the_shared_vectors_hold` and `test_apk_plugin_panels.py`. In the Python plugin image (`apk-plugins-python:local`, verified by `docker build` + import).
- **Foundation: shared plugin volumes** — `Docker/plugin-volumes.yml` declares `apk-audio-logs` + `mac-lookup-cache` once; a plugin stack `include:`s it instead of repeating them (checked: DNSSD in that form renders `docker compose config` byte-identical; the aggregator still parses). plugin-ci.yml copies it beside plugin-base.yml when the SDK carries it.
- **LIB members on the `members/` scheme** (IMPROVEMENTS #1, LIB half) — `SRC/members/LIB.{EMBER,MQTT,SNMP}` links and member spellings, LIB.SMPTE2138 out of the workspace (no consumer), so `protobuf-compiler` left the build stage. Landed with W03's standalone manifests, committed in each LIB repo the same step. DATA.ESP32/NETWORK remain (waiting on P06).
- **PLUGIN.SNMP in the plugin image** — member `members/PLUGIN.SNMP`, net-snmp `snmp` in the runtime stage, `/var/lib/apkaudio/snmp`, the MIB fixtures at `/opt/apk/mib/` (P03's hunks, landed here).
- **SOUNDCARD sibling patched local** — `[patch."…/APK.audio.Docker.PLUGIN.audio.SOUNDCARD_TO_WEBRTC"] apkaudio-soundcard-to-webrtc = members/PLUGIN.SOUNDCARD_IN`, so the image no longer fetches a private repo for `apkaudio-webrtc-to-soundcard` (P01 handoff).
- **Cargo.lock settled** — regenerated offline (`cargo metadata --offline`): SNMP, LIB standalone, apkaudio-ocabin, soundcard-to-webrtc path, contracts 0.2.0, aes70 0.2.0, PRINTERS dev-dep; no `git` source left in the lock.
- **PLUGIN.PING's Device vector, read** — `ENGINE/src/ping.rs` `the_plugins_device_vector_is_what_this_reads` loads `members/PLUGIN.PING/vectors/device_document.json` and checks `classify` against its example and its declared keys (`READS`); module doc says `Device/{id}` (P03 handoff).
- **SERIAL_COM launcher key held to the plugin's label** — `the_launcher_key_is_the_plugins_own_label` reads `audio.apk.launcher` from PLUGIN.SERIAL_COM's compose (P05 handoff; a const kept because statics and match arms name it).
- **`apk_plugin_runner::health_check()`** — the healthcheck as a library function; `apk-plugin-health` is one line on it, and so can each own-workspace worker's (P08 handoff).
- **BM-02 Engine sessions carry credentials** (from the SDK/contracts audit) — the reporter and DockTor sessions are built by `session::Session`, which sets `broker_auth::credentials()`.
- **BM-06 Discovery topics through the contract** (from the SDK/contracts audit) — engine presence via `topics::discovery` (`bus_topics::discovery_topic`), the engine's own leaves via `topics::discovery_engine` / `discovery_lifecycle` / `discovery_death`, ContainerManager via `container_manager_docker_*`. Those three families are root contracts 721bc6468; the engine compiles and tests green against it.
- **SC-02/RP-15 Panels through `guiPanels`** (from the SDK/contracts audit) — `panels.rs` publishes at `topics::gui_panels(key)`, reads back `gui_panels_wildcard()`, roots devices at `topics::protocols(token, ["Device"])`; the Python twin uses `apkaudio_contracts.families` (`guiPanels`, `protocols`) wherever contracts/python is importable and the literal only where it is not (the SDK ships runner/ alone — the rule apk_plugin_api.py states), both pinned by `test_apk_plugin_panels.py`.

- **`Session::credentials(Option<(user, pass)>)`** — a second identity on a runner session (`None` = anonymous) instead of `broker_auth`'s; the engine's DockTor transport uses it for the operator identity, and PLUGIN.MACHINE's ear can (P04 handoff).
- **PLUGIN.PLAYSTATION on the dot convention** — `SRC/members/PLUGIN.PLAYSTATION` now links `SRC/Discovery.PlayStation`, landed in one step with that repo's folder rename (P04 handoff).
- **Lock also carries** apkaudio-machine 0.2.0, apkaudio-ravenna 0.2.0, apkaudio-midi/osc/visa/ptp without pyo3, apkaudio-mib (PLUGIN.SNMP) — the peers' committed manifests.
- **`apkaudio-snmp` patched local** (0181a3f) — `[patch]` (regenerated by `plugin_standalone.py`) resolves PLUGIN.SNMP's and PLUGIN.TRENDNET's `apkaudio-snmp` git dependency to `members/LIB.SNMP`; the lock carries no git source for it. Closes the P03 handoff.

- **DATA members on the `members/` scheme** (IMPROVEMENTS #1, DATA half) — `SRC/members/DATA.{ESP32,NETWORK}` links and spellings, plus `[patch."…/APK.plugin.modules.ESP32"] apkaudio-ocabin = members/DATA.ESP32/ocabin`, landed with P06's standalone manifests (committed in DATA.ESP32 / DATA.NETWORK the same step). The Dockerfile already COPYs only `DATA.*/SRC`, which is what the links resolve to. `cargo test -p apkaudio-ocabin -p apkaudio-plugin-modules-esp32 -p apkaudio-plugin-modules-network` green (4 + 2 + 3). Every member is now reached through `members/`.

Verified for this landing: `cargo test --offline --workspace` (all 132 result lines ok), `SRC/check.sh` (all five steps, 30 included / 38 members agree), Python runner tests 25, and `docker build … --target plugins` (`--locked`, 48 binaries built, 0 stubbed, no private git fetched).

Since the audit:

- **SDK tags** — `SDK/README.md` and `SDK/Cargo.toml` name `sdk-v0.7` (7a297d3 → 0181a3f), the first tag that carries `session`, `unkept`, `jobs` and `docker/plugin-volumes.yml` (published from e4b692e). `sdk-v0.8` is published from a2b0649 for the Python runner below.
- **The Python runner takes `kind=`** (a2b0649, LOOSE-python-runner-kind) — `serve()` and `main()` pass `kind` to `PluginApi`, so a Python worker's `incoming/api` says `worker` the way Rust's `main!(kind = "worker")` does, without patching `PluginApi`; `test_apk_plugin_runner.py` checks `serve` forwards it. Verified: 26 Python runner tests OK (2026-10-31).
- **Lock follows its siblings** — `apkaudio-ocabin` 0.3.2 (DATA.ESP32 tag `esp32-v0.3.2`, accepts the ESP32 heartbeat family; 30dad65, b87bb02), LIB.MAC_LOOKUP/BENCH/SNMP/MQTT 0.2.0 (e4b692e), PLUGIN.DESKTOP_MONITOR's pi-tree crate (d57ebe8); all path packages. Verified: `cargo test -p apk-discovery-engine -p apk-plugin-runner` 137 + 70 (2026-10-31).
- **Serial / USB VISA instruments go to the graveyard** (2026-10-31): `ENGINE/src/state/wires/visa_serial.rs`. An instrument the VISA agent reports is buried as `visa-serial`, with the agent's reason, when one of three things happens:
  - it retracts the document (the instrument was unplugged or went mute);
  - it says `connected` 0 with any status but `stale` (`unreachable` is the heartbeat's verdict);
  - it stops re-verifying the instrument for `VERIFIED_TTL_SECS` (300 s, the reaper's arm, which also covers a dead agent).

  Before this, a retraction deleted the row without a trace, and an unreachable or unverified row stayed on the table. `stale` (the agent's clean slate before a rescan) keeps the row offline. A connected, freshly verified document takes the instrument back out of the graveyard. Resurrect does not probe these rows, since a tty is not a TCP host. No topic is erased, because the document is the agent's. Verified: 6 new tests; engine `cargo test` passes 147.
- **One lifecycle for every discovered thing** (ROAD-3436, 2026-10-31): `ENGINE/src/state/lifecycle/`. The 13 live tables are `LiveTable`s, and a thing leaves one only by dying, through `bury`, into the graveyard; it comes back only on a fresh sighting (`exhume`). The five kinds that had no death now have one:
  - MIDI ports: a retraction is a death worded "left"; no TTL (retained, never restated), so they die with Plugin-MIDI.
  - RAVENNA streams: `STREAM_TTL_SECS` (90 s), where they used to be dropped silently after 900 s.
  - Plugin-PTP's clocks: 90 s (3 × `heartbeat_s`), and a retraction on an empty `clock_id`; they were never aged.
  - Ping hosts: `PING_TTL_SECS` (95 s); the table only grew.
  - NIC / Wi-Fi / Bluetooth: 90 s, where they were forgotten silently at 300 s; a Bluetooth peer going quiet "left".

  Every reported thing also dies when its agent's `incoming/telemetry` misses 3 ticks (`agent_bus.rs`, `state/lifecycle/agents.rs`, NODE.BareMetal's judgement); those deaths never orphan the plugin. The graveyard keeps 100 (the reaper kept 50, the patrol 100). Resurrect never probes a thing only its agent can reach (`DeathRecord.can_probe`). The scanner's pass no longer drops a device it stops verifying: the device is shown offline and dies by `device_ttl`. `Ctx::excite` and `serving` replace the per-wire launch calls, `touch_serving_plugins`' special cases and orphans.rs' per-token match. PTP and SAP are always on and are no longer orphaned. Verified: engine `cargo test` 147 → 164; `./.apk.scripts/check.sh lifecycle engine`.

## Delivered 2026-11-11 – 2026-11-12

From this repository's own commits (the commit message is the record):

- ROAD-3638: a 📋 All devices button on the Discovery Engine opens Device Consoles' list; vendored icon-size refreshed (ROAD-3622) (`a403727`)
- Wi-Fi & Bluetooth map labels laid out after the dots, no two overlapping (ROAD-3661); bluetooth's maclookup + ureq in the lock (ROAD-3635/3636) (`f7c183f`)
- vendor apk-decorate: no emoji cap, history link (`1611c50`)
- Discovery Icons: double-click a tile opens its touch panel — in the OS, the device's own window through the shell (Device Consoles for its serial/MAC); standalone, its panel link. OPEN TOUCH PANEL in the menu does the same (`64803b7`)
- RUNNER: the plugin's voice on the report contract — elog!, raise/clear problems (ROAD-3695 step 3) (`4989d1f`)
- RUNNER/python: the Python twin reports through apkaudio_contracts.report (ROAD-3695 step 4) (`3571190`)
- Roster rows carry what each box says it is (ROAD-3680); Bluetooth map names nameless peers (ROAD-3681) (`deccd81`)
- ROAD-3680: a RAOP instance (<12 hex>@<name>) names its box by the name after the @ (`2b97dbf`)
- ROAD-3721: role words and witness-less hosted groups stay out of a row's models; ROAD-3720: searchPart caches only real BIM answers (`f5a0d48`)
- *LRN? after *IDN?: an identified instrument's self-description, asked once, kept on its record (learn, learn_status, learn_at) (`305d545`)
- ROAD-3726: a Cast box's row is named after its own mDNS instance, not the group it leads (`f1c39a7`)
- plugin image: BUILD_JOBS caps cargo -j (APK_BUILD_JOBS=2 ./up-stack.sh DISCOVERY.Engine) (ROAD-3731) (`fca3810`)
- wiki: lanes, README and smoke result refreshed (wiki.py + smoke.py) (`ab6c4b4`)
- VXI-11: silence is not a gateway — walk a bus only when CREATE_LINK refuses inst0 (`567eaa1`)
- RUNNER lib.rs split into modules (ROAD-3749, step 1) (`b33e3a3`)
- Python RUNNER: apk_plugin_runner.py becomes the apk_plugin_runner package (ROAD-3749, step 2) (`c6ee212`)
- Discovery status page: status.html cut into a shell, its stylesheet, its scripts and its tab markup (ROAD-3748) (`020010c`)
- ROAD-3746: Online ▸ and a tile's open link go to the OS device window, one door per unit (`22f7f5b`)
- ROAD-3721: the plugin's own deviceClass marks a hosted Cast group; its model leaves the box's row (`38aa6d1`)
- vendor: apk-softapp / apk-table re-joined from their parts (one GENERATED banner line; ROAD-3762) (`6d5709a`)
- ROAD-3761: the heatmap copy is four files; the page links and the server serves each (`53e38d9`)

## Releases
- **Released `2.0.0`, tag `v2.0.0`** (2026-11-01, ROAD-3452, the owner's V2) — no SDK pin; every manifest says 2.0.0; GitHub release `v2.0.0`.
