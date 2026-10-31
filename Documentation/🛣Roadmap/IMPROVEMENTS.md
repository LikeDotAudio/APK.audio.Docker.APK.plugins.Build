# 🛣 Improvements — DISCOVERY.Engine (from the 2026-10-30 architecture audit)

What this repo should change to meet the standard, most valuable first. Source: [🔍Audits/ARCHITECTURE-AUDIT.md](../%F0%9F%94%8DAudits/ARCHITECTURE-AUDIT.md).
← [Roadmap](INDEX.md)

| # | Improvement | Category | Effort (S/M/L) | Evidence |
|---|---|---|---|---|
| 1 | Move `DATA.ESP32`, `DATA.NETWORK` and `LIB.EMBER`/`LIB.MQTT`/`LIB.SNMP` onto the `members/` symlink scheme (drop `LIB.SMPTE2138`), then narrow the Dockerfile COPYs to what the members resolve to. **Waiting on LIBRARY/LIB.* (W03 `fix/W03-standalone.patch`) and DATA.ESP32/DATA.NETWORK (handoff filed)**; this repo's half is `fix/W02-members.sh`, to apply with theirs. | Coupling | M | `SRC/Cargo.toml` members, `Docker/Dockerfile` COPYs |
