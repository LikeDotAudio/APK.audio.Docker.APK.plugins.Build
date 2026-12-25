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
| `APK.audio/System/Protocols/<token>/outgoing/api_get`: subscribed; a press asks for `incoming/api` again; a retained press is ignored | `RUNNER/src/wire.rs:142-152` |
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

## Additions: subscriptions, publishes and clients

### MQTT

| Topic (under `APK.audio/`) | Retained | Direction | Kept at |
|---|---|---|---|
| `Discovery/+/+`, `Discovery/+/+/record`, `Discovery/+/+/verified` | yes | in: the status, record and verification of each reported thing | `ENGINE/src/discovery_bus.rs:35-42` |
| `System/Protocols/+/Device/#`, `Discovery/+/+` | | in: capture points | `ENGINE/src/capture.rs:43-48` |
| `System/Protocols/visa/Device/Rescan` (`1`) | no | out: "Sweep Network Now" | `ENGINE/src/reporter.rs:113`, `:437` |
| `System/Protocols/visa/Device/Refresh` (payload: the resource) | no | out: the per-row refresh button | `ENGINE/src/http_server/routes/visa.rs:23`, `:86` |
| `System/ContainerManager/docker/reply/…` | | in: DockTor's answers | `ENGINE/src/launcher/docker/bus.rs:37` |
| `System/Protocols/<token>/config`, `/status` (`online`), `/host` | yes | out, by each runner; `/host` only on a broker that the bench owns | `RUNNER/src/wire.rs:181-187` |
| `System/Protocols/<token>/Device/+/last_online` | | in, by each runner: presence | `RUNNER/src/wire.rs:83` |
| `System/Log/<token>/<level>`, `System/Problems/<token>/<key>` | per message | out, by each runner: log lines and problem records | `RUNNER/src/report.rs:5-7` |
| job topic and result topic of a worker (`…/outgoing/job`, `…/incoming/result`) | by the contract | in and out, by `JobLane` workers | `RUNNER/src/jobs.rs:179-211` |

### HTTP that the status page calls

`GET <api>/site.ifc` of DATABASE.server.BIM. `<api>` is `?bim=<url>` of the page, else `/api/bim` (`ENGINE/src/status/fetch.js:22-28`).

### Environment variables

| Variable | Default | Use | Kept at |
|---|---|---|---|
| `APK_COMPOSE_PATH` | found by search | compose file of the plugins | `ENGINE/src/boot/compose_file.rs:9` |
| `APK_PLUGIN_HEALTH_FILE` | `/tmp/apk-plugin.alive` | health stamp; engine, Rust and Python runners | `ENGINE/src/boot/health.rs:7`, `RUNNER/python/apk_plugin_health.py:41` |
| `APK_PLUGIN_HEALTH_MAX_AGE` | 60 s | Python health check | `RUNNER/python/apk_plugin_health.py:43` |
| `APK_KILLER_INTERVAL_SECS` | 2 | period of the sentinel | `ENGINE/src/boot/sentinel.rs:17` |
| `APK_SERIAL_SCAN_SECS` | 2 | serial and USB watch | `ENGINE/src/boot/watchers.rs:19` |
| `APK_SYS_SOUND` | `/sys/class/sound` | raw-MIDI devices | `ENGINE/src/coordinator/tick/kernel_midi.rs:13` |
| `APK_SYSFS_ROOT`, `APK_DEV_ROOT` | `/sys`, `/dev` | serial roots | `ENGINE/src/serial.rs:123-124` |
| `APK_DECLARATIONS` | `[declarations] paths` | declarations file | `ENGINE/src/declarations/mod.rs:67` |
| `APK_OS_URL` | unset: no links | OS API address in the status page | `ENGINE/src/http_server/routes/views.rs:18` |
| `APK_DOCKER_SOCKET` | `/var/run/docker.sock` | Docker socket | `ENGINE/src/launcher/docker/socket.rs:20` |
| `APK_DOCKER_BUS_MQTT_USERNAME`, `_PASSWORD` | plugin credentials | operator identity for Docker over the bus | `ENGINE/src/launcher/docker/bus.rs:46-47` |
| `APK_DISCOVERY_SUBNETS` | `[sweep] candidate_subnets` | comma list of subnets or addresses | `ENGINE/src/scanner/sweep/mod.rs:73` |
| `APK_DISCOVERY_UNKNOWN_EVERY` | 4 | full sweep one pass in this many | `ENGINE/src/scanner/circling.rs:29` |
| `APK_IMAGE_REV`, `APK_NODE` | unset | build and node in `incoming/api` | `RUNNER/python/apk_plugin_api.py:197-198` |
| `APK_POD` | the `POD.` folder | pod name | `RUNNER/python/apk_plugin_runner/serving.py:84` |
| `APK_PLUGIN_CONFIG` | the plugin's `config.ini` | replacement config | `RUNNER/python/apk_plugin_runner/serving.py:210` |
| `APK_MQTT_USERNAME`, `APK_MQTT_PASSWORD` | anonymous | broker sign-in | `RUNNER/python/apk_plugin_runner/settings.py:75-76` |
| `APK_PLUGIN_STALL_SECS`, `APK_PLUGIN_DRAIN_SECS` | 120, 8 | watchdog and stop | `RUNNER/python/apk_plugin_runner/settings.py:88`, `RUNNER/src/group.rs:142` |
| `HOSTNAME` | `node` | node name when `/proc/sys/kernel/hostname` does not read | `RUNNER/src/session.rs:232` |

