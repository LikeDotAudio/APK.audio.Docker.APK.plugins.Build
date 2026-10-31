# 🔍 Architecture audit — DISCOVERY.Engine (2026-10-30)

Audited against the APK.audio multi-repo architecture standard: coupling, boundaries, duplication, contracts.
← [Audits](INDEX.md) · Improvements: [🛣Roadmap/IMPROVEMENTS.md](../%F0%9F%9B%A3Roadmap/IMPROVEMENTS.md)

## Bounded context
It owns the shared plugin image (`apk-plugins:local`), the Cargo workspace every Rust plugin builds in, the plugin runner (`apk-plugin-runner`, the source of APK.plugin.SDK) and the discovery engine (`apk-discovery-engine`: the network scanner, the supervisor that raises and retires plugins, and the `:8120` status page). Rust 2024, about 265 tracked files.
**What I sampled:** `SRC/Cargo.toml`, `SRC/ENGINE/Cargo.toml`, `SRC/RUNNER/Cargo.toml`, `Docker/Dockerfile`, `Docker/docker-compose.yml`, `SRC/ENGINE/src/main.rs`, `reporter.rs`, the `*_bus.rs` readers, `launcher/docker/`, `SRC/RUNNER/python/check-api-shape.py` and `SDK/.github/workflows/plugin-ci.yml`. I counted the tests. I did not read the plugin crates behind `SRC/members/`, because each is audited on its own.

## Context map
| Talks to | How (topic / endpoint / file / import) | Relationship |
|---|---|---|
| Every `PLUGINS/PLUGIN.*` stack | the workspace builds them through the `SRC/members/*` symlinks, and `Docker/docker-compose.yml` `include:`s each of their compose files | Supplier (image, runner) and Customer (their source) |
| APK.plugin.SDK (published from `SRC/RUNNER` + `contracts/`) | git tag `sdk-vX.Y`, plus the `[patch]` block in `SRC/Cargo.toml` | Published Language / Open Host |
| `apkaudio-contracts` (`NODE.BareMetal/SRC/contracts/rust`) | path dependency | Shared Kernel |
| `apkaudio-known-devices` (INSTRUMENTS `_komand`) | crate dependency of the engine: `KNOWN_DEVICES_JSON`, the *IDN? catalogue (the engine no longer links PLUGIN.VISA) | Shared Kernel |
| DockTor (MANAGER.Docktor) | the engine asks it over the bus to start and stop containers (`launcher/docker/bus.rs`) | Customer–Supplier |
| Broker-Mosquitto | MQTT: reads `APK.audio/System/Protocols/+/Device/#` and `APK.audio/Discovery/+/+`, writes presence and `Discovery/_engine/status` | Published Language |
| LIBRARY/*, INSTRUMENTS, DATA.ESP32, DATA.NETWORK | workspace members, and COPYed into the build image | Shared Kernel |
| SOUNDbase and other POD.workers stacks | they link `SRC/RUNNER` by path and compile `RUNNER/src/bin/apk-plugin-health.rs` | Supplier |

## Scorecard
| Category | Score (0–3) | Finding |
|---|---|---|
| Coupling & Cohesion | 2 | The workspace and the image are built from sibling repos' files (symlinks, `COPY` of whole PLUGINS/, LIBRARY/ and INSTRUMENTS/) — deliberate, see PRINCIPLES "Kept by design". The engine links no plugin crate any more. Six members are still raw `../../` paths (finding 3). |
| Boundary Integrity | 3 | Docker sits behind a `Docker` trait (bus impl; the socket path is the stated bare-host exception, logged at start-up). Each wire protocol has its own module; nothing of PLUGIN.VISA is linked. |
| Duplication Control | 3 | Every topic root comes from `apkaudio_contracts` through `ENGINE/src/bus_topics.rs`. The runner now carries the MQTT session, unkept-publish and job-loop code plugins used to copy, and the Python panel book is held to `panels.rs` by shared vectors. |
| Testing & Contracts | 3 | 204 `#[test]` in ENGINE+RUNNER and 25 Python tests, the `incoming/api` shape check, `RUNNER/vectors/panels.json` run by both languages, and one local gate `SRC/check.sh` (a GitHub workflow cannot run here — kept by design). |
| Change management | 3 | SDK tags (`sdk-v0.5`), three versions published in `incoming/api` (`runner_version`, `plugin_version`, `contract_version`), and failing crates built as stubs (`--keep-going`, `/usr/local/bin/FAILED`). |
Score key: 3 meets the standard · 2 minor gaps · 1 significant gaps · 0 absent / violated.

## Findings
1. **Good: the SDK is a real published contract.** `SRC/RUNNER` and `contracts/` are published as APK.plugin.SDK under a tag. Plugins pin `tag = "sdk-v0.5"`, and the `[patch."https://github.com/LikeDotAudio/APK.plugin.SDK"]` block (`SRC/Cargo.toml:206`ff) points the monorepo back at local source. `incoming/api` names `runner_version`, `plugin_version` and `contract_version` separately (`SRC/RUNNER/src/api.rs:160`).
2. **Good: the cross-language contract test.** `SRC/RUNNER/python/check-api-shape.py` fails when the Rust `api.rs` and the Python `apk_plugin_api.py` stop publishing the same keys. `SDK/.github/workflows/plugin-ci.yml` step 3 runs it for every plugin repo.
3. **Coupling: six members are raw relative paths.** `SRC/Cargo.toml` names `../../DATA/DATA.ESP32/SRC`, `../../DATA/DATA.NETWORK/SRC`, `../../LIBRARY/LIB.EMBER/SRC`, `LIB.MQTT`, `LIB.SMPTE2138` and `LIB.SNMP` outside the `members/` scheme, because those crates still carry `package.workspace`. Moving them needs their manifests changed in the same moment (waiting on W03's and P06's side; `fix/W02-members.sh` is this repo's half). The `members/` symlinks, `[patch]` tables and whole-folder COPYs themselves are deliberate (PRINCIPLES, "Kept by design").
