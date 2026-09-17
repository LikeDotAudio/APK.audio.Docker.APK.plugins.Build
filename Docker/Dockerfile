# APK.audio — the plugin images: every plugin binary, built once.
#   docker compose -f 'APK:PODS/POD:APK/APK:plugins:Build/Docker/docker-compose.yml' build
#   docker build -f 'APK:PODS/POD:APK/APK:plugins:Build/Docker/Dockerfile' --target plugins -t apk-plugins:local .
# ⚠️ The build context is the REPO ROOT (`context: ../../../..` from the compose
#    files), because the plugins reach contracts at <repo>/contracts. Every COPY
#    below is repo-root-relative, and what trims that context is
#    <repo>/.dockerignore (**/target, **/node_modules): Docker reads an ignore
#    file only at the CONTEXT root, or as `Dockerfile.dockerignore` beside this
#    file under BuildKit — and buildx is not installed on this bench, so a plain
#    `docker build` is the legacy builder, which reads the context root only.
#    That is also why nothing below uses `RUN --mount` or a named context.
#
# ONE BUILDER, TWO RUNTIMES, TWENTY-ODD SERVICES (audit §10.3, PLAN-3316.01).
# Each plugin stack at the pod root (APK:plugin:DANTE, APK:plugin:MILAN, …) runs
# one binary out of the image built here; none of them has a Dockerfile of its
# own, because twenty Rust builds of one lockfile is nineteen too many. The
# source stays in APK:BareMetal/PLUGINS, where the orchestrator and oaRustCore
# also build it — this folder holds the recipe only.
#
# NOT BUILT FROM Core/. The plugin workspace is PLUGINS/Cargo.toml, and nothing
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
# (APK:BareMetal/SRC/contracts -> <repo>/contracts), and COPY carries a symlink
# as a symlink that would point out of the image. So the two directories the
# crate needs are copied as REAL paths to the place the link names, and no link
# is involved. `tokens/` rides along because tokens.rs compiles brand.json in.
COPY ["contracts/rust",   "./APK:PODS/POD:APK/APK:BareMetal/SRC/contracts/rust"]
COPY ["contracts/tokens", "./APK:PODS/POD:APK/APK:BareMetal/SRC/contracts/tokens"]
# The whole plugin tree: the workspace manifest and lockfile live at its root,
# and apkaudio-visa's build.rs finds knownDevices.json in
# PLUGIN:instruments:VISA beside it.
COPY ["APK:PODS/POD:APK/APK:BareMetal/PLUGINS", "./APK:PODS/POD:APK/APK:BareMetal/PLUGINS"]

# --bins over the workspace, --locked so the image is the lockfile's versions
# and not today's. Every executable lands in /out by name; `find` rather than a
# list, so a plugin that gains a binary does not also need a line here.
RUN cargo build --release --locked --bins \
      --manifest-path "APK:PODS/POD:APK/APK:BareMetal/PLUGINS/Cargo.toml" \
 && mkdir -p /out \
 && find /src/target/release -maxdepth 1 -type f -perm -u+x -exec cp {} /out/ \; \
 && ls -1 /out

# ---------- plugins: the Rust runtime ----------
FROM debian:bookworm-slim AS plugins

