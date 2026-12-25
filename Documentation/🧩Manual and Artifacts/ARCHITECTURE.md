# Architecture — DISCOVERY.Engine

← [Wiki home](../README.md) · endpoints, TTLs and every topic are tabled in the repo [README](../../README.md)

## What it is

1. **The plugin image** `apk-plugins:local` — every binary of the Cargo workspace `SRC/Cargo.toml`: this repo's two crates plus each `PLUGINS/PLUGIN.*/SRC`, the `DATA.ESP32`, `DATA.NETWORK` and `INSTRUMENTS` stub crates, and `apkaudio-contracts`.
2. **The plugin compose root** `Docker/docker-compose.yml` — `include:`s every `PLUGINS/PLUGIN.*/Docker/docker-compose.yml` that declares `x-apk-plugin: true`; each plugin service `extends:` `Docker/plugin-base.yml`, and a plugin stack `include:`s `Docker/plugin-volumes.yml` for the two named volumes (`apk-audio-logs`, `mac-lookup-cache`) instead of repeating them. A node picks plugins by `COMPOSE_PROFILES` (role table in the README).
   Beside it, `apk-plugins-python:local` (`Docker/Dockerfile.python`) for the plugins that are Python scripts (BLUETOOTH): python3, paho and `RUNNER/python/apk_plugin_runner.py`, the Python twin of `apk-plugin-runner` — same config publish, last will, telemetry, self test, `incoming/api`, health file, stall watchdog and exit codes; `RUNNER/python/test_apk_plugin_runner.py` reads the Rust sources and fails when they disagree.
3. **One container of its own** (`profiles: [discovery]`): `APK-Discovery-Engine`. It mounts no Docker socket; DockTor answers its Docker calls over the bus.

## Crates

| Crate | Binary | Entry | Job |
|---|---|---|---|
| `SRC/ENGINE` | `apk-discovery-engine` | `src/main.rs` → `boot::*` | discovery, liveness, plugin supervision, status page on `:8120` |
| `SRC/RUNNER` | library `apk-plugin-runner` + `apk-plugin-health` | `src/lib.rs`, `api.rs`, `presence/`, `republish.rs`, `panels.rs`, `session.rs`, `unkept.rs`, `jobs.rs` | the shared main loop every `apk-*` plugin is built on, plus what an agent would otherwise hand-write: its MQTT session (`session`), unkept statements (`unkept`), the worker job loop (`jobs`) |
| `SRC/RUNNER/python` | `apk_plugin_runner`, `apk_plugin_api`, `apk_plugin_panels`, `apk_plugin_health` | `apk_plugin_runner.py` `main` | the Python twin; `apk_plugin_panels` is `panels.rs`, held to it by `RUNNER/vectors/panels.json` |

## The engine inside (`SRC/ENGINE/src/`)