## Names in the source that are not contracts

The source holds these names. Each one is not a contract, for the reason given.

| Name | File and line | Why |
|---|---|---|
| `APK.audio/System/Protocols/dante/Device/Stagebox/model` | `SRC/ENGINE/src/bus_reader/route.rs:70` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/<protocol>/Device/<device path>` |
| `APK.audio/Discovery/ravenna` | `SRC/ENGINE/src/bus_topics.rs:92` | test value in unit test code: instance of pattern `APK.audio/Discovery/{protocol}/{deviceId}` |
| `APK.audio/Discovery/sap/sap` | `SRC/ENGINE/src/bus_topics.rs:93` | test value in unit test code: instance of pattern `APK.audio/Discovery/{protocol}/{deviceId}`; full value `APK.audio/Discovery/sap/sap:1.2.3.4` |
| `APK.audio/Discovery/chromecast/Google-Cast-Group-6dd02efae3bb402794c16b75059a499e-1` | `SRC/ENGINE/src/coordinator/mdns.rs:78` | test value in unit test code: instance of pattern `APK.audio/Discovery/{protocol}/{deviceId}` |
| `APK.audio/Discovery/dante/_flow/Desk/tx-3` | `SRC/ENGINE/src/dante/flows/parse.rs:155` | test value in unit test code: instance of pattern `APK.audio/Discovery/dante/_flow/…` |
| `APK.audio/Discovery/dante/_flow/Desk/rx-1` | `SRC/ENGINE/src/dante/flows/parse.rs:163` | test value in unit test code: instance of pattern `APK.audio/Discovery/dante/_flow/…` |
| `APK.audio/Discovery/dante/_flow/Desk/rx-from-Laptop` | `SRC/ENGINE/src/dante/flows/parse.rs:173` | test value in unit test code: instance of pattern `APK.audio/Discovery/dante/_flow/…` |
| `APK.audio/Discovery/dante/_flow/Amp_Rack/rx-from-Stagebox` | `SRC/ENGINE/src/dante/flows/parse.rs:201` | test value in unit test code: instance of pattern `APK.audio/Discovery/dante/_flow/…` |
| `APK.audio/System/Protocols/dante/Device/Stagebox/Channel/Mic_1/sample_rate` | `SRC/ENGINE/src/dante/owned.rs:53` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/dante/Device/{name}/Channel/{channel}/{key}` |
| `APK.audio/Discovery/dante/_flow/Stagebox/rx-from-Desk` | `SRC/ENGINE/src/dante/owned.rs:57` | test value in unit test code: instance of pattern `APK.audio/Discovery/dante/_flow/…` |
| `APK.audio/Discovery/trunk_sim/trunk_sim` | `SRC/ENGINE/src/discovery_bus.rs:134` | test value in unit test code: instance of pattern `APK.audio/Discovery/{protocol}/{deviceId}`; full value `APK.audio/Discovery/trunk_sim/trunk_sim:caster_01` |
| `APK.audio/System/Protocols/visa/Device/Router/3235/Dev710` | `SRC/ENGINE/src/ear_proof.rs:99` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/<protocol>/Device/<device path>` |
| `APK.audio/System/Protocols/ping/Device/44_44_44_222` | `SRC/ENGINE/src/ping.rs:64` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/<protocol>/Device/<device path>` |
| `APK.audio/Discovery/dante/Mixer-01` | `SRC/ENGINE/src/state/graveyard/tests.rs:45` | test value in unit test code: instance of pattern `APK.audio/Discovery/{protocol}/{deviceId}` |
| `APK.audio/Discovery/bluetooth/bluetooth` | `SRC/ENGINE/src/state/lifecycle/tests.rs:290` | test value in unit test code: instance of pattern `APK.audio/Discovery/{protocol}/{deviceId}`; full value `APK.audio/Discovery/bluetooth/bluetooth:D2-cd` |
| `APK.audio/Discovery/_engine/setup/mac_00_1d_c1_12_34_56` | `SRC/ENGINE/src/state/report/setup.rs:560` | test value in unit test code: instance of pattern `APK.audio/Discovery/_engine/setup/<key>` |
| `APK.audio/System/Protocols/dante/outgoing/api_get` | `SRC/RUNNER/src/api.rs:263` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/<token>/outgoing/api_get` |
| `APK.audio/System/Protocols/cast/Device/Speaker/Garage` | `SRC/RUNNER/src/panels.rs:654` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/<protocol>/Device/<device path>` |
| `APK.audio/System/Gui/Panels/cast-Speaker-Garage` | `SRC/RUNNER/src/panels.rs:672` | test value in unit test code: instance of pattern `APK.audio/System/Gui/Panels/<key>` |
| `APK.audio/System/Protocols/playstation/Device/B41F4D477C99` | `SRC/RUNNER/src/panels.rs:763` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/<protocol>/Device/<device path>` |
| `APK.audio/System/Gui/Panels/playstation-B41F4D477C99` | `SRC/RUNNER/src/panels.rs:766` | test value in unit test code: instance of pattern `APK.audio/System/Gui/Panels/<key>` |
| `APK.audio/System/Protocols/dante/Device/AVIO-1` | `SRC/RUNNER/src/panels.rs:787` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/<protocol>/Device/<device path>` |
| `APK.audio/System/Gui/Panels/dante-AVIO-1` | `SRC/RUNNER/src/panels.rs:791` | test value in unit test code: instance of pattern `APK.audio/System/Gui/Panels/<key>` |
| `APK.audio/System/Gui/Panels/dante-AVIO-1-Channel-3` | `SRC/RUNNER/src/panels.rs:791` | test value in unit test code: instance of pattern `APK.audio/System/Gui/Panels/<key>` |
| `APK.audio/System/Protocols/sap/Device/44_44_44_158` | `SRC/RUNNER/src/panels.rs:816` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/<protocol>/Device/<device path>` |
| `APK.audio/System/Gui/Panels/sap-44_44_44_158` | `SRC/RUNNER/src/panels.rs:819` | test value in unit test code: instance of pattern `APK.audio/System/Gui/Panels/<key>` |
| `APK.audio/System/Gui/Panels/cast-0bb426e5` | `SRC/RUNNER/src/panels.rs:844` | test value in unit test code: instance of pattern `APK.audio/System/Gui/Panels/<key>` |
| `APK.audio/System/Protocols/cast/Device/Speaker/Shop` | `SRC/RUNNER/src/panels.rs:849` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/<protocol>/Device/<device path>` |
| `APK.audio/System/Protocols/printers/Device/Brother_HL-L2405W` | `SRC/RUNNER/src/presence/hunter_tests.rs:21` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/<protocol>/Device/<device path>` |
| `APK.audio/Discovery/test/outage-` | `SRC/RUNNER/src/presence/shared.rs:244` | test value: throwaway topics of an outage unit test |
| `APK.audio/System/Protocols/nmos/Device/WBS-32ME-RIGHT_local_80` | `SRC/RUNNER/src/presence/sweep_tests.rs:17` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/nmos/Device/<id>[/<field>]` |
| `APK.audio/Discovery/nmos/wbs-32me-right` | `SRC/RUNNER/src/presence/sweep_tests.rs:18` | test value in unit test code: instance of pattern `APK.audio/Discovery/{protocol}/{deviceId}` |
| `APK.audio/Discovery/nmos/presence_topicx` | `SRC/RUNNER/src/presence/sweep_tests.rs:45` | test value: a malformed presence link that the unit test expects to be refused |
| `APK.audio/System/Protocols/printers/Device/Brother` | `SRC/RUNNER/src/presence/sweep_tests.rs:74` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/<protocol>/Device/<device path>` |
| `APK.audio/Discovery/printer/abc` | `SRC/RUNNER/src/presence/sweep_tests.rs:75` | test value in unit test code: instance of pattern `APK.audio/Discovery/{protocol}/{deviceId}` |
| `APK.audio/Discovery/chromecast/chromecast` | `SRC/RUNNER/src/presence/tracker/readback_tests.rs:108` | test value in unit test code: instance of pattern `APK.audio/Discovery/{protocol}/{deviceId}`; full value `APK.audio/Discovery/chromecast/chromecast:10.0.0.99` |
| `APK.audio/Test/Outage` | `SRC/RUNNER/src/republish.rs:242` | test value: throwaway topics that the outage unit test republishes |
| `APK.audio/System/Protocols/ptp` | `SRC/RUNNER/src/tests.rs:108` | test value in unit test code: instance of pattern `APK.audio/System/Protocols/<token> (a plugin root)` |
