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
# Each plugin stack (PODS/POD.THICK/PLUGINS/PLUGIN.DANTE, PLUGIN.MILAN, …) runs
# one binary out of the image built here; none of them has a Dockerfile of its
# own, because twenty Rust builds of one lockfile is nineteen too many. Each
# plugin's source is its own stack's SRC/ (PLUGINS/PLUGIN.DANTE/SRC, …), the
# libraries' are LIBRARY/LIB.*/SRC, and the workspace manifest, lockfile and
# runner are this stack's SRC/ — the orchestrator and oaRustCore build the same
# crates.
#
# NOT BUILT FROM Core/. The plugin workspace is DISCOVERY.Engine/SRC/Cargo.toml, and nothing
# in it turns on a `python` feature; only oaRustCore does. So pyo3 never links
# here and the image needs no libpython.

# ---------- build ----------
FROM rust:1.94-bookworm AS build

# midir and cpal want ALSA headers; smpte2138's prost-build wants protoc;
# audiopus (soundcard-in/out) links libopus rather than compiling it with cmake.
RUN apt-get update && apt-get install -y --no-install-recommends \
        libasound2-dev pkg-config protobuf-compiler libopus-dev \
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
# EVERY WORKSPACE MEMBER, ONE COPY PER STACK. The members live in their own
# stack repos at the pod root, and cargo refuses a workspace with a member
# missing, so each SRC/ lands at its checkout path. One COPY per folder because
# a directory source copies its CONTENTS, never the folder itself.
# apkaudio-visa's build.rs finds knownDevices.json in INSTRUMENTS/_komand/.
COPY ["PODS/POD.THICK/LIBRARY/LIB.MAC_LOOKUP/SRC",    "./PODS/POD.THICK/LIBRARY/LIB.MAC_LOOKUP/SRC"]
COPY ["PODS/POD.THICK/LIBRARY/LIB.EMBER/SRC",         "./PODS/POD.THICK/LIBRARY/LIB.EMBER/SRC"]
COPY ["PODS/POD.THICK/LIBRARY/LIB.MQTT/SRC",          "./PODS/POD.THICK/LIBRARY/LIB.MQTT/SRC"]
COPY ["PODS/POD.THICK/LIBRARY/LIB.NCP/SRC",           "./PODS/POD.THICK/LIBRARY/LIB.NCP/SRC"]
COPY ["PODS/POD.THICK/LIBRARY/LIB.SMPTE2138/SRC",     "./PODS/POD.THICK/LIBRARY/LIB.SMPTE2138/SRC"]
COPY ["PODS/POD.THICK/LIBRARY/LIB.SNMP/SRC",          "./PODS/POD.THICK/LIBRARY/LIB.SNMP/SRC"]
COPY ["PODS/POD.THICK/LIBRARY/LIB.BENCH/SRC",         "./PODS/POD.THICK/LIBRARY/LIB.BENCH/SRC"]
COPY ["PODS/POD.THICK/INSTRUMENTS",                     "./PODS/POD.THICK/INSTRUMENTS"]
COPY ["PODS/POD.THICK/DATA/DATA.ESP32/SRC",        "./PODS/POD.THICK/DATA/DATA.ESP32/SRC"]
COPY ["PODS/POD.THICK/DATA/DATA.NETWORK/SRC",      "./PODS/POD.THICK/DATA/DATA.NETWORK/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.AES67/SRC",      "./PODS/POD.THICK/PLUGINS/PLUGIN.AES67/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.AES70/SRC",      "./PODS/POD.THICK/PLUGINS/PLUGIN.AES70/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.DANTE/SRC",      "./PODS/POD.THICK/PLUGINS/PLUGIN.DANTE/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.MILAN/SRC",      "./PODS/POD.THICK/PLUGINS/PLUGIN.MILAN/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.PING/SRC",       "./PODS/POD.THICK/PLUGINS/PLUGIN.PING/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.SOUNDCARD_IN/SRC",  "./PODS/POD.THICK/PLUGINS/PLUGIN.SOUNDCARD_IN/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.SOUNDCARD_OUT/SRC", "./PODS/POD.THICK/PLUGINS/PLUGIN.SOUNDCARD_OUT/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.PTP/SRC",        "./PODS/POD.THICK/PLUGINS/PLUGIN.PTP/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.DNSSD/SRC",      "./PODS/POD.THICK/PLUGINS/PLUGIN.DNSSD/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.PRINTERS/SRC",   "./PODS/POD.THICK/PLUGINS/PLUGIN.PRINTERS/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.RAVENNA/SRC",    "./PODS/POD.THICK/PLUGINS/PLUGIN.RAVENNA/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.SAP/SRC",        "./PODS/POD.THICK/PLUGINS/PLUGIN.SAP/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.APPLETV/SRC",    "./PODS/POD.THICK/PLUGINS/PLUGIN.APPLETV/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.CHROMECAST/SRC", "./PODS/POD.THICK/PLUGINS/PLUGIN.CHROMECAST/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.PLAYSTATION/SRC", "./PODS/POD.THICK/PLUGINS/PLUGIN.PLAYSTATION/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.NETBOX/SRC",     "./PODS/POD.THICK/PLUGINS/PLUGIN.NETBOX/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.NETGEAR/SRC",    "./PODS/POD.THICK/PLUGINS/PLUGIN.NETGEAR/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.TRENDNET/SRC",   "./PODS/POD.THICK/PLUGINS/PLUGIN.TRENDNET/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.MIDI/SRC",       "./PODS/POD.THICK/PLUGINS/PLUGIN.MIDI/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.NMOS/SRC",       "./PODS/POD.THICK/PLUGINS/PLUGIN.NMOS/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.NMOS_CONTROL/SRC", "./PODS/POD.THICK/PLUGINS/PLUGIN.NMOS_CONTROL/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.OSC/SRC",        "./PODS/POD.THICK/PLUGINS/PLUGIN.OSC/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.SQL/SRC",        "./PODS/POD.THICK/PLUGINS/PLUGIN.SQL/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.VISA/SRC",       "./PODS/POD.THICK/PLUGINS/PLUGIN.VISA/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.DESKTOP_MONITOR/SRC", "./PODS/POD.THICK/PLUGINS/PLUGIN.DESKTOP_MONITOR/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.SERIAL_COM/SRC", "./PODS/POD.THICK/PLUGINS/PLUGIN.SERIAL_COM/SRC"]
COPY ["PODS/POD.THICK/PLUGINS/PLUGIN.SPACENAVIGATOR/SRC", "./PODS/POD.THICK/PLUGINS/PLUGIN.SPACENAVIGATOR/SRC"]
# Last, because it is the one that names all the others: the workspace
# manifest, the lockfile and RUNNER (apk-plugin-runner).
COPY ["PODS/POD.THICK/DISCOVERY.Engine/SRC",                    "./PODS/POD.THICK/DISCOVERY.Engine/SRC"]

