# APK:plugins:Build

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

---

*© 2026 — Written & Maintained by Anthony P. Kuzub. MIT Licence.*
