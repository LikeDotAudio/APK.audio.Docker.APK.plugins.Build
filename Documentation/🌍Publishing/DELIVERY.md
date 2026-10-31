# Delivery — DISCOVERY.Engine

← [Wiki home](../README.md)

## Built

`Docker/Dockerfile`, context the monorepo root, trimmed by the root `.dockerignore`.

- Stage `build` (`rust:1.94-bookworm`): copies the workspace and every member crate, runs `cargo build --release --locked --bins --keep-going [-p $PLUGIN]`, records failed crates in `/out/FAILED` and replaces their binaries with "not built" stubs.
- Stage `bench`: the build stage, for tests in the image.
- Stage `plugins` (`debian:bookworm-slim`): the binaries in `/usr/local/bin`, `setcap` on `apk-milan`, `apk-ptp`, `apk-discovery-engine`, `apk-aes67`, `apk-ping`. Image `apk-plugins:local`.

`Docker/Dockerfile.python`, same context — the Python plugins' image `apk-plugins-python:local` (LOOSE-bluetooth-no-runtime): `debian:bookworm-slim` + `python3`, `python3-paho-mqtt`, `RUNNER/python` (`apk_plugin_runner`, `apk_plugin_api`), `contracts/python`, `PLUGINS/` whole, all at their checkout paths under `/src`, and `RUNNER/python/apk_plugin_health.py` as `/usr/local/bin/apk-plugin-health`. No cargo: it builds in seconds and independently of `apk-plugins:local`. Service `plugins-python-image` (profile `build`) builds it; plugins reach it through `plugin-base.yml`'s `plugin-host-python`.

```bash
docker compose -f 'PODS/POD.THICK/DISCOVERY.Engine/Docker/docker-compose.yml' --profile build build   # from the root
PODS/POD.manager/MANAGER.Docktor/K8/up-stack.sh DISCOVERY.Engine                                     # build + mount
```

## Runs

`APK-Discovery-Engine` (host network, `:8120`; Docker through DockTor on the bus, so DockTor must be up) under `COMPOSE_PROFILES=discovery`; every plugin container from the same image (Python ones from `apk-plugins-python:local`) under its own profile. On the bench: `http://127.0.0.1:8120/`. There is no public URL.

## Tested

```bash
SRC/check.sh    # the repo's gate, all of the below plus the volume and include checks
cd SRC
cargo test -p apk-discovery-engine -p apk-plugin-runner          # 135 + 69 (2026-10-30)
python3 RUNNER/python/check-api-shape.py
python3 -m unittest discover -s RUNNER/python -p 'test_*.py'   # 25: the Python runner and panel book against the Rust sources and RUNNER/vectors/panels.json
```

`K8/naming.sh` runs `K8/plugin-includes.sh`, which fails when the `include:` list and the `PLUGINS/` folders disagree or an included service has no profile. `python3 .apk.scripts/smoke.py PODS/POD.THICK/DISCOVERY.Engine` (root) checks the repo is pushed and each plugin container is up — [SMOKE.md](../%F0%9F%A7%A9Manual%20and%20Artifacts/SMOKE.md).

## Not automated

- No CI builds the image or runs the tests — kept by design (PRINCIPLES): the repo cannot build alone, so its gate is `SRC/check.sh`, run by hand before a push; the pre-build gates (`K8/test-gates.sh`) do not cover this workspace.
- `--keep-going` means a broken plugin crate does not fail the build; read `/usr/local/bin/FAILED` in the image.
- `check-api-shape.py` runs by hand here (in `SRC/check.sh`) and in every plugin repo's plugin-ci.yml step 3.

## Delivered from the 2026-10-30 audit

