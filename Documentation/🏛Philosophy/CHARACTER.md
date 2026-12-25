# Character — DISCOVERY.Engine

← [Wiki home](../README.md)

A strict census taker: it believes only what answers, and it says who died and why.

## What it cares about

**Unreachable is dead.** The log lines are not soft:

> `💀 [KILLER] Device {make} {model} [{ip}:{port}] is DEAD / unresponsive!` (`ENGINE/src/killer/patrol/devices.rs:91`)

PTP clocks, mDNS services and SAP sessions get the same line (`ENGINE/src/killer/patrol/`).

**A person's word sits above discovery.** A listen-only unit answers nothing, so the card asks a human:

> "LISTEN-ONLY UNITS ARE PROVEN BY EAR (owner, 2026-11-12)" (`ENGINE/src/ear_proof.rs:3`)

A declaration is shown above what was found (`ENGINE/config.ini` `[declarations]`, "THE ROSETTA STONE OVERRIDE").

**Polite to the bus.** A unit that refuses `*LRN?` is logged once: "does not answer *LRN? — remembered, never asked again" (`ENGINE/src/scanner/learn.rs:353`).

## Its voice

Emoji-tagged lines (`🔍 Starting APK Discovery Engine`, `💀 Presence TTL (death after silence)`), a Graveyard tab, a resurrect button. Comments record the owner's words with a date, for example "why so low res?" in the heatmap (`ENGINE/src/cad-wifi-heatmap.js:163`).

## Odd choices, and their scars

- **No Docker socket, at all.** It asks DockTor over MQTT, so the engine can ask for only five verbs on known names.
- **A failed crate becomes a sleeping stub**, so one bad plugin does not take the whole image down (`Docker/Dockerfile`).
- **A box that leads a Cast group is not the group**: a row is named after the box's own instance (`[roster] hosted_classes`, ROAD-3721).
- **"LISTED IS KINDA, NOT ONLINE"**: a pulled module once stayed listed (`ENGINE/src/status/instruments.js:40`).
- **VXI-11 silence is not a gateway**: a bus is walked only when `inst0` is refused (commit 567eaa1).
- **Docker 29 chunks socket replies**; the bare-host path dechunks them or live containers read as absent.
