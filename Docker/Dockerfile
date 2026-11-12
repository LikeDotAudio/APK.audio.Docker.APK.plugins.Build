# APK.audio — the plugin images: every plugin binary, built once.
#   docker compose -f 'PODS/POD.THICK/DISCOVERY.Engine/Docker/docker-compose.yml' --profile build build
#   docker build -f 'PODS/POD.THICK/DISCOVERY.Engine/Docker/Dockerfile' --target plugins -t apk-plugins:local .
# ⚠️ The build context is the REPO ROOT (`context: ../../../..` from the compose
#    files), because the plugins reach contracts at <repo>/contracts. Every COPY
#    below is repo-root-relative, and what trims that context is
#    <repo>/.dockerignore (**/target, **/node_modules): Docker reads an ignore
#    file only at the CONTEXT root, or as `Dockerfile.dockerignore` beside this
#    file under BuildKit — and buildx is not installed on this bench, so a plain
#    `docker build` is the legacy builder, which reads the context root only.
#    That is also why nothing below uses `RUN --mount` or a named context.
#
# ONE BUILDER, ONE RUNTIME, TWENTY-ODD SERVICES (audit §10.3, PLAN-3316.01).
# Each plugin stack (one folder per plugin under PODS/POD.THICK/PLUGINS/) runs
# one binary out of the image built here; none of them has a Dockerfile of its
# own, because twenty Rust builds of one lockfile is nineteen too many. Each
# plugin's source is its own stack's SRC/ (PLUGINS/<stack>/SRC), the
# libraries' are LIBRARY/LIB.*/SRC, and the workspace manifest, lockfile and
# runner are this stack's SRC/ — the orchestrator and oaRustCore build the same
# crates.
#
# NOT BUILT FROM Core/. The plugin workspace is DISCOVERY.Engine/SRC/Cargo.toml, and nothing
# in it turns on a `python` feature; only oaRustCore does. So pyo3 never links
# here and the image needs no libpython.

# ---------- build ----------
FROM rust:1.94-bookworm AS build

# midir and cpal want ALSA headers; audiopus (soundcard-in/out) links libopus
# rather than compiling it with cmake. No protoc: its one user, LIB.SMPTE2138's
# prost-build, left the workspace (audit 2026-10-30; nothing linked it).
# jq reads `cargo metadata` below, to know which binaries SHOULD have been built.
RUN apt-get update && apt-get install -y --no-install-recommends \
        libasound2-dev pkg-config libopus-dev jq \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /src

# Not under the colon-bearing destination below: cargo prepends
# <target-dir>/*/deps to LD_LIBRARY_PATH, where `:` is the separator.
ENV CARGO_TARGET_DIR=/src/target

COPY rust-toolchain.toml ./

