# DISCOVERY.Engine

**Read:** [Manual](Documentation/%F0%9F%A7%A9Manual%20and%20Artifacts/MANUAL.md) · [Contracts](Documentation/%F0%9F%A4%9DStandards%20and%20Protocols/CONTRACTS.md) · [Character](Documentation/%F0%9F%8F%9BPhilosophy/CHARACTER.md) · [Ideas](Documentation/%F0%9F%92%A1Notes%20and%20Ideas/DEVELOPMENT-IDEAS.md)

**Wiki:** [Documentation/README.md](Documentation/README.md) — principles, architecture, delivery.

The shared plugin image, and the one place every plugin container is started from by node role.

| | |
|---|---|
| **Recipe** | `Docker/Dockerfile` (target `plugins`), `Docker/Dockerfile.python` (target `plugins-python`, the Python plugins' image), `Docker/plugin-base.yml` (the services every plugin stack `extends:` — `plugin-host`, `plugin-bridge`, `plugin-host-python`), `Docker/docker-compose.yml` (`include:`s every `PLUGINS/PLUGIN.*` stack) |
| **Image** | `apk-plugins:local` — every binary of the workspace `SRC/Cargo.toml`. No Python: DESKTOP_MONITOR, SERIAL_COM, SPACENAVIGATOR and VISA are runner binaries like the rest; the one Python plugin (BLUETOOTH) runs on `apk-plugins-python:local` (`Dockerfile.python`: python3, paho, `RUNNER/python/apk_plugin_runner.py` — the Python twin of the runner — and an `apk-plugin-health` of the same name; no cargo). Built `--keep-going`: a crate that does not compile is named in `/usr/local/bin/FAILED` and each of its binaries is a stub that logs "not built", leaves "not built: …" in the health file (so `apk-plugin-health` reports "not built") and sleeps, so that one container stays up and reads unhealthy while the others ship (PLAN-3398.01). `--build-arg PLUGIN=<crate>` builds one crate for a development image |
| **Source** | `SRC/` (this repository — https://github.com/LikeDotAudio/APK.audio.Docker.APK.plugins.Build.git) — the workspace `SRC/Cargo.toml` and `SRC/Cargo.lock`, and two crates of its own: `SRC/ENGINE` (`apk-discovery-engine`) and `SRC/RUNNER` (`apk-plugin-runner`, plus the `apk-plugin-health` binary); the other members are each `PLUGINS/PLUGIN.*` stack's own `SRC/` (not BLUETOOTH, which is Python, nor SNMP and SQL, which are their own workspaces — SQL since PLAN-3406.01, so the broker image builds it without the plugins) and the `DATA.ESP32`, `DATA.NETWORK` and `INSTRUMENTS` stub crates, plus `apkaudio-contracts` from `NODE.BareMetal/SRC/contracts/rust` |
| **SDK** | `SDK/` — the public [APK.plugin.SDK](https://github.com/LikeDotAudio/APK.plugin.SDK)'s own files (root manifest, README, wiki, the reusable plugin CI `plugin-ci.yml`). The SDK repository is published from this monorepo by `.apk.scripts/publish_sdk.py` (runner + contracts, tagged `sdk-vX.Y`); plugins pin the tag, and `SRC/Cargo.toml`'s `[patch]` points it back here (PLAN-3397.01). Plugin members are listed through the `SRC/members/` links for the same reason |
| **Containers** | `APK-Discovery-Engine` (host network, uid 1000, `NET_BIND_SERVICE` only, serves `:8120`, no Docker socket — it asks DockTor over the bus), `profiles: [discovery]`; `plugins-image` (`profiles: [build]`) only builds the image |
| **Build context** | repo root — trimmed by `<repo>/.dockerignore`, the only ignore file a repo-root context reads with the legacy builder this bench has |
| **Capabilities** | file caps on `apk-milan` (net_raw), `apk-ptp` (net_raw, net_bind_service), `apk-ping` (net_raw), `apk-aes67` and `apk-discovery-engine` (net_bind_service), and on nothing else — see the Dockerfile |

## Node roles

A terminal node declares its role, not its plugins:

| Role | Command |
|---|---|
| audio LAN listener | `COMPOSE_PROFILES=discovery,l2` |
| instrument bench | `COMPOSE_PROFILES=instruments,control` |
| the lot | `COMPOSE_PROFILES=discovery,l2,sound,control,vendors,instruments` |

`switches` (one Netgear/TRENDnet container per switch, needs `APK_NETGEAR_HOST` / `APK_TRENDNET_HOST`) and
`netbox-sync` (the one-shot writer, needs `NETBOX_API_TOKEN_WRITE`) are opt-in on top of a role.

| Profile | Stacks |
|---|---|
| `discovery` | the engine, DANTE, RAVENNA, SAP, DNSSD, PRINTERS, NMOS, NMOS_CONTROL, PING (`net_raw`), BLUETOOTH (Python, also under `baremetal`) |
| `l2` | MILAN, PTP (`net_raw`) |
| `sound` | SOUNDCARD_IN, SOUNDCARD_OUT (`/dev/snd`), AES67 (also under its own `aes67` profile) |
| `vendors` | APPLETV, CHROMECAST, PLAYSTATION, NETBOX, NDI |
| `control` | OSC, MIDI (`/dev/snd`), AES70 |
| `instruments` | SERIAL_COM (raised by the engine when a serial port is present), VISA (`apk-visa`, out of the orchestrator since PLAN-3316.01 step 6.6) |
| `switches` | NETGEAR, TRENDNET, SNMP |
| `netbox-sync` | NETBOX's one-shot `netbox-sync` writer |
| `puck` | SPACENAVIGATOR (`/dev/input`) — opt-in, only where one is plugged in |
| `desktop` | DESKTOP_MONITOR — only a workstation with a screen (PLAN-3410.01); no plugin is profile-less |

Every `PLUGINS/*/Docker/docker-compose.yml` says at its top level whether it belongs on this list: `x-apk-plugin: true` (include me) or `x-apk-standalone: "<why not>"`. Compose has no glob `include:`, so the list is written by hand, and DockTor's `K8/plugin-includes.sh` (run by `K8/naming.sh`) fails when the list and the folder disagree, or when an included service has no profile (PLAN-3395.01). `PLUGIN.BLUETOOTH` is included and runs on `apk-plugins-python:local` (`plugin-host-python`). `PLUGIN.SQL` has no compose file.

## The runner

Every binary named `apk-*` is built on `SRC/RUNNER` (`apk-plugin-runner`): broker address and credentials
from the environment, its own `config.ini` published retained, a last will of `incoming/state = unavailable`,
a telemetry tick that also feeds the `apk-plugin-health` healthcheck, `selftest_run` answered for its own
module, its self-description retained at `incoming/api`, and an exit (so Docker restarts it) when an agent
thread returns or panics, or when an agent that has called `tick()` stops calling it (one stall clock per
agent, so a ticking sibling cannot hide a wedged one). SIGTERM/SIGINT exit 143 within a second, and
`plugin-base.yml` adds `init: true`, so a `docker stop` is never a SIGKILL. `apk-osc`, `apk-midi` and `apk-aes70` also take `apk_plugin_runner::republish` — the
counted, never-waiting publish their pumps carried in the orchestrator (PLAN-1120.01, PLAN-3317.01).
`apkaudio-playstation`, `netbox-agent`, `netgear-agent` and `trendnet-agent` moved onto the runner in PLAN-3316.01
step 7 and keep the base healthcheck; `soundcard-to-webrtc` and `webrtc-to-soundcard` moved onto it in
PLAN-3402.01 (their `--broker`/`--broker-port` still work: argv is written to `MQTT_HOST`/`MQTT_PORT` before
the runner reads them). The one-shot `netbox-sync` is the one binary not on it.
`incoming/api` names three versions — `build.runner_version`, the plugin crate's own `build.plugin_version`
(stamped by `stamp!`, which `main!` calls) and `build.contract_version` (PLAN-3407.01). The Python plugins
publish the same document through `RUNNER/python/apk_plugin_api.py`; `RUNNER/python/check-api-shape.py`
fails when the two languages differ in top-level keys or in those two `build` keys. They run on
`RUNNER/python/apk_plugin_runner.py` (`runner.main(token=…, config_ini=…, self_test=…, run=[…])`), the
Python twin of `main!`: config, last will, telemetry, self test, `incoming/api`, health file, per-agent
stall watchdog and the same exit codes; `RUNNER/python/test_apk_plugin_runner.py` checks it against
`RUNNER/src/lib.rs` and `contracts/rust`. `PLUGINS/_template/python` is the template's Python twin
(`new-plugin.sh NAME ROLE --python`).
**Loopback telemetry (ROAD-3472, ROAD-3478).** A binary that says `main!(…, manifest = "agent.toml")` (Python:
`runner.main(…, manifest="agent.toml")`) serves `GET /status` and `GET /telemetry` on `127.0.0.1` at its
agent.toml's `[telemetry] port`: `running` until it calls `loopback::packet_received()` (Python
`runner.packet_received()`) for a packet off its own wire, `serving` after, `failed` after `loopback::fatal`,
`stub` for a stub manifest; NODE.BareMetal's supervisor polls it. Every runner publish is counted
(`messages_published` / `publish_failures`), and the `incoming/telemetry` tick carries the same `counters`
block. Ports come from ONE range, `RUNNER/loopback-ports.ini` (8190–8259); each agent's port lives in its own
agent.toml, and `RUNNER/check-loopback-ports.py` (run by `SRC/check.sh`; `--next` prints a free one) refuses a
port outside the range or claimed twice. `APK_TELEMETRY_PORT` moves one process (0 = off).
Its `kind` is `plugin` unless the binary says `main!(kind = "worker", …)`, and its `pod` is the `POD.*`
folder on the crate's own source path (stamped by `stamp!`; an unstamped binary takes the runner's) — never
a constant, so Worker-WIRELESS_CSV reads as a POD.THIN worker in GET /plugins.
A plugin that names `panels = [family]` in `main!` (or calls `panel!`) has every device it publishes under
`…/<token>/Device/<category>/<device>` presented retained at `APK.audio/System/Gui/Panels/<key>`, bound from
its compiled-in `gui/manifest.json` + `gui/<family>/<family>.json`, and emptied when the device goes
(`RUNNER/src/panels.rs`, PLAN-3413.01). CHROMECAST is the first. A Python plugin gets the same from
`runner.main(…, panels=["family"])` (`RUNNER/python/apk_plugin_panels.py`, the panels.rs twin; both run
`RUNNER/vectors/panels.json`, so the two cannot drift).

**What an agent takes from the runner instead of writing it again** (audit 2026-10-30):

- `apk_plugin_runner::session::Session` — the agent's own MQTT session: `Session::new(token, role).to(host, port)`,
  then `.capacity(n)`, `.max_packet(bytes)`, `.last_will(topic, payload)`, `.keep_alive(d)`, and
  `.connect()` / `.spawn_drained()`. Credentials from `broker_auth`, keep-alive 30 s, reconnects paced by
  `broker_backoff` (`session::paced`), and a client id `apk-<token>-<role>-<node>-<pid>-<nonce>` that is unique
  per node and per process — a fixed id (`"apkaudio-dnssd"`) on two benches sharing a broker kicked one off for ever.
  The runner's own sessions, `republish::publisher`, the presence session and the engine's two sessions use it.
- `apk_plugin_runner::unkept::{say, try_say, forget, restate, report, report_first, publications_of}` — the
  unkept (QoS 0, never retained) statements twelve hunters each carried a private copy of.
- `apk_plugin_runner::jobs::{JobWorker, run_job_agent, JobLane, failure, job_id_of}` — the worker job loop
  (`outgoing/job` in, `incoming/result` out, the job on its own thread so pings keep flowing) seven workers carried.

`fix/foundations.md` of the 2026-10-30 remediation and each module's rustdoc carry the exact usage.

PLAN-3316.01.

## Discovery Status Page & Dashboard

`apk-discovery-engine` serves a real-time web status dashboard and REST API on port `8120` (configured via `APK_DISCOVERY_HTTP_PORT`, default `:8120`):

```bash
# Open interactive status dashboard in browser
xdg-open http://127.0.0.1:8120/

# Query status JSON snapshot via CLI
curl -s http://127.0.0.1:8120/api/status | jq .

# Trigger an immediate active network sweep
curl -s -X POST http://127.0.0.1:8120/api/scan
```

### One page, two doors

`SRC/ENGINE/src/status.html` is the only copy of this page. The OS window
(`PODS/POD.THIN/OS/Discovery Engine/index.html`) is written from it — edit
here, then:

```bash
python3 .apk.scripts/sync_discovery_page.py          # writes the OS copy (./vendor/ -> ../vendor/) and the heatmap copy
bash .apk.scripts/check.sh discoverypage             # drift + the page's own tests
```

The page links, and this server serves, `./cad-wifi-heatmap.js`,
`./vendor/apk-table/apk-table.{js,css}` and `./vendor/apk-contracts/apk-tokens.css`.
It reads the brand and state tokens (`var(--apk-accent)`, `var(--apk-state-*)`),
draws every table with APKTable, finds the engine at `/discovery/api`, then
`:8120`, then the bundled snapshot, and hides its own brand bar inside an OS
window. Rebuild `DISCOVERY.Engine`, `WEB.OsApi` and `WEB.Frontend-Assets` to see
a change on both doors.

### Endpoints

| Endpoint | Method | Format | Description |
|---|---|---|---|
| `/` or `/status` | `GET` | HTML / JSON | Visual status dashboard (returns JSON when requested with `Accept: application/json` or `?format=json`) |
| `/api/status` | `GET` | JSON | Complete snapshot: engine health, search vectors, discovered devices, wire listeners, Dante (`dante`), plugins & events |
| `/api/devices` | `GET` | JSON | Discovered equipment inventory (SCPI, LXI, VISA instruments with make, model, IP, port, resource string) |
| `/api/looking-for` | `GET` | JSON | Exact search profile: active circling ports (5025, 111, 80), subnets, multicast groups, mDNS service types, and the bus topics read back from the Dante controller (`bus_subscriptions`) |
| `/api/dante` | `GET` | JSON | What the Dante controller (`apkaudio-dante`, `Plugin-DANTE`) has published: every device (make/model, MAC, address, tx/rx counts, sample rate, clock role, subscription summary, liveness), the routing matrix (rx channel ← tx channel@device, status) and where it came from, the tx side, every flow (`flows`, and per device `flows` / `flow_count` / `inferred_flow_count`), and recent controller events. Also the `dante` key of `/api/status` |
| `/api/dante/flows` | `GET` | JSON | Every Dante flow, channels nested: device, `tx`/`rx`, id, multicast, address:port, rate/encoding/latency, peer, `origin` (`reported` by the device, or `inferred` from its subscriptions), and per channel its slot, number, resolved name and — RX — the `source` it subscribes to, or — TX — the `destinations` subscribed to it, each with status |
| `/api/roster` (alias `/api/bench`) | `GET` | JSON | The bench as devices: every address with the services heard from it — mDNS, PTP, SAP, VISA, ping and `dante` — folded into one row, with its stable `key` (`mac:…` / `res:…` / `addr:…`), `vendor` (MAC OUI, else Dante/`*IDN?` manufacturer), `hostname`, every `addresses` it was heard at, and each service's own `address` |
| `/api/events` | `GET` | JSON | Rolling buffer of recent discovery events |
| `/api/deaths` (alias `/api/graveyard`) | `GET` | JSON | The graveyard — the last 50 things that stopped answering, why, and what was executed for it |
| `/api/scan` (alias `/api/sweep`) | `POST` | JSON | "Sweep Network Now": revokes all trust first — everything found is unverified at once, the VISA hunter is asked to rescan — then sweeps; only what answers as itself comes back |
| `/api/discovery/sweep` | `GET` / `POST` | JSON | The capture-point panel's view of the engine's sweep, and a sweep now *without* revoking trust |
| `/api/resurrect` | `POST` | JSON | Re-probe one graveyard row (`id` in the body or `?id=`); it comes back only if the probe answers |
| `/api/resurrect-all` | `POST` | JSON | The same for every row, six probes at a time |
| `/api/kick` | `POST` | JSON | Bring a supervised plugin up by hand, bypassing the traffic requirement and the grave |
| `/api/visa/refresh` | `POST` | JSON | Refresh one VISA instrument: `*IDN?` from here for a LAN/GPIB one, or ask the VISA agent on the bus for a serial one; 503 if the engine has no bus |
| `/api/capture-points` | `GET` | JSON | Capture points as the plugins' topic trees describe them (`?category=protocol/type`) |
| `/api/capture-points/verify` | `POST` | JSON | Probe one capture point (`id`) from the engine now |
| `/cad-wifi-heatmap.js`, `/vendor/apk-table/apk-table.{js,css}`, `/vendor/apk-contracts/apk-tokens.css` | `GET` | JS / CSS | The page's kit, compiled in (`routes/assets.rs`) |

### What the status page shows

- **What is going on:**
  - Engine operational state (`ONLINE`, `SWEEPING`), total uptime, and circling interval (30s).
  - Next sweep countdown and time elapsed since last sweep.
  - Monitored network interfaces, host IPs, and ARP host count.
  - MQTT broker connection status (`127.0.0.1:1883`).
  - Dynamic plugin supervisor status (`Plugin-PTP`, `Plugin-SAP`, `Plugin-DANTE`, etc.) with running/stopped/buried state, what **Docker itself** reports (status, healthcheck, restart count, exit code), death count with cause, traffic triggers, and auto-reap inactivity timers.
- **What it is looking for:**
  - **Active Circling:** candidates from the hosts PLUGIN.PING heard (`ping_hosts`), the kernel ARP cache (`/proc/net/arp`) and a port sweep of the candidate `/24`s, probing TCP 5025 (SCPI `*IDN?`), TCP 111 (VXI-11 RPC), and TCP 80 (HTTP LXI). The engine sends no ARP of its own and holds no NET_RAW.
  - **Passive Wire Sniffers:** PTP IEEE 1588 (UDP 319/320), SAP/AES67 (UDP 9875), and mDNS/DNS-SD (UDP 5353).
  - **mDNS Service Types:** 13 registered media/audio services (`_airplay._tcp`, `_raop._tcp`, `_googlecast._tcp`, `_netaudio-arc._sub._audinate._udp`, `_audinate._udp`, `_ravenna._tcp`, `_nmos-node._tcp`, `_nmos-register._tcp`, `_oca._tcp`, `_ipp._tcp`, `_printer._tcp`, `_apple-midi._udp`, `_ndi._tcp`).
  - **Target Equipment Families:** Oscilloscopes, Arbitrary Waveform Generators, Digital Multimeters, Bench Power Supplies, LAN/GPIB Gateways.
- **What it has found:**
  - Discovered test and measurement instruments with make, model, family badge, IP:port, copyable VISA resource strings (`TCPIP0::<ip>::5025::SOCKET`, `TCPIP0::<ip>::INSTR`), serial number, firmware, raw `*IDN?` string, online/offline status, and first/last seen timestamps.
  - Discovered mDNS network services and endpoints.
  - Discovered PTP master clocks (identities, domains, message types).
  - Discovered SAP/AES67 audio streams and session names.
  - The **Dante** tab: every device the Dante controller has interrogated (channel counts, sample rate, clock role and lock, subscription health) and the routing matrix grouped by receiving device — read back off the bus, not heard on a wire. Its **Flows** section lists every flow per device (TX/RX, id, unicast/multicast, address:port, format, peer, channel count, a `REPORTED` / `INFERRED` badge); click one for its channels and their sources or receivers.
  - Live activity log with real-time stream of discovery events.
- **How it ties together:** every IP, MAC, vendor and device name on every tab is a link. A device name, IP or MAC opens that device's **card** (`#device=<key>`, so it survives a reload) — its vendor, MAC, every address, identity, and the raw rows from every wire that name it (ping, Dante channels and routes, PTP clocks, mDNS, SAP, deaths, recent activity), plus other devices from the same vendor. The **IP Addresses**, **MAC Addresses** and **Vendors** tabs index the same roster by those keys.
- **What has died:** the Graveyard tab — every entry that stopped answering, how long it was silent, the cause, how many retained topics were erased and which plugin container was executed for it. Live entries carry a `LIVE · Ns left` / `DYING · Ns left` countdown to their own TTL.

## Liveness — nothing is presumed alive

Discovery used to be a one-way ratchet: everything it ever saw stayed in the
status page and in the retained MQTT tree for ever, and the supervisor believed
a plugin was running because it had once started it. Switching a box off changed
nothing on screen. It does now.

**Four clocks, checked on every 10-second tick:**

| Clock | Applies to | Default | Env |
|---|---|---|---|
| Presence TTL | mDNS services, PTP clocks, SAP sessions | 120s of silence | `APK_PRESENCE_TTL_SECS` |
| Device TTL | actively probed VISA/LXI/SCPI devices — `max(TTL, 4 × sweep interval)` | 120s unreachable | *(derived)* |
| Dante TTL | Dante devices read off the bus — `3 × TTL` with no evidence from the controller, a `dante` mDNS announcement, or PTP from the device's address | 360s | *(derived)* |
| Grave period | how long an executed container stays down | 60s | `APK_PLUGIN_GRAVE_SECS` |

**A death is merciless.** When an entry outlives its TTL:

1. It is **removed** from the live maps — no ghost row, no "last seen 3 days ago".
2. Every retained topic it owned is **erased** from the broker with a zero-length
   retained publish: its presence document, its canonical `{proto}:{id}` twin and,
   for a VISA instrument, the whole mirrored `System/Protocols/visa/Device/…` leaf
   set. The retained tree answers *what is on this network now*, so a corpse
   leaves nothing in it.
3. The death goes out as an ephemeral event on `APK.audio/Discovery/_death` and on
   the protocol's `_event` stream, and lands in `/api/deaths` and the Graveyard tab.
4. If it was the **last live source** for a supervised plugin, that plugin's
   container is **SIGKILLed and force-removed** (`kill -s KILL` then `rm -f -v`) —
   not stopped, not kept. It has nothing left to talk to. Idle is different: a
   plugin that has merely gone quiet past `APK_INACTIVITY_SECS` is still stopped
   politely and kept on disk — except the always-on listeners (PTP, SAP, OSC,
   Milan today), which nothing on the wire can raise again once stopped, so the
   reaper never takes them and no death orphans them (kept raised by
   `coordinator/tick/always_on.rs`).

   **The launch table is declared, not listed** (ROAD-3437 step 3A,
   `ENGINE/src/launcher/declared.rs`). Every plugin service in the compose tree
   carries `audio.apk.raise` (`on-sighting` | `always-on` | `compose`) and
   `audio.apk.serves` (its protocol tokens), equal to its own config.ini
   `[token]` `raise`/`serves` — `.apk.scripts/check.sh raise-labels` holds the two
   together. The engine reads them from its compose file and every file it
   `include:`s (in the image: `/opt/apk/compose`, `APK_COMPOSE_PATH`); once a plugin
   has run, the `raise`/`serves` of its retained `incoming/api` override the label.
   `on-sighting` and `always-on` are supervised, `compose` is left alone. The key
   is the compose service name (`milan`); a token that differs (`avb`) finds it
   through `serves`. Each `/api/status` `plugins[]` row says
   `always_on`, so a reader (`.apk.scripts/smoke.py`) tells a parked on-demand plugin
   from an always-on one that is down.

**Dante is read back off the bus, and dies two ways.** The engine subscribes to
the Dante controller's branch (topics below). A device dies when the controller
publishes its snapshot with `"online": false` (a departure), or when nothing has
vouched for it inside the Dante TTL. Its death erases the retained `snapshot`,
the fourteen device leaves and every tx channel's leaves under
`System/Protocols/dante/Device/{name}/`, and the engine's own flow topics under
`Discovery/dante/_flow/{name}/`; the presence document at
`Discovery/dante/{id}` is the plugin's own status record and is left for it to
mark `lastOffline`. A zero-length snapshot is a *retirement* (a rename, or the
echo of that erasure), never a death.

Because the controller's reports are the output of a plugin this engine
supervises, three rules keep that from becoming a loop:

- **A replay is not evidence.** Retained snapshots replayed on subscribe may
  create an entry but never refresh one; anything no wire confirms within the
  Dante TTL is erased — that is how a dead controller's ghosts leave the tree.
- **Independent wires count.** PTP from the device's address (every Dante box is
  a PTP clock) and `dante` mDNS keep a device alive whether or not the controller
  is up, so the plugin's liveness and its devices' liveness are not one fact
  seen twice.
