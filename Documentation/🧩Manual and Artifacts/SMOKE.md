# Smoke test — DISCOVERY.Engine

Is `DISCOVERY.Engine` deployed? Written by `.apk.scripts/smoke.py` from the module's own shape; what each check means is in that script's header.

← [Wiki home](../README.md)

**❌ FAIL** — 33/34 checks, since 2026-10-30 18:07 EDT

| Check | Target | Result | Detail |
|---|---|---|---|
| pushed | [APK.audio.Docker.APK.plugins.Build](https://github.com/LikeDotAudio/APK.audio.Docker.APK.plugins.Build.git) | ✅ | HEAD is on origin |
| container | `Plugin-AES67` | ✅ | running, healthy |
| container | `Plugin-AES67-Loopback` | ✅ | one-shot, exited 0 |
| container | `Plugin-AES70` | ✅ | on-demand, parked (exited 143) — raised by the engine when asked |
| container | `Plugin-APPLETV` | ✅ | running, healthy |
| container | `Plugin-CHROMECAST` | ✅ | running, healthy |
| container | `Plugin-DANTE` | ✅ | running, healthy |
| container | `Plugin-DESKTOP_MONITOR` | ✅ | running, healthy |
| container | `APK-Discovery-Engine` | ✅ | running, healthy |
| container | `Plugin-DNSSD` | ✅ | running, healthy |
| container | `APK-Docker-Gate` | ✅ | running, healthy |
| container | `Plugin-MACHINE` | ❌ | not on this machine |
| container | `Plugin-MIDI` | ✅ | running, healthy |
| container | `Plugin-MILAN` | ✅ | running, healthy |
| container | `Plugin-NDI` | ✅ | running, healthy |
| container | `Plugin-NETBOX` | ✅ | running, healthy |
| container | `Plugin-NETBOX-Sync` | ✅ | one-shot, exited 0 |
| container | `Plugin-NETGEAR` | ✅ | running, healthy |
| container | `Plugin-NMOS` | ✅ | running, healthy |
| container | `Plugin-NMOS_CONTROL` | ✅ | running, healthy |
| container | `Plugin-OSC` | ✅ | running, healthy |
| container | `Plugin-PING` | ✅ | running, healthy |
| container | `Plugin-PLAYSTATION` | ✅ | on-demand, parked (exited 143) — raised by the engine when asked |
| container | `Plugin-PRINTERS` | ✅ | running, healthy |
| container | `Plugin-PTP` | ✅ | running, healthy |
| container | `Plugin-RAVENNA` | ✅ | running, healthy |
| container | `Plugin-SAP` | ✅ | running, healthy |
| container | `Plugin-SERIAL_COM` | ✅ | running, healthy |
| container | `Plugin-SNMP` | ✅ | running |
| container | `Plugin-SOUNDCARD_IN` | ✅ | running, healthy |
| container | `Plugin-SOUNDCARD_OUT` | ✅ | running, healthy |
| container | `Plugin-SPACENAVIGATOR` | ✅ | running, healthy |
| container | `Plugin-TRENDNET` | ✅ | running, healthy |
| container | `Plugin-VISA` | ✅ | running, healthy |

Re-run: `python3 .apk.scripts/smoke.py PODS/POD.THICK/DISCOVERY.Engine`

<!-- smoke:sig 437bc1aaca48 since 2026-10-30 18:07 EDT -->