# THE DESTINATION MIRRORS THE CHECKOUT, so every relative path a plugin writes
# resolves here as it does on disk. Plugins reach contracts as
# `…/SRC/contracts/rust` — in a checkout that is a SYMLINK
# (NODE.BareMetal/SRC/contracts -> <repo>/contracts), and COPY carries a symlink
# as a symlink that would point out of the image. So the two directories the
# crate needs are copied as REAL paths to the place the link names, and no link
# is involved. `tokens/` rides along because tokens.rs compiles brand.json in.
COPY ["contracts/rust",   "./PODS/POD.THICK/NODE.BareMetal/SRC/contracts/rust"]
COPY ["contracts/tokens", "./PODS/POD.THICK/NODE.BareMetal/SRC/contracts/tokens"]
# problems.rs include_str!s ../../problems/problems.json — the errors-and-fixes catalogue.
COPY ["contracts/problems", "./PODS/POD.THICK/NODE.BareMetal/SRC/contracts/problems"]
# contracts 2.2.0+ (capture_rule, unit gate) include_str!s these too: the topic grammar the
# Python package ships, the rig schema and the vectors (ROAD-3565 found them missing here).
COPY ["contracts/python/apkaudio_contracts/topic_grammar.json", "./PODS/POD.THICK/NODE.BareMetal/SRC/contracts/python/apkaudio_contracts/topic_grammar.json"]
COPY ["contracts/proto", "./PODS/POD.THICK/NODE.BareMetal/SRC/contracts/proto"]
COPY ["contracts/vectors", "./PODS/POD.THICK/NODE.BareMetal/SRC/contracts/vectors"]
# EVERY WORKSPACE MEMBER, AT ITS CHECKOUT PATH. The members live in their own
# stack repos at the pod root, and cargo refuses a workspace with a member
# missing, so each lands where the manifest's relative path says. A directory
# source copies its CONTENTS, never the folder itself, so each COPY names its
# destination folder. PLUGINS/ and LIBRARY/ go whole (PLAN-3396.01): a new
# plugin no longer edits this file. <repo>/.dockerignore keeps target/, .git
# and each plugin's Documentation/ out, so only source changes reach the build.
# apkaudio-visa's build.rs finds knownDevices.json in INSTRUMENTS/_komand/.
COPY ["PODS/POD.THICK/LIBRARY",                       "./PODS/POD.THICK/LIBRARY"]
COPY ["PODS/POD.THICK/INSTRUMENTS",                   "./PODS/POD.THICK/INSTRUMENTS"]
COPY ["PODS/POD.THICK/DATA/DATA.ESP32/SRC",           "./PODS/POD.THICK/DATA/DATA.ESP32/SRC"]
COPY ["PODS/POD.THICK/DATA/DATA.NETWORK/SRC",         "./PODS/POD.THICK/DATA/DATA.NETWORK/SRC"]
COPY ["PODS/POD.THICK/PLUGINS",                       "./PODS/POD.THICK/PLUGINS"]
# Last, because it is the one that names all the others: the workspace
# manifest, the lockfile and RUNNER (apk-plugin-runner).
COPY ["PODS/POD.THICK/DISCOVERY.Engine/SRC",                    "./PODS/POD.THICK/DISCOVERY.Engine/SRC"]

# --bins over the workspace, --locked so the image is the lockfile's versions
# and not today's. Every executable lands in /out by name; `find` rather than a
# list, so a plugin that gains a binary does not also need a line here.
#
# ONE BROKEN CRATE DOES NOT STOP THE OTHERS SHIPPING (PLAN-3398.01).
# `--keep-going` builds every binary that can be built and still exits non-zero
# when one cannot, so the status is caught here instead of ending the RUN:
#   /out/FAILED   the crates cargo could not compile, one per line (empty when
#                 all built). It lands in the runtime image beside the binaries.
#   stubs         every [[bin]] `cargo metadata` names that did NOT build gets a
#                 /bin/sh stand-in that says "not built", leaves "not built: …"
#                 in the health file instead of a timestamp, and sleeps — so its
#                 container stays up and reads UNHEALTHY with apk-plugin-health
#                 saying "not built" (not "missing"), instead of restarting for
#                 ever on a missing executable.
# The build still FAILS when nothing real was built, or when cargo failed and
# no binary is missing — a lockfile refusal or a broken build script is not a
# broken plugin, and an image of stubs is not an image.
# ARG PLUGIN=<crate> builds that one crate (`-p`); every other binary is then a
# stub. For a quick single-plugin image during development, never for a release.
# ARG BUILD_JOBS=<n> caps cargo's parallel jobs (`-j`). Unset, cargo takes every
# core; on a bench that is also running VS Code and test lanes that peak is what
# systemd-oomd kills (2026-11-11), so a shared machine builds with
#   docker compose --profile build build --build-arg BUILD_JOBS=2 plugins-image
ARG PLUGIN=
ARG BUILD_JOBS=
RUN status=0; \
    cargo build --release --locked --bins --keep-going ${PLUGIN:+-p "$PLUGIN"} ${BUILD_JOBS:+-j "$BUILD_JOBS"} \
      --manifest-path "PODS/POD.THICK/DISCOVERY.Engine/SRC/Cargo.toml" 2> /tmp/cargo.err || status=$?; \
    cat /tmp/cargo.err >&2; \
    mkdir -p /out \
 && find /src/target/release -maxdepth 1 -type f -perm -u+x -exec cp {} /out/ \; \
 && built=$(ls -1 /out | wc -l) \
 && sed -n 's/^error: could not compile `\([^`]*\)`.*/\1/p' /tmp/cargo.err | sort -u > /out/FAILED \
 && cargo metadata --no-deps --format-version 1 --offline \
      --manifest-path "PODS/POD.THICK/DISCOVERY.Engine/SRC/Cargo.toml" \
    | jq -r '.packages[].targets[] | select(.kind | index("bin")) | .name' | sort -u > /tmp/expected \
 && missing=0 \
 && for bin in $(cat /tmp/expected); do \
      [ -e "/out/$bin" ] && continue; \
      missing=$((missing + 1)); \
      printf '#!/bin/sh\necho "%s: not built - its crate failed to compile in this image (see /usr/local/bin/FAILED)" >&2\necho "not built: %s - see /usr/local/bin/FAILED" > "${APK_PLUGIN_HEALTH_FILE:-/tmp/apk-plugin.alive}" 2>/dev/null\nexec sleep infinity\n' "$bin" "$bin" > "/out/$bin"; \
      chmod 755 "/out/$bin"; \
    done \
 && echo "built $built, stubbed $missing, cargo status $status" \
 && if [ -s /out/FAILED ]; then echo "FAILED:"; cat /out/FAILED; fi \
 && [ "$built" -gt 0 ] \
 && { [ "$status" -eq 0 ] || [ "$missing" -gt 0 ]; } \
 && ls -1 /out

