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
| `APK.audio/Discovery/_engine/status` (last will `{"status":"dead"}`) | yes | out | `ENGINE/src/reporter.rs:151-160` |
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

## HTTP API details

Paths are under `SRC/` unless they start with `Docker/` or `SDK/`.

- `OPTIONS` answers 204 (`ENGINE/src/http_server/router.rs:23-24`). An unknown path answers 404 `{"error":"Not Found","code":404}`. The socket timeouts are 5 s. The request is read in one 4096-byte read (`request.rs:25`). The answer is JSON for `Accept: application/json` or `format=json` (`request.rs:45-48`).
- Page files (`routes/assets.rs:19-44`): `/status.css`, `/status/panels.css`, `/status/{state,fetch,roster,instruments,plugins,sort,wires,hardware,icons,tiles,boot}.js`, `/cad-wifi-heatmap{,-rf,-bluetooth,-geojson}.js`, `/vendor/apk-table/{apk-table.js,apk-table.css}`, `/vendor/apk-decorate/apk-decorate.js`, `/vendor/apk-icon-size/apk-icon-size.js`, `/vendor/apk-contracts/apk-tokens.css`. The page is built from `<!-- include status/tabs-*.html -->` marks (`routes/page.rs`, `status.html:203-208`).

| Route | Arguments | Answer |
|---|---|---|
| `/api/resurrect` | `id` | 400 if empty, 404 if unknown (`routes/graveyard.rs`) |
| `/api/resurrect-all` | | `{resurrected,still_dead,labels,note}` |
| `/api/kick` | `service` | `{kicked,service,status,note}`; status `started`, `already-running`, `failed` or `unknown`; 200/404/502/400 (`routes/kick.rs`) |
| `/api/visa/refresh` | `id` | `{refreshed,result,raw_idn?,note}`; result `itself`, `other`, `silent`, `requested`, `bus`, `unknown`; 200/202/503/404 (`routes/visa.rs:40-104`) |
| `/api/visa/ear-proof` | `resource`, `heard` (`yes/true/1`, `no/false/0`), `asked_at` | `{sent,note}`; 202/400/404/409/503 (`routes/visa.rs:112-143`) |
| `GET /api/capture-points` | `category` | `{by,generated_at,topics,categories,devices,points}` |
| `POST /api/capture-points/verify` | `id` | `{id,alive,point}`; 404/409/200 (`routes/capture.rs`) |
| `GET /api/declarations` | | adds `models`, `source`, `writable`, `declarations[].live{state: seen, mismatch, silent, absent; listed,last_proof,answered_as,problem}` (`declarations/mod.rs:139-210`) |
| `POST /api/declarations` | query string: `locator`, `model`, `tag`, `note`, `by` | `{ok,file,written,commit}` or `{ok:false,problem}` with 400/500 (`routes/declarations.rs`) |
| `POST /api/declarations/confirm` | `locator`, `by` | as above |
| `POST /api/scan` | | `{status:"sweep_triggered",trust_revoked,timestamp}` |
| `GET /api/discovery/sweep` | | `{by,state,sweep,interval_s,finished_at,next_at,devices,points,online,offline,unasked,boxes,checked,categories,topics,changed,note,now}`; state `validating`, `starting`, `idle`. POST adds `trigger:"request"` (`state/capture_points.rs:32-76`) |

### `GET /api/status` (`ENGINE/src/state/report/status.rs:79-152`)