- **Engine links the catalogue, not the VISA driver** — `ENGINE/Cargo.toml` depends on `apkaudio-known-devices` (INSTRUMENTS `_komand`) instead of `apkaudio-visa`; `scanner/idn.rs` `catalogue_kind` parses `KNOWN_DEVICES_JSON` once; `bus_is_dark` (+ `DARK_BUS_LISTENERS`) moved into `scanner/gpib/gateway.rs` with a test. Verified: `cargo test -p apk-discovery-engine` (135), and `docker build … --target plugins` (46 binaries built, 0 stubbed).
- **Topic roots from the contract** — new `ENGINE/src/bus_topics.rs` builds `PROTOCOLS`, `DISCOVERY`, device/presence prefixes and `ALL_MODULE_API` from `apkaudio_contracts::topics` / `baremetal_io`; `capture.rs`, `midi_bus.rs`, `ravenna_bus.rs`, `ptp_bus.rs`, `visa_bus.rs`, `ping.rs`, `dante/topics.rs`, `reporter.rs`, `http_server/routes/visa.rs`, the patrol and the graveyard take their roots from it, and `launcher/docker/bus.rs` uses W01's `container_manager_docker_request` / `_reply_wildcard`. No topic root is spelled in non-test engine code; `the_roots_are_the_contracts_and_the_wire_is_unchanged` pins the wire.
- **A gate for this repo** — `SRC/check.sh`: engine + runner `cargo test`, the Python runner tests, `check-api-shape.py`, plugin-base vs plugin-volumes declarations, and DockTor's `K8/plugin-includes.sh`. A `.github/workflows` here is kept out by design (the repo cannot build alone; PRINCIPLES "Kept by design"). On 2026-10-30 the last step reports PLUGIN.SNMP not in `members` — another session's in-flight PLUGIN.SNMP change, not this repo's.
- **The docker.sock fallback stated** — README says it is the one bare-host exception; the engine logs `🐳 Docker: …` at start-up with the path it took (`launcher/docker/socket.rs` `route`).
- **Members and [patch] tables** — Kept by design: `.apk.scripts/plugin_standalone.py`'s rationale, written down in PRINCIPLES.
- **Foundation: one MQTT session constructor** (`RUNNER/src/session.rs`) — `Session::new(token, role)…connect()/spawn_drained()`, credentials from `broker_auth`, `broker_backoff` pacing (`session::paced`), optional retained last will, packet ceiling, and per-node/per-process client ids. Dogfooded by the runner's session, the presence session, `republish::publisher` and the engine's reporter and DockTor transport (which also takes `APK_DOCKER_BUS_MQTT_USERNAME`/`_PASSWORD`, passed through `Docker/docker-compose.yml`, for W06's operator ACL). For the ~45 plugin/worker crates in the plugin image and POD.workers.
- **Foundation: unkept statements** (`RUNNER/src/unkept.rs`) — `say`, `try_say`, `forget`, `restate` (any `{topic: payload}` map or list), `report`, `report_first`, `publications_of`: the twelve private copies' semantics, one copy.
- **Foundation: the worker job loop** (`RUNNER/src/jobs.rs`) — `JobWorker` / `run_job_agent`, `JobLane`, `failure`, `job_id_of`: the seven workers' loop with the job off the session thread. Tests moved with it.
- **Foundation: Python panel builder** (`RUNNER/python/apk_plugin_panels.py`) — the `panels.rs` `Book` in Python, wired into `apk_plugin_runner.main(…, panels=[family])`; `RUNNER/vectors/panels.json` is run by `panels.rs` `the_shared_vectors_hold` and `test_apk_plugin_panels.py`. In the Python plugin image (`apk-plugins-python:local`, verified by `docker build` + import).
- **Foundation: shared plugin volumes** — `Docker/plugin-volumes.yml` declares `apk-audio-logs` + `mac-lookup-cache` once; a plugin stack `include:`s it instead of repeating them (checked: DNSSD in that form renders `docker compose config` byte-identical; the aggregator still parses). plugin-ci.yml copies it beside plugin-base.yml when the SDK carries it.

