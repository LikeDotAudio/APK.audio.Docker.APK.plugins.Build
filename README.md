# APK:discovery

The shared plugin image, and the one place every plugin container is started from by node role.

| | |
|---|---|
| **Recipe** | `Docker/Dockerfile` (targets `plugins`, `plugins-python`), `Docker/plugin-base.yml` (the service every plugin stack `extends:`), `Docker/docker-compose.yml` (`include:`s every `APK:plugin:*` stack) |
| **Images** | `apk-plugins:local` — every binary of the workspace `SRC/Cargo.toml`; `apk-plugins-python:local` — the same plus python3, paho-mqtt, psutil, pyserial, pyvisa and the two monitor probes |
| **Source** | `SRC/` (this repository — https://github.com/LikeDotAudio/APK.audio.Docker.APK.plugins.Build.git) — the workspace `SRC/Cargo.toml`, `SRC/Cargo.lock` and `SRC/RUNNER` (`apk-plugin-runner`); the members are each stack's own `SRC/`, plus `<repo>/contracts` |
| **Build context** | repo root — trimmed by `<repo>/.dockerignore`, the only ignore file a repo-root context reads with the legacy builder this bench has |
| **Capabilities** | file caps on `apk-milan` (net_raw, net_admin) and `apk-ptp` (net_raw, net_bind_service) and on nothing else |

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
| `discovery` | DANTE, RAVENNA, SAP, DNSSD, PRINTERS, NMOS, NMOS_CONTROL |
| `l2` | MILAN, PTP — the only two that add a capability |
| `sound` | SOUNDCARD_IN, SOUNDCARD_OUT (`/dev/snd`) |
| `vendors` | APPLETV, CHROMECAST, PLAYSTATION, NETBOX |
| `control` | OSC, MIDI (`/dev/snd`), AES70 |
| `instruments` | empty until VISA leaves the orchestrator and RS232 has a headless entry point |
| `puck` | SPACENAVIGATOR (`/dev/input`) — opt-in, only where one is plugged in |
| *(none)* | DESKTOP_MONITOR — every node |

## The runner

Every binary named `apk-*` is built on `SRC/RUNNER` (`apk-plugin-runner`): broker address and credentials
from the environment, its own `config.ini` published retained, a last will of `incoming/state = unavailable`,
a telemetry tick that also feeds the `apk-plugin-health` healthcheck, `selftest_run` answered for its own
module, and an exit (so Docker restarts it) when an agent thread returns or panics. `apk-osc`, `apk-midi` and
`apk-aes70` also take `apk_plugin_runner::republish` — the counted, never-waiting publish their pumps carried in
the orchestrator (PLAN-1120.01, PLAN-3317.01). Binaries that predate the
runner (`apkaudio-playstation`, `netbox-agent`, `netgear-agent`, `trendnet-agent`, `soundcard-to-webrtc`,
`webrtc-to-soundcard`) run as they are, with the healthcheck disabled.

PLAN-3316.01.

## Discovery Status Page & Dashboard

`apk-discovery-engine` serves a real-time web status dashboard and REST API on port `8120` (configured via `APK_DISCOVERY_HTTP_PORT`, default `:8120`):

```bash
# Open interactive status dashboard in browser
xdg-open http://127.0.0.1:8120/

# Query status JSON snapshot via CLI
curl -s http://127.0.0.1:8120/api/status | python3 -m json.tool

# Trigger an immediate active network sweep
curl -s -X POST http://127.0.0.1:8120/api/scan
```

### Endpoints

| Endpoint | Method | Format | Description |
|---|---|---|---|
| `/` or `/status` | `GET` | HTML / JSON | Visual status dashboard (returns JSON when requested with `Accept: application/json` or `?format=json`) |
| `/api/status` | `GET` | JSON | Complete snapshot: engine health, search vectors, discovered devices, wire listeners, plugins & events |
| `/api/devices` | `GET` | JSON | Discovered equipment inventory (SCPI, LXI, VISA instruments with make, model, IP, port, resource string) |
| `/api/looking-for` | `GET` | JSON | Exact search profile: active circling ports (5025, 111, 80), subnets, multicast groups, mDNS service types |
| `/api/events` | `GET` | JSON | Rolling buffer of recent discovery events |
| `/api/deaths` | `GET` | JSON | The graveyard — the last 50 things that stopped answering, why, and what was executed for it |
| `/api/scan` | `POST` | JSON | Triggers an immediate active network sweep across local subnets and ARP cache |

### What the status page shows

- **What is going on:**
  - Engine operational state (`ONLINE`, `SWEEPING`), total uptime, and circling interval (30s).
  - Next sweep countdown and time elapsed since last sweep.
  - Monitored network interfaces, host IPs, and ARP host count.
  - MQTT broker connection status (`127.0.0.1:1883`).
  - Dynamic plugin supervisor status (`Plugin-PTP`, `Plugin-SAP`, `Plugin-DANTE`, etc.) with running/stopped/buried state, what **Docker itself** reports (status, healthcheck, restart count, exit code), death count with cause, traffic triggers, and auto-reap inactivity timers.
- **What it is looking for:**
  - **Active Circling:** Local `/24` subnets, ARP cache sweep (`/proc/net/arp`), probing TCP 5025 (SCPI `*IDN?`), TCP 111 (VXI-11 RPC), and TCP 80 (HTTP LXI).
  - **Passive Wire Sniffers:** PTP IEEE 1588 (UDP 319/320), SAP/AES67 (UDP 9875), and mDNS/DNS-SD (UDP 5353).
  - **mDNS Service Types:** 13 registered media/audio services (`_airplay._tcp`, `_raop._tcp`, `_googlecast._tcp`, `_netaudio-arc._sub._audinate._udp`, `_audinate._udp`, `_ravenna._tcp`, `_nmos-node._tcp`, `_nmos-register._tcp`, `_oca._tcp`, `_ipp._tcp`, `_printer._tcp`, `_apple-midi._udp`, `_ndi._tcp`).
  - **Target Equipment Families:** Oscilloscopes, Arbitrary Waveform Generators, Digital Multimeters, Bench Power Supplies, LAN/GPIB Gateways.
- **What it has found:**
  - Discovered test and measurement instruments with make, model, family badge, IP:port, copyable VISA resource strings (`TCPIP0::<ip>::5025::SOCKET`, `TCPIP0::<ip>::INSTR`), serial number, firmware, raw `*IDN?` string, online/offline status, and first/last seen timestamps.
  - Discovered mDNS network services and endpoints.
  - Discovered PTP master clocks (identities, domains, message types).
  - Discovered SAP/AES67 audio streams and session names.
  - Live activity log with real-time stream of discovery events.
- **What has died:** the Graveyard tab — every entry that stopped answering, how long it was silent, the cause, how many retained topics were erased and which plugin container was executed for it. Live entries carry a `LIVE · Ns left` / `DYING · Ns left` countdown to their own TTL.

## Liveness — nothing is presumed alive

Discovery used to be a one-way ratchet: everything it ever saw stayed in the
status page and in the retained MQTT tree for ever, and the supervisor believed
a plugin was running because it had once started it. Switching a box off changed
nothing on screen. It does now.

**Three clocks, checked on every 10-second tick:**

| Clock | Applies to | Default | Env |
|---|---|---|---|
| Presence TTL | mDNS services, PTP clocks, SAP sessions | 120s of silence | `APK_PRESENCE_TTL_SECS` |
| Device TTL | actively probed VISA/LXI/SCPI devices — `max(TTL, 4 × sweep interval)` | 120s unreachable | *(derived)* |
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
   politely and kept on disk.

**The watchdog reads Docker back.** Every tick, the real state of every container
the supervisor believes is up is inspected over the Docker socket. Dead means:
vanished, `exited` (any code — a plugin that returns has stopped serving),
`dead`, `paused`, `removing`, `unhealthy` by its own healthcheck, or restarting
past three restarts. Each one is executed the same way. If the trigger traffic is
still live it is then rebuilt from scratch; a crash loop or a failing healthcheck
is left buried for the grave period instead of being relaunched into the same
loop. A container someone else started is adopted rather than fought over.

**And the engine itself is watched.** The retained `_engine/status` topic used to
say `online` for ever, including after the engine died. It now carries an MQTT
last will, so the broker publishes `{"status":"dead"}` there the moment the
engine's keepalive lapses.

### MQTT Discovery Engine Topics

| Topic | Retention | Description |
|---|---|---|
| `APK.audio/Discovery/_engine/status` | Retained | Engine operational status, timestamp, and monitored protocols. Carries a last will, so the broker sets it to `dead` if the engine stops answering |
| `APK.audio/Discovery/_engine/_Counter` | Retained | JSON document with discovery counter summary (`total_devices`, `online_devices`, `mdns_services`, `ptp_clocks`, `sap_sessions`, `visa_instruments`, `active_plugins`, `total_plugins`, `sweep_count`, `arp_hosts`, `events_count`) |
| `APK.audio/Discovery/_engine/_Counter/<field>` | Retained | Scalar leaf values for each metric (e.g. `.../_Counter/online_devices` -> `"2"`) |
| `APK.audio/Discovery/{proto}/{device_id}` | Retained | Discovered device presence document (PLAN-3318.01 standard) |
| `APK.audio/Discovery/{proto}/_event` | Ephemeral | Live discovery event stream |
| `APK.audio/Discovery/_lifecycle` | Ephemeral | Dynamic plugin container lifecycle: `launched`, `adopted`, `stopped` (idle), `died` (watchdog), `relaunched`, `executed` (source died) |
| `APK.audio/Discovery/_death` | Ephemeral | A discovered thing stopped answering: what it was, how long it was silent, which retained topics were erased, which plugin it orphaned |

---

*© 2026 — Written & Maintained by Anthony P. Kuzub. MIT Licence.*
