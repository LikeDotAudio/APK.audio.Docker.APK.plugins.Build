# Delivery — DISCOVERY.Engine

← [Wiki home](../README.md)

## Built

`Docker/Dockerfile`, context the monorepo root, trimmed by the root `.dockerignore`.

- Stage `build` (`rust:1.94-bookworm`): copies the workspace and every member crate, runs `cargo build --release --locked --bins --keep-going [-p $PLUGIN]`, records failed crates in `/out/FAILED` and replaces their binaries with "not built" stubs.
- Stage `bench`: the build stage, for tests in the image.
- Stage `plugins` (`debian:bookworm-slim`): the binaries in `/usr/local/bin`, `setcap` on `apk-milan`, `apk-ptp`, `apk-discovery-engine`, `apk-aes67`, `apk-ping`. Image `apk-plugins:local`.

```bash
docker compose -f 'PODS/POD.THICK/DISCOVERY.Engine/Docker/docker-compose.yml' --profile build build   # from the root
PODS/POD.manager/MANAGER.Docktor/K8/up-stack.sh DISCOVERY.Engine                                     # build + mount
```

## Runs

`APK-Discovery-Engine` (host network, `:8120`) and `APK-Docker-Gate` (no network) under `COMPOSE_PROFILES=discovery`; every plugin container from the same image under its own profile. On the bench: `http://127.0.0.1:8120/`. There is no public URL.

## Tested

```bash
cd SRC
cargo test --offline -p apk-discovery-engine -p apk-docker-gate -p apk-plugin-runner
python3 RUNNER/python/check-api-shape.py
```

`K8/naming.sh` runs `K8/plugin-includes.sh`, which fails when the `include:` list and the `PLUGINS/` folders disagree or an included service has no profile. `python3 .apk.scripts/smoke.py PODS/POD.THICK/DISCOVERY.Engine` (root) checks the repo is pushed and each plugin container is up — [SMOKE.md](../%F0%9F%A7%A9Manual%20and%20Artifacts/SMOKE.md).

## Not automated

- No CI builds the image or runs the tests; the pre-build gates (`K8/test-gates.sh`) do not cover this workspace.
- `--keep-going` means a broken plugin crate does not fail the build; read `/usr/local/bin/FAILED` in the image.
- `check-api-shape.py` runs only by hand.