- `engine{name:"apk-discovery-engine",status,uptime_secs,started_at,http_port,broker_host,broker_port,circling_interval_secs,inactivity_timeout_secs,presence_ttl_secs,device_ttl_secs,compose_file,sweep_in_progress,last_sweep_at,sweep_count,host_ips,arp_entries_count,stats{...}}`.
- `what_looking_for{active_circler,passive_sniffers,mdns_registered_services,supervised_plugins,bus_subscriptions}`.
- Other keys: `devices`, `roster`, `mdns_services`, `ptp_clocks`, `sap_sessions`, `ping_hosts`, `serial{scans,last_scan,ports,usb}`, `dante{controller,ttl_secs,topics,devices,routing_source,routing_at,routing,summary,tx_devices,flow_topics,flows_summary_topic,flows,events}`, `midi{ports,departed}`, `hardware{nic,bluetooth,wifi}` (`state/wires/hardware.rs:26-105`), `ravenna{streams,devices,ttl_secs}`, `ptp_referenced`, `sdp_sessions`, `plugins`, `events`, `deaths`. The route adds `os_url`, `declared`, `roster[].identity.declared` and `.ear` (`routes/views.rs:11-30`).
- Liveness fields on rows: `age_secs`, `ttl_secs`, `alive`, `dying`, `expires_in_secs`, `untrusted` (`state/trust.rs:12-51`). Devices add `is_online`, `address_current`, `verified_ttl_secs`.
- A roster row (`state/roster/model.rs:65-108`): `key` (`res:`, `mac:` or `addr:`), `address`, `addresses`, `vendor`, `hostname`, `mac`, `address_current`, `name`, `identity`, `models`, `services[{wire,kind,name,plugin_token,address,first_seen,last_seen,stale}]`, `first_seen`, `last_seen`, `is_online`.
- A plugin row (`launcher/status.rs:11-32`): `service_name,container_name,is_active,always_on,last_seen_secs_ago,uptime_secs,docker_status,health,restart_count,exit_code,deaths,last_death_reason,grave_secs_remaining,raised_by`.
- The graveyard keeps 100 rows (`DEATHS_KEPT`, `state/lifecycle/model.rs:11`). The [README](../../README.md) says 50; the code is correct.

## MQTT payloads and timers

| Topic (under `APK.audio/`) | Payload | Kept at |
|---|---|---|
| `Discovery/{proto}/{id}` | `{lastOnline,lastOffline,lastDiscovered}` | `ENGINE/src/reporter.rs:75-80` |
| `Discovery/_engine/status` | `{status:"online",timestamp,monitored_protocols[]}`; will `{status:"dead",reason}` | `reporter.rs:151-160,441-455` |
| `Discovery/{proto}/_lifecycle` | `{service,container,action,reason,timestamp}`; action `launched`, `kicked`, `adopted`, `stopped`, `died`, `relaunched`, `executed` | `reporter.rs:332-343` |
| `Discovery/{proto}/_death` | `{action:"death",kind,id,protocol,label,ip,firstSeen,lastSeen,silentSecs,reason,topicsErased,orphanedService,timestamp}` | `reporter.rs:376-398` |
| `Discovery/_engine/_Counter` | `total_devices,online_devices,offline_devices,mdns_services,ptp_clocks,sap_sessions,visa_instruments,active_plugins,total_plugins,sweep_count,arp_hosts,events_count,dante_devices,dante_subscriptions,dante_flows,dante_flow_channels,timestamp`, on change or each 30 s. `deaths_total` and `dying_entries` are counted (`state/report/counters.rs`) but not published. Old retained leaves are erased at start | `reporter.rs:100-109,463,479-550` |
| `Discovery/_engine/setup/<key>` | `{id,key,name,make,model,serial,mac,address,wires,online,outputs,inputs,control,last_seen}` (`last_seen` is null). Port entries `{id,name,kind,wire,channel,format,from{device,channel,status},address,port,transport,flow,resource}`. Sent again each 60 s; an empty payload erases | `state/report/setup.rs:40-47,148-163,490-514` |
| `Discovery/dante/_flow/{device}/{tx,rx}-{id}` and `rx-from-{peer}` | one flow; a summary topic too | `state/wires/dante/flows.rs:49-73` |
| `<visa device>/EarProof` | `{heard,answered_at,asked_at?}`, QoS 1, not retained. The engine reads `resource`, `ear_check{asked_at,answer}`, `ear_proven_at`, `status` | `ENGINE/src/ear_proof.rs:87-92` |
| `System/Protocols/ping/Device/+` (in) | `{ip,mac,hostname,vendor,rtt_ms}`, TTL 95 s | `ENGINE/src/ping.rs:26-54` |
| `…/incoming/telemetry` (in) | `liveness.tick_s` (default 15; dead after 3 missed) | `ENGINE/src/agent_bus.rs:39-43` |
| `…/incoming/api` (in) | `raise`, `serves`, `presence_protocols`, `config.value.<section>.presence_inactive_after_s` (verify period a third of it, 5 to 100 s; default 60) | `agent_bus.rs:49-71`, `reporter.rs:55-58` |
| `System/Protocols/dante/Device/+/snapshot` (in) | `name,manufacturer,model,model_id,software_version,firmware_version,mac,vendor,endpoints{addresses,services,hostname,arc_port},settings{sample_rate,encoding,latency_us,aes67_enabled},clock{role,locked,preferred_leader,leader_id},tx[],rx[]{number,name,status,signal,sample_rate},tx_count,rx_count,subscriptions[{rx_device,rx_channel,rx_channel_name,tx_device,tx_channel_name,status}],flows[{id,direction,channels,peer,multicast,address,port,sample_rate,encoding,latency_us}],online,last_seen,last_interrogated,last_error` | `dante/device.rs:112-201`, `flows/parse.rs:17-76`, `dante/route.rs:66-83` |