# libcap2-bin only long enough to set the two file capabilities below.
RUN apt-get update && apt-get install -y --no-install-recommends \
        libasound2 libopus0 ca-certificates libcap2-bin \
    && rm -rf /var/lib/apt/lists/*

COPY --from=build /out/ /usr/local/bin/

# FILE CAPABILITIES ON EXACTLY TWO BINARIES. This is the line the whole plan is
# for: the orchestrator used to carry NET_RAW, NET_ADMIN and NET_BIND_SERVICE
# for every hunter in it, and a web-reachable process held raw sockets.
#   apk-milan  AVDECC over AF_PACKET                     -> net_raw, net_admin
#   apk-ptp    gPTP over raw Ethernet, PTPv1/v2 on UDP
#              319/320 (below 1024)                      -> net_raw, net_bind_service
# The container runs as uid 1000, and a non-root process gets a capability only
# from the FILE — `+eip` — AND only if compose's cap_add leaves it in the
# bounding set. Either half alone fails silently ("raw packet capture denied").
# ⚠️ So the compose files must NOT set no-new-privileges: file capabilities are
#    gained at exec, which is exactly what that flag forbids.
RUN setcap cap_net_raw,cap_net_admin+eip /usr/local/bin/apk-milan \
 && setcap cap_net_raw,cap_net_bind_service+eip /usr/local/bin/apk-ptp \
 && apt-get purge -y libcap2-bin && apt-get autoremove -y \
 && rm -rf /var/lib/apt/lists/*

# The MAC vendor cache, on the named volume `mac-lookup-cache` shared by every
# plugin that resolves an OUI (audit §10.2, "library only"). Created here and
# owned by 1000 so the volume is seeded writable: a fresh named volume copies
# the image directory's ownership once, and never again.
RUN mkdir -p /var/lib/apkaudio/mac && chown -R 1000:1000 /var/lib/apkaudio
ENV APKAUDIO_MAC_CACHE=/var/lib/apkaudio/mac/oui_cache.txt

USER 1000:1000
WORKDIR /var/lib/apkaudio

# ---------- plugins-python: the Rust runtime plus the Python probes ----------
# desktop-monitor and spacenavigator run from here (APK:plugin:DESKTOP_MONITOR,
# APK:plugin:SPACENAVIGATOR); visa and rs232 will, once they have a headless
# entry point (PLAN-3316.01 steps 6.5/6.6 — not yet).
FROM plugins AS plugins-python
USER root
# DEBIAN'S PACKAGES, NOT `pip install -r APK:PODS/requirements.txt`. That file
# carries python-rtmidi, which compiles C++ against ALSA headers this slim image
# does not have, and five test-harness libraries no container runs. The probes
# import paho-mqtt (<3, which bookworm's 1.6 is), psutil and — for serial
# instruments later — pyserial; pyvisa and pyvisa-py are pure Python and not
# packaged by bookworm, so those two alone come from pip, at the bounds that
# file sets, so this image cannot drift from the node that talks to the same
# instruments. The bounds are QUOTED: `>` in shell form is a redirection.
RUN apt-get update && apt-get install -y --no-install-recommends \
        python3 python3-pip python3-paho-mqtt python3-psutil python3-serial \
    && pip3 install --no-cache-dir --break-system-packages 'pyvisa>=1.11' 'pyvisa-py>=0.5' \
    && apt-get purge -y python3-pip && apt-get autoremove -y \
    && rm -rf /var/lib/apt/lists/*

# THE PROBES AT THE SHAPE THEY RESOLVE THEIR NEIGHBOURS BY. Each computes
# NODE_ROOT as two levels above its own folder, then reads
# <NODE_ROOT>/Storage:MQTT/config.ini (the master overlay) and imports
# <NODE_ROOT>/Baremetal:Manager/mqtt_broker_discovery.py. The node image lands
# them at /app/BareMetal for the same reason; this is that layout, and only the
# three things the probes open — not the node's whole manager tree.
COPY ["APK:PODS/POD:APK/APK:BareMetal/PLUGINS/PLUGIN:monitor:PROBES/Linux Desktop Monitor", "/opt/apk/BareMetal/Monitor Probes/Linux Desktop Monitor"]
COPY ["APK:PODS/POD:APK/APK:BareMetal/PLUGINS/PLUGIN:monitor:PROBES/SpaceNavigator", "/opt/apk/BareMetal/Monitor Probes/SpaceNavigator"]
COPY ["APK:PODS/POD:APK/APK:BareMetal/SRC/Baremetal:Manager/mqtt_broker_discovery.py", "/opt/apk/BareMetal/Baremetal:Manager/mqtt_broker_discovery.py"]
COPY ["APK:PODS/POD:databus/DATABUS:agent:MQTT/config.ini", "/opt/apk/BareMetal/Storage:MQTT/config.ini"]
# A read-only root: no .pyc written beside the sources, which would fail anyway.
ENV PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1
USER 1000:1000

# NO IMAGE STAMP IN HERE: an ARG invalidates every layer after it, and in a
# multi-stage file that is the pip layer too. The runner publishes
# APK_IMAGE_REV from the ENVIRONMENT instead, which the compose base passes.