# ---------- bench: the instrument sheets apk-visa reads, and nothing else ----------
FROM build AS bench
RUN mkdir -p /bench \
 && cd "/src/PODS/POD.THICK/INSTRUMENTS" \
 && find . -type f \( -name '*.gui' -o -name '*.komand' \) -exec cp --parents {} /bench/ \; \
 && find /bench -type f | wc -l

# ---------- compose: the launch table the engine reads, and nothing else ----------
# The engine builds its plugin table from the `audio.apk.raise` / `audio.apk.serves`
# labels of every plugin service (ENGINE/src/launcher/declared.rs, ROAD-3437
# step 3A), read off this stack's compose file and the files it includes. The
# container has no checkout, so the tree is carried in at its checkout paths
# (the includes are relative) — compose files only, a few kB. PLUGINS/ is
# already here; this stack's own two files are added in this stage, after the
# cargo layer, so a compose edit never reruns the build.
FROM build AS compose
COPY ["PODS/POD.THICK/DISCOVERY.Engine/Docker/docker-compose.yml", "PODS/POD.THICK/DISCOVERY.Engine/Docker/plugin-volumes.yml", "./PODS/POD.THICK/DISCOVERY.Engine/Docker/"]
RUN mkdir -p /compose \
 && cp --parents PODS/POD.THICK/DISCOVERY.Engine/Docker/docker-compose.yml PODS/POD.THICK/DISCOVERY.Engine/Docker/plugin-volumes.yml /compose/ \
 && find PODS/POD.THICK/PLUGINS -path '*/Docker/docker-compose.yml' -exec cp --parents {} /compose/ \; \
 && find /compose -type f | wc -l

# ---------- plugins: the Rust runtime ----------
FROM debian:bookworm-slim AS plugins