A death of a Dante device erases its retained device and channel leaves (`dante/topics.rs:50-60`). Capture points count as stale after 600 s and are capped at 60000 topics (`capture.rs:49-52`). Verification is trusted for 300 s and repeated at 150 s. Patrol TTLs: mDNS 120 s, PTP 30 s, SAP 60 s. The bus reader has a 120 s grace (`bus_reader/uptime.rs:15`). The engine keeps 100 events (`state/events.rs:34`). The device TTL is the larger of the presence TTL and four sweep intervals (`state/trust.rs:77-84`).

PTP rows carry `detail{profile,version_label,transport,transport_specific,minor_version,subdomain,delay_mechanism,two_step,ptp_timescale,utc_offset_valid,sync_log_interval,announce_log_interval,aes67_compatible,announce,v1_grandmaster,time{seconds,nanoseconds,received_at_ms,from},checks,checked_at}` (`state/wires/ptp/model.rs:9-95`).

Records that plugins report become rows with the extra variants `nicInterface`, `nicNeighbor`, `nicPartner`, `wifiRadio`, `wifiNetwork`, `bluetoothController`, `bluetoothPeer`, and the fields `extra.visa`, `extra.midi`, `extra.ravenna`, `extra.ptp` (`state/wires/reported.rs:33-355`). Instrument ids for serial and USB are `usbtmc:{vid:pid[:serial]}` and `usb:{serial}` (`:80-118`).

Docker over the bus (`launcher/docker/bus.rs:34-157`): request `{id,reply,method,path}` with reply topic `<reply base>/<client id>`; reply `{id,status,body}`; wait 8 s, backoff 20 s, packet 1 MiB.

## Status page as a client