- **Only a live departure can orphan `Plugin-DANTE`.** A live Dante device vetoes
  orphaning the plugin when its mDNS sources die. A Dante device's death orphans
  the plugin only when a *running* controller reported it gone; death by silence
  never does, or a relaunched controller would be executed for its predecessor's
  stale entries, round and round. A crashed controller is the watchdog's business,
  a quiet one the idle reaper's. The controller's live reports *touch* the
  plugin's idle timer; they can never launch it.

**The watchdog reads Docker back.** Every tick, the real state of every container
the supervisor believes is up is inspected over the Docker socket. Dead means:
vanished, `exited` (any code — a plugin that returns has stopped serving),
`dead`, `paused`, `removing`, `unhealthy` by its own healthcheck, or restarting
past three restarts. Each one is executed the same way. If the trigger traffic is
still live it is then rebuilt from scratch; a crash loop or a failing healthcheck
is left buried for the grave period instead of being relaunched into the same
loop. A container someone else started is adopted rather than fought over.

**Docker is DockTor's, asked over the bus.** The engine holds no Docker socket,
not even a narrowed one, and is not in the `docker` group: DockTor is the only
holder (Dockers golden rule, law 9). The launcher publishes each call on
`APK.audio/System/ContainerManager/docker/request` as `{id, reply, method, path}`
and DockTor answers on `reply` (under `…/ContainerManager/docker/reply/`) with
`{id, status, body}` (`ENGINE/src/launcher/docker/bus.rs`;
MANAGER.Docktor `SRC/manager/docker_bus.py`). DockTor forwards
`GET /containers/<n>/json`, `POST …/start`, `…/stop?t=`, `…/kill?signal=` and
`DELETE /containers/<n>?force=&v=` for names matching `^(Plugin-|APK-|apk-)`,
keeps a container's inspect in its own storage (`docker-kept/` in the
`docktor-storage` volume) just before it executes it, and raises it again on
`POST /apk/recreate/<n>`. Everything else is a 403. The engine never sends a
create body. Unanswered for 8 s, a call is `None` and the next 20 s fail fast;
DockTor down means no plugin is raised or reaped until it is back. **The one
exception:** run bare on a host (`cargo run`), where the daemon's socket exists,
the engine uses `/var/run/docker.sock` (`APK_DOCKER_SOCKET`) directly — the
stack mounts no socket, so in a container that path never exists. The engine
says which at start-up: `🐳 Docker: DockTor over the bus …` or `🐳 Docker: the
Docker socket … directly (bare-host run …)` (`launcher/docker/socket.rs` `route`).

