#!/usr/bin/env bash
# Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
# MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
#
# DISCOVERY.Engine's own gate: the one command to run before pushing this repo.
#
#     PODS/POD.THICK/DISCOVERY.Engine/SRC/check.sh          # from anywhere
#
# WHY A SCRIPT AND NOT A GITHUB WORKFLOW (audit 2026-10-30). This repository
# cannot build on its own: its workspace members are the sibling plugin and
# library repositories, reached through SRC/members/ and the [patch] tables
# (.apk.scripts/plugin_standalone.py says why, and that design is kept). A
# workflow here would check out one repo and fail at `cargo metadata`. The
# SDK half that CAN build alone is gated where it is published —
# SDK/.github/workflows/plugin-ci.yml, run by every plugin repository — and
# the monorepo's `.apk.scripts/check.sh engine` lane runs the whole workspace.
# This script is the engine + runner slice of that, quick enough to run often.
#
# WHAT IT RUNS, in the order a change usually breaks:
#   1. cargo test   apk-discovery-engine + apk-plugin-runner (incl. the panel
#                   vectors shared with the Python twin)
#   2. python       the Python runner's tests (apk_plugin_runner, _api, _panels)
#   3. api shape    check-api-shape.py: Rust and Python publish the same keys
#   4. volumes      Docker/plugin-base.yml declares exactly plugin-volumes.yml's
#                   volumes (compose hashes the declaration; see that file)
#   5. loopback     check-loopback-ports.py: every agent.toml / agents.json
#                   telemetry port is inside RUNNER/loopback-ports.ini's range
#                   and claimed once (ROAD-3478)
#   6. includes     the compose `include:` list, the Cargo members and PLUGINS/
#                   agree — DockTor's K8/plugin-includes.sh, run from here too
#                   (skipped, and said, when DockTor is not checked out beside us)
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$here"

echo "▶ cargo test -p apk-discovery-engine -p apk-plugin-runner"
cargo test --quiet -p apk-discovery-engine -p apk-plugin-runner

echo "▶ python runner tests"
python3 -m unittest discover -s RUNNER/python -p 'test_*.py' >/dev/null 2>&1 \
  || python3 -m unittest discover -s RUNNER/python -p 'test_*.py'

echo "▶ api shape"
python3 RUNNER/python/check-api-shape.py

echo "▶ plugin volumes declared once"
python3 - "$here/../Docker" <<'EOF'
import re, sys
d = sys.argv[1]
def block(path):
    text = open(path, encoding="utf-8").read()
    body = text[text.index("\nvolumes:\n") + 1:]
    # declarations only: comments and blank lines are not part of the hash
    return [l.rstrip() for l in body.splitlines() if l.strip() and not l.lstrip().startswith("#")]
base, shared = block(f"{d}/plugin-base.yml"), block(f"{d}/plugin-volumes.yml")
if base != shared:
    sys.exit("plugin-base.yml's volumes differ from plugin-volumes.yml's:\n  " + "\n  ".join(base) + "\n vs\n  " + "\n  ".join(shared))
print("  identical:", ", ".join(l.strip().rstrip(":") for l in shared if re.match(r"^  \S", l)))
EOF
echo "▶ loopback telemetry ports"
python3 RUNNER/check-loopback-ports.py

echo "▶ include list / members / PLUGINS agree"
includes="$here/../../../POD.manager/MANAGER.Docktor/K8/plugin-includes.sh"
if [ -x "$includes" ]; then
  "$includes"
else
  echo "  skipped: no $includes (DockTor not beside this checkout)"
fi

echo "✓ DISCOVERY.Engine checks pass"