- URL: `?bim=<BIM API base>` (`status/fetch.js:22-27`); `#device=<roster key>` (`status/roster.js:261-283`).
- Status sources in order: `api/status`, `/discovery/api/status`, `http://127.0.0.1:8120`, `http://<host>:8120` (only for localhost and `.local`), `./discovery-status.json`. Timeout 2.5 s, poll 3 s (`status/fetch.js:106-119`).
- `localStorage` keys: `apk-discovery-view` (`icons` or `config`), `apk-discovery-sort-v2`, `apk-discovery-icon-size`, `apk.declared.by`.
- Calls to the OS API (`os_url`, `{host}` replaced): `/api/os/displays`, `/api/os/decorations`, `/api/os/captures/qualified` (`{models:{<model>:{per_unit:{<unit>:{qualified,refused,unknown}}}}}`), `/api/instrument/{gui,api,status}?protocol=visa&resource&model&family`, `/Softapps/EDITORS/EDITORS.TouchPanelBuilder/index.html?protocol&resource&model&family&serial`, `/api/bim/{instances,tree,search?q=&per=,site.ifc}`, `/api/bim/ui/apk-bim-catalog.js`.
- A display `usb` claim is `vid`, `vid:pid`, `vid:pid*` or `if:class.subclass` (`status/icons.js:20-51`).
- Window links `<os>/APK%3AOS/index.html?solo=<id>&usb=|port=|device=`. Inside the OS the page calls `window.parent.OS.appDatabase` and `launchApp`.
- Wi-Fi heat map (`cad-wifi-heatmap.js`): `postMessage` protocol `cad.like.audio/host@1` (sends `hello`; reads `ready` and `geometry` with `units`, `walls{edgeId,a,b,layerId,attenuation_db}`, `rooms{id,layerId,name,points,kind}`). Globals `window.CadWifiHeatmap`, `window.OS.CadWifiHeatmap`, `mountCadHeatmapOverlay`. Instance methods `updateNetworks`, `updateBluetooth`, `setFilterMode`, `updateCadGeometry`, `labelBoxes`, `render`. Downloads `wireless_map_<mode>.geojson`.

## Files and wire protocols

- Scanner state `discovered_devices.json` in `/var/lib/apkaudio`, else `/storage`, else `/tmp` (`scanner/store.rs:14-28`): map of id to `{id,ip,port,protocol,family,make,model,serial,firmware,raw_idn,resource,status,is_online,first_seen,last_seen,mac,identified_at,learn,learn_status,learn_at,learn_truncated,learn_refused_because}`; status `identified`, `listed`, `offline`, `unverified`, `unidentified`, `declared`.
- `declared.json`: `{"declarations":{<locator>:{model,tag,declared_by,declared_at,note,confirmed_by,confirmed_at}}}`, written through `.json.tmp` and a rename (`declarations/write.rs:90-161`). A locator has at most 200 characters and a VISA prefix (`TCPIP`, `GPIB`, `USB`, `ASRL`, `VXI`).
- `[roster] hosted_classes` is a list of `proto:class` (`state/roster/models.rs:45-66`).
- Read only: `knownDevices.json`, `/proc/net/arp`, `/sys/class/net`, `/sys/bus/usb/devices`, `/sys/class/tty`, `/dev/serial/by-id` and `by-path`, `/sys/class/sound`.
- VXI-11: portmapper port 111 `GETPORT` for program 395183; procedures 10, 11, 12, 23; fallback port 1024; record at most 64 KiB (`scanner/vxi11/`).
- SCPI on TCP 5025 and 5555 (`*IDN?`, then `*LRN?` with `:SYSTem:ERRor?`). Sweep ports 111, 1024, 5025, 5555, 80, 4880 (`scanner/sweep/mod.rs:120`). LXI title on HTTP 80.
- GPIB gateway: HTTP `GET /html/instrumentspage.html?whichbutton=find&timeout=2` and `GET /`; names `gpib0,N`; addresses 1 to 30; rescan each 600 s (`scanner/gpib/gateway.rs:25-123`).
- mDNS 224.0.0.251:5353, query `_services._dns-sd._udp.local` each 30 s; service to token map in `coordinator/mdns.rs:110-178` and `state/looking_for/catalogue.rs:101-238`.
- PTP UDP 319 and 320, groups 224.0.1.129, 224.0.0.107, 224.0.1.130-132. SAP UDP 9875, groups 224.2.127.254 and 239.255.255.255.
- Liveness probe ports per protocol (`killer/probe.rs:49-60`). Loopback, 172.16/12, 169.254/16 and own addresses are ignored (`net_utils.rs:9-35`).

## Launcher and containers