**Tunables in `ENGINE/config.ini`** (compiled in; `APK_ENGINE_CONFIG` names a
file to read instead): `[sweep] candidate_subnets`, the /24s the unknown-device
sweep probes beyond the host's own interfaces' (which are derived, not listed).
`APK_DISCOVERY_SUBNETS` adds more at run time.

**Environment** (`ENGINE/src/boot/config.rs`): `MQTT_HOST` (default `127.0.0.1`), `MQTT_PORT` (1883),
`APK_DISCOVERY_HTTP_PORT` (8120), `APK_DISCOVERY_INTERVAL_SECS` (30, the circling interval),
`APK_INACTIVITY_SECS` (300, the idle reaper), `APK_COMPOSE_PATH` (the compose file whose labels are the launch table), `APK_PRESENCE_TTL_SECS` (120), `APK_PLUGIN_GRAVE_SECS` (60).

**No presence for serial ports or USB devices.** The Serial tab and
`/api/status` list them; nothing is written under `Discovery/serial_com/` or
`Discovery/usb/`, because nothing links to or reads those documents.

**And the engine itself is watched.** The retained `_engine/status` topic used to
say `online` for ever, including after the engine died. It now carries an MQTT
last will, so the broker publishes `{"status":"dead"}` there the moment the
engine's keepalive lapses.

