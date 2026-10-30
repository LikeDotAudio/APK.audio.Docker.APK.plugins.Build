# Smoke test — DISCOVERY.Engine

Is `DISCOVERY.Engine` deployed? Written by `.apk.scripts/smoke.py` from the module's own shape; what each check means is in that script's header.

← [Wiki home](../README.md)

**❌ FAIL** — 27/33 checks, since 2026-10-30 13:37 EDT

| Check | Target | Result | Detail |
|---|---|---|---|
| pushed | [APK.audio.Docker.APK.plugins.Build](https://github.com/LikeDotAudio/APK.audio.Docker.APK.plugins.Build.git) | ✅ | HEAD is on origin |
| container | `Plugin-AES67` | ✅ | running, healthy |
| container | `Plugin-AES67-Loopback` | ✅ | one-shot, exited 0 |
| container | `Plugin-AES70` | ❌ | exited, unhealthy |
| container | `Plugin-APPLETV` | ✅ | running, healthy |
| container | `Plugin-CHROMECAST` | ✅ | running, healthy |
| container | `Plugin-DANTE` | ✅ | running, healthy |
| container | `Plugin-DESKTOP_MONITOR` | ✅ | running, healthy |
| container | `APK-Discovery-Engine` | ✅ | running, healthy |
| container | `Plugin-DNSSD` | ✅ | running, healthy |
| container | `APK-Docker-Gate` | ✅ | running, healthy |
| container | `Plugin-MIDI` | ✅ | running, healthy |
| container | `Plugin-MILAN` | ❌ | exited, unhealthy |
| container | `Plugin-NDI` | ❌ | not on this machine |
| container | `Plugin-NETBOX` | ✅ | running, healthy |
| container | `Plugin-NETBOX-Sync` | ❌ | one-shot, exited 1 |
| container | `Plugin-NETGEAR` | ✅ | running, healthy |
| container | `Plugin-NMOS` | ✅ | running, healthy |
| container | `Plugin-NMOS_CONTROL` | ✅ | running, healthy |
| container | `Plugin-OSC` | ❌ | exited, unhealthy |
| container | `Plugin-PING` | ✅ | running, healthy |
| container | `Plugin-PLAYSTATION` | ❌ | exited, unhealthy |
| container | `Plugin-PRINTERS` | ✅ | running, healthy |
| container | `Plugin-PTP` | ✅ | running, healthy |
| container | `Plugin-RAVENNA` | ✅ | running, healthy |
| container | `Plugin-SAP` | ✅ | running, healthy |
| container | `Plugin-SERIAL_COM` | ✅ | running, healthy |
| container | `Plugin-SNMP` | ✅ | running |
| container | `Plugin-SOUNDCARD_IN` | ✅ | running |
| container | `Plugin-SOUNDCARD_OUT` | ✅ | running |
| container | `Plugin-SPACENAVIGATOR` | ✅ | running, healthy |
| container | `Plugin-TRENDNET` | ✅ | running, healthy |
| container | `Plugin-VISA` | ✅ | running, healthy |

Re-run: `python3 .apk.scripts/smoke.py PODS/POD.THICK/DISCOVERY.Engine`

<!-- smoke:sig 50f396ac6f7e since 2026-10-30 13:37 EDT -->