- Container name `Plugin-<TOKEN>`, upper case, `-` to `_` (`killer/naming.rs:6-8`).
- Docker API: `GET /containers/<n>/json`; `POST` `start`, `stop?t=5`, `kill?signal=SIGKILL`; `DELETE ?force=true&v=true`; `POST /apk/recreate/<n>`. The CLI fallback is `docker compose -f <file> up -d <service>` (`launcher/docker/lifecycle.rs:14-100`).
- Compose labels need `container_name`. Include depth at most 4 (`launcher/compose_labels.rs:160-164`). Restart-loop limit 3 (`launcher/facts.rs:9`).
- Image build (`Docker/Dockerfile:102-229`): args `BUILD_JOBS`, `PLUGIN`; a binary that does not build is stubbed and named in `/usr/local/bin/FAILED`; env `APKAUDIO_MAC_CACHE`, `APK_INSTRUMENTS_DIR`, `APK_COMPOSE_PATH`; MIB files in `/opt/apk/mib`; user id 1000. The Python image sets `PYTHONPATH` (`Docker/Dockerfile.python:47-50`).
- Compose (`Docker/docker-compose.yml`, `plugin-base.yml`): env `APKAUDIO_REPO`, `APK_BAREMETAL_MQTT_HOST`, `APK_BAREMETAL_MQTT_PORT`, `APK_PLUGIN_BRIDGE_MQTT_HOST`, `APK_NODE`, `APK_IMAGE_REV`, `APK_BUILD_JOBS`, `APK_OS_URL`; volumes `/logs`, `/var/lib/apkaudio/mac`, `/host-dev` (read only `/dev`), `/opt/apk/komand`; services `plugin-host`, `plugin-host-python`, `plugin-bridge`; images `apk-plugins:local`, `apk-plugins-python:local`; profiles `discovery`, `l2`, `sound`, `control`, `vendors`, `instruments`, `switches`, `netbox-sync`, `puck`, `desktop`, `build`.
- CI: reusable workflow `SDK/.github/workflows/plugin-ci.yml` takes `clippy-deny-warnings` and secret `APK_DEPS_TOKEN`.
- `SRC/check.sh:36-71` runs cargo tests, Python runner tests, `check-api-shape.py`, the volume comparison, `check-loopback-ports.py` and `plugin-includes.sh`.

## Runner details