- `boot/` — load `EngineConfig` (env + compiled-in `config.ini`), connect the `Reporter` (MQTT, last will on `_engine/status`), start sniffers, watchers, the HTTP server and the health stamp.
- Wire listeners — `mdns.rs`, `ptp.rs`, `sap.rs`, `ping.rs`, `serial.rs` (sysfs watch), and bus readers `discovery_bus.rs` (every `reported` thing's `Discovery/+/+` status, `…/record` identity and `…/verified` proof — the one input for the VISA serial, MIDI, RAVENNA, Plugin-PTP and NIC/Wi-Fi/Bluetooth tables since ROAD-3437 step 3, folded by `state/wires/reported.rs`) and `dante/`; `agent_bus.rs` reads every plugin's un-retained `incoming/telemetry` pulse and the `liveness.tick_s` of its `incoming/api`; `bus_reader/` subscribes to all of them.
- `scanner/` — active circling: candidates from PLUGIN.PING hosts, `/proc/net/arp` and a port sweep of candidate /24s on TCP 5025 (`*IDN?`), 111 (VXI-11), 80 (LXI); `subnets.rs` derives the host's own /24s.
- `coordinator/` — the single event loop: every listener sends a `DiscoveryMsg` over an `mpsc` channel; `tick/` runs every 10 s for TTL checks.
- `state/` — the live tables, roster (`res:`/`mac:`/`addr:` keys), trust, graveyard, capture points, events.
- `state/lifecycle/` — the one lifecycle of `contracts/DISCOVERY-LIFECYCLE.md`. Each of the 13 live tables in `state/store.rs` (devices, serial_instruments, mdns_services, ptp_clocks, sap_sessions, dante_devices, serial_ports, usb_devices, midi_ports, ravenna_streams, ptp_plugin_clocks, hardware, ping_hosts) is a `LiveTable<T: Discovered>`: `see` (news, the plugin to excite, the graveyard row to exhume), `touch`, `reap(ttl)`, `reap_agents` (a reported thing dies with its agent: 3 missed telemetry ticks, `agents.rs`), `retract(reason)`. The table has no `remove`/`retain`/`clear`; every death goes through `DiscoveryState::bury` (orphaning, counter, event, graveyard capped at `DEATHS_KEPT`) and leaves the graveyard only by `exhume` on a fresh sighting. `kinds.rs` gives each kind its words (label, TTL reason, the topics this engine wrote, the plugin that serves it). `serving(P)` is the one usage question the tick touches plugins by; `Ctx::excite` (`coordinator/context.rs`) is the one launch hook. Root lane `check.sh lifecycle` holds the rest of the tree to it.
- `launcher/` — starts, adopts, stops and watchdogs plugin containers by asking DockTor over the bus (`launcher/docker/bus.rs`; on a bare host, the daemon's socket directly, Docker 29 chunked replies dechunked).
- `killer/` — executes a container whose last source died (`kill -s KILL` then `rm -f -v`).
- `scanner/learn.rs` asks `*LRN?` once after `*IDN?`; `declarations/` holds what a person declared; `ear_proof.rs` carries the answer to "did you hear the relays" (see [CONTRACTS](../%F0%9F%A4%9DStandards%20and%20Protocols/CONTRACTS.md)).
- `reporter.rs` — the MQTT publisher (presence, `_Counter`, `_lifecycle`, `_death`, Dante flows).
- `bus_topics.rs` — every topic root the readers and the reporter use, built from `apkaudio_contracts::topics` / `baremetal_io` (no root is spelled in this crate outside tests).
- `scanner/idn.rs` reads the instrument family from `apkaudio-known-devices` (the catalogue), and `scanner/gpib/gateway.rs` holds `bus_is_dark`: the engine links no plugin crate.
- `http_server/` — router and routes for `/`, `/api/*`; `status.html` is the dashboard — the one copy (the OS window's is generated from it by `.apk.scripts/sync_discovery_page.py`). `routes/assets.rs` serves the files it links, compiled in: `cad-wifi-heatmap.js` (byte copy of the OS module), `vendor/apk-table/*`, `vendor/apk-contracts/apk-tokens.css`.
- The **Discovered VISA** tab hands each identified box to the pages that drive it, all addressed by `os_url` (`APK_OS_URL`, never a port in the page): **Spec · Status · GUI** (WEB.OsApi `instrument_page.py`), **Touch panel interface library** (`EDITORS.TouchPanelBuilder/index.html` — the box's touch panel to edit) and the **Online ▸** badge itself (`…/run.html` — the touch pad: the box's panel, live, driving it through KOMAND). One function builds both touch panel links, `touchPanelUrl()`, carrying the serial so the box is found by identity, never by IP alone.

Data flow: wire or bus → listener → `DiscoveryMsg` → coordinator → `state/` → reporter (MQTT) and HTTP snapshot; TTL tick → `reap_dead` (every live table: TTL, agent liveness) → `bury` → graveyard → zero-length retained erasures → launcher/killer via DockTor on the bus.

## Docker over the bus

Request `APK.audio/System/ContainerManager/docker/request` `{id, reply, method, path}` (not retained); DockTor answers on `reply` (must sit under `APK.audio/System/ContainerManager/docker/reply/`) with `{id, status, body}`. Allowed: `GET /containers/<n>/json`, `POST …/start`, `…/stop?t=`, `…/kill?signal=`, `DELETE /containers/<n>?force=&v=`, `POST /apk/recreate/<n>` (from the inspect DockTor kept in `docker-kept/` of its storage), `GET /apk/health`, for `^(Plugin-|APK-|apk-)` names. Anything else is 403. No reply in 8 s → the call is `None`, and calls fail fast for 20 s.

## Use

```bash
xdg-open http://127.0.0.1:8120/                       # dashboard
curl -s http://127.0.0.1:8120/api/status | jq .
curl -s -X POST http://127.0.0.1:8120/api/scan        # revoke trust, sweep now
```
