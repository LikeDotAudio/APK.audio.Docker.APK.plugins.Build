# APK.audio — the plugin images: every plugin binary, built once.
#   docker compose -f 'PODS/POD:THICK/discovery/Docker/docker-compose.yml' --profile build build
#   docker build -f 'PODS/POD:THICK/discovery/Docker/Dockerfile' --target plugins -t apk-plugins:local .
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
# own, because twenty Rust builds of one lockfile is nineteen too many. Each
# plugin's source is its own stack's SRC/ (APK:plugin:DANTE/SRC, …), the
# libraries' are APK:lib:*/SRC, and the workspace manifest, lockfile and runner
# are this stack's SRC/ — the orchestrator and oaRustCore build the same crates.
#
# NOT BUILT FROM Core/. The plugin workspace is APK:discovery/SRC/Cargo.toml, and nothing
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
COPY ["contracts/rust",   "./PODS/POD:THICK/BareMetal/SRC/contracts/rust"]
COPY ["contracts/tokens", "./PODS/POD:THICK/BareMetal/SRC/contracts/tokens"]
# EVERY WORKSPACE MEMBER, ONE COPY PER STACK. The members live in their own
# stack repos at the pod root, and cargo refuses a workspace with a member
# missing, so each SRC/ lands at its checkout path. One COPY per folder because
# a directory source copies its CONTENTS, never the folder itself.
# apkaudio-visa's build.rs finds knownDevices.json in APK:data:INSTRUMENTS/SRC.
COPY ["PODS/POD:THICK/LIBRARY/lib:MAC_LOOKUP/SRC",    "./PODS/POD:THICK/LIBRARY/lib:MAC_LOOKUP/SRC"]
COPY ["PODS/POD:THICK/LIBRARY/lib:EMBER/SRC",         "./PODS/POD:THICK/LIBRARY/lib:EMBER/SRC"]
COPY ["PODS/POD:THICK/LIBRARY/lib:MQTT/SRC",          "./PODS/POD:THICK/LIBRARY/lib:MQTT/SRC"]
COPY ["PODS/POD:THICK/LIBRARY/lib:NCP/SRC",           "./PODS/POD:THICK/LIBRARY/lib:NCP/SRC"]
COPY ["PODS/POD:THICK/LIBRARY/lib:SMPTE2138/SRC",     "./PODS/POD:THICK/LIBRARY/lib:SMPTE2138/SRC"]
COPY ["PODS/POD:THICK/LIBRARY/lib:SNMP/SRC",          "./PODS/POD:THICK/LIBRARY/lib:SNMP/SRC"]
COPY ["PODS/POD:THICK/LIBRARY/lib:BENCH/SRC",         "./PODS/POD:THICK/LIBRARY/lib:BENCH/SRC"]
COPY ["PODS/POD:THICK/INSTRUMENTS",                     "./PODS/POD:THICK/INSTRUMENTS"]
COPY ["PODS/POD:THICK/DATA/data:ESP32/SRC",        "./PODS/POD:THICK/DATA/data:ESP32/SRC"]
COPY ["PODS/POD:THICK/DATA/data:NETWORK/SRC",      "./PODS/POD:THICK/DATA/data:NETWORK/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:AES67/SRC",      "./PODS/POD:THICK/plugin/plugin:AES67/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:AES70/SRC",      "./PODS/POD:THICK/plugin/plugin:AES70/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:DANTE/SRC",      "./PODS/POD:THICK/plugin/plugin:DANTE/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:MILAN/SRC",      "./PODS/POD:THICK/plugin/plugin:MILAN/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:PING/SRC",       "./PODS/POD:THICK/plugin/plugin:PING/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:SOUNDCARD_IN/SRC",  "./PODS/POD:THICK/plugin/plugin:SOUNDCARD_IN/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:SOUNDCARD_OUT/SRC", "./PODS/POD:THICK/plugin/plugin:SOUNDCARD_OUT/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:PTP/SRC",        "./PODS/POD:THICK/plugin/plugin:PTP/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:DNSSD/SRC",      "./PODS/POD:THICK/plugin/plugin:DNSSD/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:PRINTERS/SRC",   "./PODS/POD:THICK/plugin/plugin:PRINTERS/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:RAVENNA/SRC",    "./PODS/POD:THICK/plugin/plugin:RAVENNA/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:SAP/SRC",        "./PODS/POD:THICK/plugin/plugin:SAP/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:APPLETV/SRC",    "./PODS/POD:THICK/plugin/plugin:APPLETV/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:CHROMECAST/SRC", "./PODS/POD:THICK/plugin/plugin:CHROMECAST/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:PLAYSTATION/SRC", "./PODS/POD:THICK/plugin/plugin:PLAYSTATION/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:NETBOX/SRC",     "./PODS/POD:THICK/plugin/plugin:NETBOX/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:NETGEAR/SRC",    "./PODS/POD:THICK/plugin/plugin:NETGEAR/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:TRENDNET/SRC",   "./PODS/POD:THICK/plugin/plugin:TRENDNET/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:MIDI/SRC",       "./PODS/POD:THICK/plugin/plugin:MIDI/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:NMOS/SRC",       "./PODS/POD:THICK/plugin/plugin:NMOS/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:NMOS_CONTROL/SRC", "./PODS/POD:THICK/plugin/plugin:NMOS_CONTROL/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:OSC/SRC",        "./PODS/POD:THICK/plugin/plugin:OSC/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:SQL/SRC",        "./PODS/POD:THICK/plugin/plugin:SQL/SRC"]
COPY ["PODS/POD:THICK/plugin/plugin:VISA/SRC",       "./PODS/POD:THICK/plugin/plugin:VISA/SRC"]
# Last, because it is the one that names all the others: the workspace
# manifest, the lockfile and RUNNER (apk-plugin-runner).
COPY ["PODS/POD:THICK/discovery/SRC",                    "./PODS/POD:THICK/discovery/SRC"]