# libcap2-bin only long enough to set the two file capabilities below.
# snmp (net-snmp's snmpget / snmpwalk / snmpset): apk-snmp (PLUGIN.SNMP) shells
# out to them for its live GET/WALK/SET — the one plugin that WRITES a switch,
# which the read-only BER client in apkaudio-trendnet cannot. It used to carry
# its own image for this alone (LOOSE-sdk-plugin-snmp).
# espeak-ng: apk-trunk_sim (PLUGIN.TRUNK_SIM) speaks each simulated frame's
# ident and its live connections as voice chunks (ROAD-3453), tones without it.
# Measured on bookworm-slim: 25 packages, +24.2 MB on a 504 MB image (~5 %),
# one shared layer — cheaper than a second runtime image for one binary.
RUN apt-get update && apt-get install -y --no-install-recommends \
        libasound2 libopus0 ca-certificates libcap2-bin snmp espeak-ng \
        pulseaudio-utils x11-xserver-utils \
    && rm -rf /var/lib/apt/lists/*

COPY --from=build /out/ /usr/local/bin/

# FILE CAPABILITIES ON FIVE BINARIES, EACH NAMED FOR ITS REASON. This is the
# line PLAN-3316.01 is for: the orchestrator used to carry NET_RAW, NET_ADMIN
# and NET_BIND_SERVICE for every hunter in it, and a web-reachable process held
# raw sockets. NET_ADMIN is on nothing now.
#   apk-milan  AVDECC over AF_PACKET (multicast membership, never
#              promiscuous — no net_admin)               -> net_raw
#   apk-ptp    gPTP over raw Ethernet, PTPv1/v2 on UDP
#              319/320 (below 1024)                      -> net_raw, net_bind_service
#   apk-discovery-engine  the PTP sniffer on UDP 319/320
#              (its ARP sweep is gone: candidates come
#              from PLUGIN.PING — scanner/arp.rs)        -> net_bind_service
#   apk-aes67  its PTPv2 slave on UDP 319/320            -> net_bind_service
#   apk-ping   ICMP echo on a raw socket (ping_group_range
#              forbids the unprivileged kind on this host)
#              and the ARP who-has (AF_PACKET)           -> net_raw
# The container runs as uid 1000, and a non-root process gets a capability only
# from the FILE — `+eip` — AND only if compose's cap_add leaves it in the
# bounding set. Either half alone fails silently ("raw packet capture denied").
# ⚠️ So the compose files must NOT set no-new-privileges: file capabilities are
#    gained at exec, which is exactly what that flag forbids.
RUN setcap cap_net_raw+eip /usr/local/bin/apk-milan \
 && setcap cap_net_raw,cap_net_bind_service+eip /usr/local/bin/apk-ptp \
 && setcap cap_net_bind_service+eip /usr/local/bin/apk-discovery-engine \
 && setcap cap_net_bind_service+eip /usr/local/bin/apk-aes67 \
 && setcap cap_net_raw+eip /usr/local/bin/apk-ping \
 && apt-get purge -y libcap2-bin && apt-get autoremove -y \
 && rm -rf /var/lib/apt/lists/*

# The MAC vendor cache, on the named volume `mac-lookup-cache` shared by every
# plugin that resolves an OUI (audit §10.2, "library only"). Created here and
# owned by 1000 so the volume is seeded writable: a fresh named volume copies
# the image directory's ownership once, and never again.
# aes67/ likewise for `aes67-state`, where PLUGIN.AES67 saves its settings.
# (No gate/ any more: the engine asks DockTor over the bus for Docker, and
# DockTor keeps the inspects — LOOSE-documentation-philosophy-dockers-goldenrule.)
# snmp/ likewise for `snmp-state`, where PLUGIN.SNMP keeps its push log.
# trunk/ likewise for `trunk-state`, PLUGIN.TRUNK_CASTER's TRUNK-* folders (ROAD-3440).
# chromecast/ likewise for `chromecast-media`, files dropped on the Cast manager.
RUN mkdir -p /var/lib/apkaudio/mac /var/lib/apkaudio/aes67 /var/lib/apkaudio/snmp /var/lib/apkaudio/trunk /var/lib/apkaudio/chromecast \
 && chown -R 1000:1000 /var/lib/apkaudio
ENV APKAUDIO_MAC_CACHE=/var/lib/apkaudio/mac/oui_cache.txt

# THE BENCH'S SHEETS AND VOCABULARY, NOT THE WHOLE LIBRARY: `apk-visa` reads
# each model's `<Model>.gui` (the `declared` block) and `<Model>.komand` (the
# SCPI an `on_connect` names) — 2 MB of the library's 57 MB, which is mostly
# captures and datasheets. Picked in the build stage, which already holds it.
COPY --from=bench /bench/ /opt/apk/Instruments/
ENV APK_INSTRUMENTS_DIR=/opt/apk/Instruments

# THE MIBs apk-snmp BUILDS ITS UI FROM (`mib_file` in PLUGIN.SNMP's config.ini).
# The TEG-240WS fixture is the first; a bench fronting another switch mounts
# its .mib and names it with APK_PLUGIN_CONFIG.
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.SNMP/SRC/tests/fixtures/", "/opt/apk/mib/"]

# THE LAUNCH TABLE'S SOURCE (stage `compose` above). APK_COMPOSE_PATH is the
# first place boot/compose_file.rs looks; harmless to every other binary.
COPY --from=compose /compose/ /opt/apk/compose/
ENV APK_COMPOSE_PATH=/opt/apk/compose/PODS/POD.THICK/DISCOVERY.Engine/Docker/docker-compose.yml

USER 1000:1000
WORKDIR /var/lib/apkaudio

# NO IMAGE STAMP IN HERE: an ARG invalidates every layer after it. The runner publishes
# APK_IMAGE_REV from the ENVIRONMENT instead, which the compose base passes.