# --bins over the workspace, --locked so the image is the lockfile's versions
# and not today's. Every executable lands in /out by name; `find` rather than a
# list, so a plugin that gains a binary does not also need a line here.
RUN cargo build --release --locked --bins \
      --manifest-path "PODS/POD.THICK/DISCOVERY.Engine/SRC/Cargo.toml" \
 && mkdir -p /out \
 && find /src/target/release -maxdepth 1 -type f -perm -u+x -exec cp {} /out/ \; \
 && ls -1 /out

# ---------- bench: the instrument sheets apk-visa reads, and nothing else ----------
FROM build AS bench
RUN mkdir -p /bench \
 && cd "/src/PODS/POD.THICK/INSTRUMENTS" \
 && find . -type f \( -name '*.gui' -o -name '*.komand' \) -exec cp --parents {} /bench/ \; \
 && find /bench -type f | wc -l

# ---------- plugins: the Rust runtime ----------
FROM debian:bookworm-slim AS plugins

# libcap2-bin only long enough to set the two file capabilities below.
RUN apt-get update && apt-get install -y --no-install-recommends \
        libasound2 libopus0 ca-certificates libcap2-bin \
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
# gate/ and /run/apk-docker likewise for apk-docker-gate's two volumes: the
# inspects it keeps, and the socket it shares with the engine.
RUN mkdir -p /var/lib/apkaudio/mac /var/lib/apkaudio/aes67 /var/lib/apkaudio/gate /run/apk-docker \
 && chown -R 1000:1000 /var/lib/apkaudio /run/apk-docker
ENV APKAUDIO_MAC_CACHE=/var/lib/apkaudio/mac/oui_cache.txt

# THE BENCH'S SHEETS AND VOCABULARY, NOT THE WHOLE LIBRARY: `apk-visa` reads
# each model's `<Model>.gui` (the `declared` block) and `<Model>.komand` (the
# SCPI an `on_connect` names) — 2 MB of the library's 57 MB, which is mostly
# captures and datasheets. Picked in the build stage, which already holds it.
COPY --from=bench /bench/ /opt/apk/Instruments/
ENV APK_INSTRUMENTS_DIR=/opt/apk/Instruments

USER 1000:1000
WORKDIR /var/lib/apkaudio

# NO IMAGE STAMP IN HERE: an ARG invalidates every layer after it. The runner publishes
# APK_IMAGE_REV from the ENVIRONMENT instead, which the compose base passes.
