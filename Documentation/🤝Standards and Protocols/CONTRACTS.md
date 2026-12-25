# Contracts — DISCOVERY.Engine

← [Wiki home](../README.md)

This page lists each contract and the code that keeps it (paths under `SRC/`). The long tables of TTL (time to live) values and topics are in the [README](../../README.md). The generated list is [INTERFACES.md](../🧩Manual%20and%20Artifacts/INTERFACES.md).

Shared types and topic roots come from `apkaudio-contracts` (repository `contracts/`); the engine spells no root outside tests (`ENGINE/src/bus_topics.rs`).

## HTTP, port 8120 (`ENGINE/src/http_server/router.rs:28-53`, `server.rs:21`)

Binds `0.0.0.0`; answers carry `Access-Control-Allow-Origin: *` (`response.rs:67`).

| Method | Path |
|---|---|
| GET | `/`, `/status`, `/index.html` (JSON with `Accept: application/json`) |
| GET | `/api/status`, `/api/devices`, `/api/looking-for`, `/api/roster` (`/api/bench`), `/api/setup` |
| GET | `/api/dante`, `/api/dante/flows`, `/api/deaths` (`/api/graveyard`), `/api/events` |
| POST | `/api/scan` (`/api/sweep`), `/api/resurrect`, `/api/resurrect-all`, `/api/kick` |
| POST | `/api/visa/refresh`, `/api/visa/ear-proof` (`resource`, `heard` yes/no) |
| GET, POST | `/api/declarations`; POST `…/confirm`, `…/withdraw` |
| GET / POST | `/api/capture-points`, `/api/capture-points/verify`, `/api/discovery/sweep` |

The router also serves the page files compiled into the binary (`routes/assets.rs`).

## MQTT

| Topic | Retained | Direction | Kept at |
|---|---|---|---|
| `APK.audio/Discovery/_engine/status` (last will `{"status":"dead"}`) | yes | out | `ENGINE/src/reporter.rs:135` |
| `APK.audio/Discovery/_engine/_Counter[/<field>]` | no | out | `ENGINE/src/reporter.rs` |
| `APK.audio/Discovery/_engine/setup/<key>` | yes | out | `ENGINE/src/state/report/setup.rs` |
| `APK.audio/Discovery/{proto}/{id}` | yes | out, only for protocols no plugin claims | `ENGINE/src/coordinator/bus_records.rs` |
| `APK.audio/Discovery/{proto}/_event`, `…/_lifecycle`, `…/_death` | no | out | `ENGINE/src/reporter.rs` |
| `APK.audio/Discovery/dante/_flow/…`, `…/_flows` | yes | out | `ENGINE/src/dante/` |
| `APK.audio/System/Protocols/dante/{Device/+/snapshot,Routing,Event}` | snapshot, routing | in | `ENGINE/src/dante/` |
| `APK.audio/System/Protocols/+/incoming/{api,telemetry}` | api | in | `ENGINE/src/agent_bus.rs` |
| `APK.audio/System/Protocols/ping/Device/+` | no | in | `ENGINE/src/ping.rs` |
| `APK.audio/System/ContainerManager/docker/request` `{id,reply,method,path}` | no | out; reply `{id,status,body}` | `ENGINE/src/launcher/docker/bus.rs` |
| `<device>/EarProof` | no | out | `ENGINE/src/ear_proof.rs` |

## Runner contract (every `apk-*` plugin)

| Item | Kept at |
|---|---|
| `main!`, `panel!`, `stamp!` macros | `RUNNER/src/lib.rs:479-581` |
| `incoming/api` self-description, three build versions | `RUNNER/src/api.rs` |
| last will `incoming/state = unavailable`, telemetry tick, `selftest_run` | `RUNNER/src/lib.rs` |
| health file checked by `apk-plugin-health` | `RUNNER/src/health.rs` |
| `GET /status`, `GET /telemetry` on `127.0.0.1`, ports 8190-8259 | `RUNNER/src/loopback.rs`, `RUNNER/loopback-ports.ini` |
| panels retained at `APK.audio/System/Gui/Panels/<key>` | `RUNNER/src/panels.rs`, vectors `RUNNER/vectors/panels.json` |
| MQTT session `session::Session` | `RUNNER/src/session.rs` |
| exit codes: 69 session died, 70 agent returned, 75 stall, 78 bad manifest, 101 panic, 143 SIGTERM/SIGINT | `RUNNER/src/lib.rs:197-204,510` |
| Python twin with the same shape | `RUNNER/python/`, `check-api-shape.py` |

## Compose contract

| Item | Meaning |
|---|---|
| `x-apk-plugin: true` / `x-apk-standalone` | the plugin stack is, or is not, in the include list |
| label `audio.apk.raise` | `on-sighting`, `always-on` or `compose` (`ENGINE/src/launcher/declared.rs`) |
| label `audio.apk.serves` | protocol tokens the service serves |
| `Docker/plugin-base.yml`, `plugin-volumes.yml` | service base and the two volumes; `SRC/check.sh` compares them |

## Configuration

`ENGINE/config.ini` is compiled in; `APK_ENGINE_CONFIG` names a file instead.

| Section | Keys |
|---|---|
| `[sweep]` | `candidate_subnets` |
| `[declarations]` | `paths` |
| `[learn]` | `enabled`, `max_bytes`, `io_timeout_ms`, `pace_ms` |
| `[roster]` | `hosted_classes` |

Environment variables are listed in [INTERFACES.md](../🧩Manual%20and%20Artifacts/INTERFACES.md). Main ones: `MQTT_HOST`, `MQTT_PORT`, `APK_DISCOVERY_HTTP_PORT` (8120), `APK_DISCOVERY_INTERVAL_SECS` (30), `APK_PRESENCE_TTL_SECS` (120), `APK_PLUGIN_GRAVE_SECS` (60), `APK_INACTIVITY_SECS` (300).

## Files and external standards

- `INSTRUMENTS/_komand/declared.json`: what a person declared about a unit (`ENGINE/src/declarations/`).
- Protocols heard or probed: mDNS/DNS-SD (UDP 5353), PTP IEEE 1588 (UDP 319/320), SAP (UDP 9875), SCPI (TCP 5025), VXI-11 (TCP 111), LXI (TCP 80).