### MQTT Discovery Engine Topics

| Topic | Retention | Description |
|---|---|---|
| `APK.audio/Discovery/_engine/status` | Retained | Engine operational status, timestamp, and monitored protocols. Carries a last will, so the broker sets it to `dead` if the engine stops answering |
| `APK.audio/Discovery/_engine/_Counter` | Ephemeral — sent when a value changes, and every 30 s regardless; stale retained copies are cleared at engine start | JSON document with discovery counter summary (`total_devices`, `online_devices`, `mdns_services`, `ptp_clocks`, `sap_sessions`, `visa_instruments`, `active_plugins`, `total_plugins`, `sweep_count`, `arp_hosts`, `events_count`, `dante_devices`, `dante_subscriptions`, `dante_flows`, `dante_flow_channels`) |
| `APK.audio/Discovery/_engine/_Counter/<field>` | Ephemeral (as above) | Scalar leaf values for each metric (e.g. `.../_Counter/online_devices` -> `"2"`) |
| `APK.audio/Discovery/{proto}/{device_id}` | Retained | Discovered device presence document (PLAN-3318.01 standard) — ONLY for a `{proto}` no hunter owns. A token whose runner's retained `System/Protocols/{proto}/incoming/api` declares `presence_protocols` (in its `config.value`) is the hunter's: the engine writes nothing under it, erases nothing under it, and retracts what it wrote there before the config arrived |
| `APK.audio/Discovery/{proto}/_event` | Ephemeral | Live discovery event stream |
| `APK.audio/Discovery/_lifecycle` | Ephemeral | Dynamic plugin container lifecycle: `launched`, `adopted`, `stopped` (idle), `died` (watchdog), `relaunched`, `executed` (source died) |
| `APK.audio/Discovery/_death` | Ephemeral | A discovered thing stopped answering: what it was, how long it was silent, which retained topics were erased, which plugin it orphaned. `kind` is `mdns` \| `ptp` \| `sap` \| `device` \| `dante` |
| `APK.audio/Discovery/dante/_flow/{device}/{tx\|rx}-{id}` | Retained | One Dante flow the device reported, as JSON (`/api/dante/flows` shape): channels nested with names resolved and the routing joined. Published only when it changes; zero-length when the flow disappears; erased with its device on death |
| `APK.audio/Discovery/dante/_flow/{device}/rx-from-{peer}` | Retained | One receive flow the engine **inferred** (`"origin": "inferred"`) by grouping the device's subscriptions to `{peer}` — for devices that list RX flows without their channels, or no flows at all. The routing, not a stream the device vouched for |
| `APK.audio/Discovery/dante/_flows` | Retained | JSON array, one summary row per flow (`key`, `topic`, device, direction, id, origin, cast, address, port, format, peer, `channel_count`) — channels are counted, not nested. Published on change |
| `APK.audio/Discovery/dante/_event` | Ephemeral | The engine's own Dante transitions: `dante_device_found`, `dante_device_left`, `dante_device_back`, `dante_device_cleared` |