- Loopback HTTP on `127.0.0.1`: `GET /status` `{schemaVersion,agent,state,reason}`; `GET /telemetry` `{schemaVersion,agent,kind,status,title,version,state,reason,uptime_s,counters{packets_received,messages_published,publish_failures,unread_config_keys}}`. Not GET 405, unknown 404, no manifest 503 (`RUNNER/src/loopback.rs:136-259`, `python/apk_plugin_runner/loopback.py`). `APK_TELEMETRY_PORT` overrides `[telemetry] port`; 0 is off.
- `agent.toml`: `[agent] name, kind (protocol, vendor, service, worker), status (live, discovery-only, stub), title, summary`; `[telemetry] port`; `[config] reads`. A bad manifest exits 78.
- Command line: `-h`, `--help`, `help`, `-V`, `--version`; another argument exits 2 (`RUNNER/src/lib.rs:352-393`).
- Config keys per module section: `enabled`, `raise` (`on-sighting`, `always-on`, `compose`), `serves`, `topic`, `panels_expire_after_s`, `presence_protocols`, `presence_inactive_after_s`.
- Telemetry each 15 s `{uptime_s,pid,last_tick_age_s,image_rev,counters,state?,reason?}`; last will `incoming/state` = `unavailable`; agent states `listening`, `partial`, `unavailable`, `under_test`; `Agent/{state,detail,interface}`.
- Self-test: `outgoing/selftest` (`engaged`, `engage`, `on`, `true`, `1`, `yes`, `test`), `outgoing/selftest_run` (`self`, `own`, `bus`, `broker`, `device`, `hardware`, `all`; retained ignored); answers `selftest`, `selftest_result`, `selftest_report{module,depth,verdict,passed,failed,skipped,checks[{name,depth,outcome,detail}],refused?}`.
- `incoming/api` keys (`RUNNER/src/api.rs:134-232`): `token, kind, raise, serves, pod, siblings, build{runner_version,plugin_crate,plugin_version,contract_version,image_rev,node}, process{pid,uptime_s,agents}, liveness{last_tick_age_s,stall_after_s,tick_s,stall_detection,health_file}, loopback, broker{host,port,authenticated,ours}, config{source,value}, presence{online_devices}, selftest{engaged}, topics{leaf,direction,retained}`. The Python build block has `language` and no `runner_version` (`python/apk_plugin_api.py:187-199`).
- Panels (`RUNNER/src/panels.rs:95-580`, `python/apk_plugin_panels.py`): subscribes `System/Protocols/<token>/Device/#` and `System/Gui/Panels/+`; retained `{key,folder,device{type,model,resource,write_topic,serial,name,part?},source,placements[{at,frames[{path,content}]}]}`; 120 s adopt grace. `gui/manifest.json` keys `tree`, `device_depth`, `device_path`, `device_document`, `key_by` (`model`, `name`, `serial`), `bim{part,models}`; template marks `${model} ${family} ${slug} ${resource} ${name}`.
- Presence (`RUNNER/src/presence/`): tick 5 s, read back 3 s, adopt grace 120 s; retained `Discovery/<proto>/<id>`, `/record`, `/verified`; detail leaves `presence_topic, manufacturer, model, device_class, name, serial, notes`.
- Problems: retained `System/Problems/<token>/<key>` with codes `plugin_check_failed`, `job_failed`, `plugin_unavailable`, `plugin_down`; Python TTL 300 s.
- Jobs: queue 4; answer `{job_id,tool,ok,result,error,elapsed_ms}` (`RUNNER/src/jobs.rs`).
- MQTT clients: id `apk-<token>-<role>-<node>-<pid>-<nonce>` (`session.rs:223-226`), keepalive 30 s, maximum packet 4 MiB; Python ids `apk-plugin-<token>-<pid>` and `apkaudio-<token>-<name>-<pid>`.
- Public API: `main!`, `panel!`, `stamp!`, `elog!`, `Plugin`, `serve`, `serve_group`, `tick`, `at_stop`, `health_check`, `JobWorker`, `run_job_agent`, `Session`, `unkept`, `republish`, `presence::{seen,gone,retire,unlink,start}`, `loopback`. Python: `runner.{main,serve,at_stop,tick,config}`, `PluginApi`.

## Known defects seen in this audit

- `ENGINE/src/status/state.js:91-105` holds sample Wi-Fi network data that looks like data from a real network, in a public repository.
- The assembled status page repeats element ids across the `tabs-*.html` files (`graveyard-count-*`, `tab-maps`, `wifi-cad-heatmap-section`).
- The README states 50 graveyard rows; the code keeps 100.

## Audit coverage

Read, 2026-12-24: the Docker files, `README.md`, `SDK/README.md`, the SDK workflow, manifest and `.gitignore`, the Cargo manifests, `ENGINE/config.ini`, the engine sources under `ENGINE/src/` (Rust, `status.html`, `status/*.js`, `status/tabs-*.html`, `cad-wifi-heatmap*.js`), the runner sources (Rust, Python, scripts, `loopback-ports.ini`) and `SRC/check.sh`. The sources were read as a compacted listing: blank lines, comment-only lines, `use` lines, lines with only braces, attributes and in-file test modules were left out, and long lines were cut at 170 characters. Comments and the cut ends of long lines were therefore not all read.

Not read: `ENGINE/src/status.css`, `ENGINE/src/status/panels.css`, `ENGINE/src/vendor/`, the separate test and test-support files (`tests.rs`, `*_tests.rs`, `test_support.rs`, `fixtures.rs`, `test_*.py`), `RUNNER/vectors/panels.json`, `SRC/Cargo.lock`, `SDK/Documentation/`, `Documentation/`, and `SRC/members/` (separate repositories with their own contracts pages).
