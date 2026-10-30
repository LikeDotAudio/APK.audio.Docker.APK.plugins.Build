# Principles — DISCOVERY.Engine

The rules the engine, the gate and the runner keep, each with the code that keeps it (paths under `SRC/` unless named). Ecosystem rules are cited, not copied: [Dockers golden rule](../../../../../Documentation/%F0%9F%8F%9BPhilosophy/Dockers/goldenrule.md), [Doctrine](../../../../../Documentation/%F0%9F%8F%9BPhilosophy/Doctrine/goldenrule.md), [Refusal over fabrication](../../../../../Documentation/%F0%9F%8F%9BPhilosophy/Doctrine/readme.Refusal%20over%20fabrication.md).

← [Wiki home](../README.md) · the long form, with every TTL and topic, is the repo [README](../../README.md)

| Principle | Kept by | Where it breaks |
|---|---|---|
| **Unreachable is dead.** Every entry has a TTL; a death removes the row, erases its retained topics with zero-length publishes, and may execute the plugin it orphaned. | `ENGINE/src/state/graveyard/`, `ENGINE/src/state/trust.rs` `with_liveness()`, `ENGINE/src/killer/` | — |
| **Trust decays; a replay is not evidence.** A retained snapshot replayed on subscribe may create an entry but never refresh one; `POST /api/scan` revokes all trust before sweeping. | `ENGINE/src/state/trust.rs`, `ENGINE/src/dante/`, `ENGINE/src/http_server/routes/` | — |
| **Identity is not an address.** A device is keyed `res:` (fixed resource), else `mac:`, and only last `addr:`. | `ENGINE/src/state/roster/place.rs` lines 55–57 | — |
| **Least privilege, measured.** The engine runs as uid 1000 with only `NET_BIND_SERVICE` and no Docker socket; file capabilities go on five binaries only. | `Docker/docker-compose.yml` lines 86–100; `Docker/Dockerfile` `setcap` lines 151–155 | — |
| **The Docker socket sits behind a gate.** `APK-Docker-Gate` has no network, `cap_drop: ALL`, a read-only root, forwards five verbs for names matching `^(Plugin-\|APK-\|apk-)` (never itself), and refuses any request body. | `GATE/src/main.rs` module doc (line 23), lines 98 and 103, `GATE/src/policy.rs`; `Docker/docker-compose.yml` lines 132–160 | The root [Dockers golden rule](../../../../../Documentation/%F0%9F%8F%9BPhilosophy/Dockers/goldenrule.md) law 9 says only DockTor mounts `/var/run/docker.sock`; the gate mounts it too (line 145). By design, with an allow-list — the law and the code disagree until the owner rules (LOOSE-documentation-philosophy-dockers-goldenrule) |
| **A node declares its role, not its plugins.** Plugin stacks start by compose profile; the engine raises one only when the wire asks for it. | `Docker/docker-compose.yml` header and `include:`; `ENGINE/src/launcher/` | — |
| **One owner per topic family.** The engine writes `Discovery/{proto}/` presence only where no hunter's retained `incoming/api` claims `presence_protocols`. | `ENGINE/src/bus_reader/`, `ENGINE/src/coordinator/bus_records.rs` | — |
| **The bus is the only coupling.** Dante is read back off the controller's retained topics, tolerantly; the engine does not link `apkaudio-dante`. | `ENGINE/src/dante/json.rs` | — |
| **No hard-coded discovery lists.** Candidate subnets are a tunable; the host's own /24s are derived each pass. | `ENGINE/config.ini` `[sweep] candidate_subnets` (compiled in, `APK_ENGINE_CONFIG` overrides); `ENGINE/src/scanner/subnets.rs` | — |
| **Say when you die.** `_engine/status` carries a last will of `{"status":"dead"}`; every runner plugin has a last will of `incoming/state = unavailable`. | `ENGINE/src/reporter.rs` line 135; `RUNNER/src/lib.rs` | — |
| **One broken crate does not sink the image.** `cargo build --keep-going`; a crate that fails becomes a stub binary that logs "not built" and sleeps, so its container reads unhealthy while the rest ship. | `Docker/Dockerfile` lines 75–109 | — |
| **Two languages, one plugin shape.** Rust (`RUNNER/src/api.rs`) and Python (`RUNNER/python/apk_plugin_api.py`) self-descriptions must use the same keys. | `RUNNER/python/check-api-shape.py` | Nothing runs that check automatically |