#### Topics the engine subscribes to (read back from the Dante controller)

Resubscribed on every connect (the session is clean). The engine does not link
`apkaudio-dante`; the bus is the only coupling, and the JSON is read tolerantly —
an unknown field is ignored, a missing one blanks one column.

| Topic | Retention | What the engine does with it |
|---|---|---|
| `APK.audio/System/Protocols/dante/Device/+/snapshot` | Retained | JSON `model::Device`. Upserts `dante_devices` (keyed by the topic segment) and folds it into the roster as `wire: "dante"` services under its primary address. Its `flows` (plus RX flows inferred from its `subscriptions`) become the `Discovery/dante/_flow/…` tree. `"online": false` → death on the next tick. Zero-length → retired |
| `APK.audio/System/Protocols/dante/Routing` | Retained | JSON array of `model::Subscription` — the whole matrix. Preferred over the snapshots' own `subscriptions`; drives `dante_subscriptions` and the Dante tab's matrix. Zero-length → cleared |
| `APK.audio/System/Protocols/dante/Event` | Ephemeral | One controller event `{kind, device, ts, …}`. Refreshes the named device, kept in a 50-entry ring for `/api/dante`; everything but metering and `device_updated` goes to the activity log |
| `APK.audio/System/Protocols/+/incoming/api` | Retained | Each runner plugin's self-description. A `presence_protocols` in its `config.value` hands `Discovery/{token}/` to that hunter (see the presence row above). Not `…/{token}/config`: NODE.BareMetal overwrites several of those with its own manager document |
| `APK.audio/System/Protocols/ping/Device/+` | Live | PLUGIN.PING's answering hosts (`ping_hosts`): the unknown-device sweep's candidates, in place of an ARP sweep of its own |


