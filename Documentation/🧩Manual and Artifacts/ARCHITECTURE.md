# Architecture — DISCOVERY.Engine

← [Wiki home](../README.md) · endpoints, TTLs and every topic are tabled in the repo [README](../../README.md)

## What it is

1. **The plugin image** `apk-plugins:local` — every binary of the Cargo workspace `SRC/Cargo.toml`: this repo's three crates plus each `PLUGINS/PLUGIN.*/SRC`, the `DATA.ESP32`, `DATA.NETWORK` and `INSTRUMENTS` stub crates, and `apkaudio-contracts`.
2. **The plugin compose root** `Docker/docker-compose.yml` — `include:`s every `PLUGINS/PLUGIN.*/Docker/docker-compose.yml` that declares `x-apk-plugin: true`; each plugin service `extends:` `Docker/plugin-base.yml`. A node picks plugins by `COMPOSE_PROFILES` (role table in the README).
   Beside it, `apk-plugins-python:local` (`Docker/Dockerfile.python`) for the plugins that are Python scripts (BLUETOOTH): python3, paho and `RUNNER/python/apk_plugin_runner.py`, the Python twin of `apk-plugin-runner` — same config publish, last will, telemetry, self test, `incoming/api`, health file, stall watchdog and exit codes; `RUNNER/python/test_apk_plugin_runner.py` reads the Rust sources and fails when they disagree.
3. **Two containers of its own** (`profiles: [discovery]`): `APK-Discovery-Engine` and `APK-Docker-Gate`.

## Crates

| Crate | Binary | Entry | Job |
|---|---|---|---|
| `SRC/ENGINE` | `apk-discovery-engine` | `src/main.rs` → `boot::*` | discovery, liveness, plugin supervision, status page on `:8120` |
| `SRC/GATE` | `apk-docker-gate` | `src/main.rs` (`policy.rs`, `wire.rs`, `keep.rs`) | the only Docker-socket holder the engine talks to |
| `SRC/RUNNER` | library `apk-plugin-runner` + `apk-plugin-health` | `src/lib.rs`, `api.rs`, `presence/`, `republish.rs`, `panels.rs` | the shared main loop every `apk-*` plugin is built on |

## The engine inside (`SRC/ENGINE/src/`)

- `boot/` — load `EngineConfig` (env + compiled-in `config.ini`), connect the `Reporter` (MQTT, last will on `_engine/status`), start sniffers, watchers, the HTTP server and the health stamp.
- Wire listeners — `mdns.rs`, `ptp.rs`, `sap.rs`, `ping.rs`, `serial.rs` (sysfs watch), and bus readers `visa_bus.rs`, `midi_bus.rs`, `ravenna_bus.rs`, `ptp_bus.rs`, `dante/`; `bus_reader/` subscribes to the plugins' retained topics.
- `scanner/` — active circling: candidates from PLUGIN.PING hosts, `/proc/net/arp` and a port sweep of candidate /24s on TCP 5025 (`*IDN?`), 111 (VXI-11), 80 (LXI); `subnets.rs` derives the host's own /24s.
- `coordinator/` — the single event loop: every listener sends a `DiscoveryMsg` over an `mpsc` channel; `tick/` runs every 10 s for TTL checks.
- `state/` — roster (`res:`/`mac:`/`addr:` keys), trust, graveyard, capture points, events.
- `launcher/` — starts, adopts, stops and watchdogs plugin containers through the gate (`launcher/docker/`; Docker 29 chunked replies are dechunked).
- `killer/` — executes a container whose last source died (`kill -s KILL` then `rm -f -v`).
- `reporter.rs` — the MQTT publisher (presence, `_Counter`, `_lifecycle`, `_death`, Dante flows).
- `http_server/` — router and routes for `/`, `/api/*`; `status.html` is the dashboard.

Data flow: wire or bus → listener → `DiscoveryMsg` → coordinator → `state/` → reporter (MQTT) and HTTP snapshot; TTL tick → graveyard → zero-length retained erasures → launcher/killer via the gate.

## The gate

Listens on `/run/apk-docker/docker.sock` (shared volume `apk-docker-gate`), forwards to `APK_DOCKER_UPSTREAM`. Allowed: `GET /containers/<n>/json`, `POST …/start`, `…/stop?t=`, `…/kill?signal=`, `DELETE /containers/<n>?force=&v=`, `POST /apk/recreate/<n>` (from the inspect kept on `apk-docker-gate-kept`), `GET /apk/health`. Anything else, or any body, is 403.

## Use

```bash
xdg-open http://127.0.0.1:8120/                       # dashboard
curl -s http://127.0.0.1:8120/api/status | jq .
curl -s -X POST http://127.0.0.1:8120/api/scan        # revoke trust, sweep now
```