# --bins over the workspace, --locked so the image is the lockfile's versions
# and not today's. Every executable lands in /out by name; `find` rather than a
# list, so a plugin that gains a binary does not also need a line here.
RUN cargo build --release --locked --bins \
      --manifest-path "PODS/POD:THICK/discovery/SRC/Cargo.toml" \
 && mkdir -p /out \
 && find /src/target/release -maxdepth 1 -type f -perm -u+x -exec cp {} /out/ \; \
 && ls -1 /out

# ---------- bench: the instrument sheets apk-visa reads, and nothing else ----------
FROM build AS bench
RUN mkdir -p /bench \
 && cd "/src/PODS/POD:THICK/INSTRUMENTS" \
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
#   apk-discovery-engine  AF_PACKET ARP sweep, and the PTP
#              sniffer on UDP 319/320                    -> net_raw, net_bind_service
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
 && setcap cap_net_raw,cap_net_bind_service+eip /usr/local/bin/apk-discovery-engine \
 && setcap cap_net_bind_service+eip /usr/local/bin/apk-aes67 \
 && setcap cap_net_raw+eip /usr/local/bin/apk-ping \
 && apt-get purge -y libcap2-bin && apt-get autoremove -y \
 && rm -rf /var/lib/apt/lists/*

# The MAC vendor cache, on the named volume `mac-lookup-cache` shared by every
# plugin that resolves an OUI (audit §10.2, "library only"). Created here and
# owned by 1000 so the volume is seeded writable: a fresh named volume copies
# the image directory's ownership once, and never again.
# aes67/ likewise for `aes67-state`, where APK:plugin:AES67 saves its settings.
RUN mkdir -p /var/lib/apkaudio/mac /var/lib/apkaudio/aes67 && chown -R 1000:1000 /var/lib/apkaudio
ENV APKAUDIO_MAC_CACHE=/var/lib/apkaudio/mac/oui_cache.txt

USER 1000:1000
WORKDIR /var/lib/apkaudio

# ---------- plugins-python: the Rust runtime plus the Python probes ----------
# desktop-monitor and spacenavigator run from here (APK:plugin:DESKTOP_MONITOR,
# APK:plugin:SPACENAVIGATOR) and serial_com (APK:plugin:SERIAL_COM, was RS232);
# and `apk-visa` (plugin:VISA, PLAN-3316.01 step 6.6), a Rust binary whose
# probe and write are `python3 -c` programs over pyvisa — so it runs HERE.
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
# The in-image folder names are the old PROBES layout on purpose: the compose
# files' working_dir and the probes' own NODE_ROOT arithmetic both use them.
# THE BENCH'S SHEETS AND VOCABULARY, NOT THE WHOLE LIBRARY: `apk-visa` reads
# each model's `<Model>.gui` (the `declared` block) and `<Model>.komand` (the
# SCPI an `on_connect` names) — 2 MB of the library's 57 MB, which is mostly
# captures and datasheets. Picked in the build stage, which already holds it.
COPY --from=bench /bench/ /opt/apk/Instruments/
ENV APK_INSTRUMENTS_DIR=/opt/apk/Instruments
COPY ["PODS/POD:THICK/plugin/plugin:DESKTOP_MONITOR/SRC", "/opt/apk/BareMetal/Monitor Probes/Linux Desktop Monitor"]
COPY ["PODS/POD:THICK/plugin/plugin:SPACENAVIGATOR/SRC", "/opt/apk/BareMetal/Monitor Probes/SpaceNavigator"]
# SERIAL_COM: the headless watcher and the config.ini SERIAL.py writes its
# aliases into. SERIAL.py itself comes along (it is in SRC/) but is not run.
COPY ["PODS/POD:THICK/plugin/plugin:SERIAL_COM/SRC", "/opt/apk/BareMetal/Monitor Probes/SERIAL_COM"]
COPY ["PODS/POD:THICK/BareMetal/SRC/Baremetal:Manager/mqtt_broker_discovery.py", "/opt/apk/BareMetal/Baremetal:Manager/mqtt_broker_discovery.py"]
# `incoming/api` for the probes — the Python half of apk-plugin-runner's api.rs.
# BESIDE mqtt_broker_discovery.py DELIBERATELY: that is the directory every probe
# already puts on sys.path with its own two-levels-up arithmetic, so a probe
# imports this with no new path dance to get wrong. See RUNNER/python/ for why
# the shape is shared rather than copied into each probe.
COPY ["PODS/POD:THICK/discovery/SRC/RUNNER/python/apk_plugin_api.py", "/opt/apk/BareMetal/Baremetal:Manager/apk_plugin_api.py"]
COPY ["PODS/POD:databus/DATABUS:agent:MQTT/config.ini", "/opt/apk/BareMetal/Storage:MQTT/config.ini"]
# A read-only root: no .pyc written beside the sources, which would fail anyway.
ENV PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1
USER 1000:1000

# NO IMAGE STAMP IN HERE: an ARG invalidates every layer after it, and in a
# multi-stage file that is the pip layer too. The runner publishes
# APK_IMAGE_REV from the ENVIRONMENT instead, which the compose base passes.