## Build and test

```bash
SRC/check.sh            # this repo's gate: engine + runner cargo tests, the Python runner tests,
                        # check-api-shape.py, plugin-base.yml vs plugin-volumes.yml (135 + 69 + 25, 2026-10-30)
docker compose -f 'PODS/POD.THICK/DISCOVERY.Engine/Docker/docker-compose.yml' --profile build build   # from the repo root
```

## Philosophy

- **Unreachable is dead.** Nothing is presumed alive: every entry has a TTL, a death erases its retained topics with zero-length publishes, and a replayed retained snapshot may create an entry but never refresh one (`ENGINE/src/state/graveyard/`, `ENGINE/src/state/trust.rs`, the Liveness section above).
- **Identity is not an address.** The roster keys a device by a fixed resource identity, else its MAC, and only last by address (`res:…` / `mac:…` / `addr:…`, `ENGINE/src/state/roster/place.rs`); a MAC contradicted by the ARP table is not trusted.
- **Least privilege, measured.** The engine is uid 1000 with only `NET_BIND_SERVICE` and no Docker socket; Docker is asked of DockTor over the bus, which applies a name and verb allow-list and accepts no create body (`ENGINE/src/launcher/docker/bus.rs`, MANAGER.Docktor `SRC/manager/docker_bus.py`); file capabilities go on five binaries and nothing else (`Docker/Dockerfile`, `setcap`).
- **A node declares its role, not its plugins.** Plugins start by compose profile, and the engine raises one only when the wire asks for it (`Docker/docker-compose.yml` header; `ENGINE/src/launcher/`).
- **One owner per topic family.** The engine writes presence under `Discovery/{proto}/` only where no hunter's `incoming/api` claims `presence_protocols` (`MQTT Discovery Engine Topics` above).
- **The bus is the only coupling.** Dante is read back off the controller's retained topics, tolerantly — an unknown field is ignored, a missing one blanks a column; the engine does not link `apkaudio-dante`.
- **No hard-coded discovery lists.** The candidate subnets are tunables in `ENGINE/config.ini`, the host's own /24s are derived each pass (`ENGINE/src/scanner/subnets.rs`).
- **Say when you die.** `_engine/status` carries a last will of `{"status":"dead"}` (`ENGINE/src/reporter.rs`).
- **A probe asks, it does not assume.** Resurrect, refresh and verify re-run the real probe and change nothing unless it answers (`ENGINE/src/http_server/routes/graveyard.rs`, `visa.rs`).

Plans for this repo live in the house roadmap, `Documentation/🛣Roadmap/roadmap.htm` in APK.audio.

---

*© 2026 — Written & Maintained by Anthony P. Kuzub. MIT Licence.*

<!-- wiki:smoke -->
**Smoke test** — ✅ PASS 38/38 since 2026-11-12 00:15 EST — [results](Documentation/%F0%9F%A7%A9Manual%20and%20Artifacts/SMOKE.md)
<!-- /wiki:smoke -->
