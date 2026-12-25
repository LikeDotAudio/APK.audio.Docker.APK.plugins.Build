# Design ideas and directions — DISCOVERY.Engine

← [Wiki home](../README.md)

Ideas that the code and its history show. Roadmap items live only in the root `Documentation/🛣Roadmap/roadmap.htm`.

- **One lifecycle for every live table.** Each table is a `LiveTable<T: Discovered>`; every death goes through one `bury` path (`ENGINE/src/state/lifecycle/`).
- **The wire decides what runs.** A node declares a role; the engine raises a plugin when traffic for it appears. The plugin describes `raise` and `serves` in its own labels (ROAD-3437).
- **Identity before address.** A device is keyed by its resource, then MAC, then address.
- **The runner absorbs what agents repeated.** Sessions, unkept publishes and job loops moved into it (audit 2026-10-30).
- **Two languages, one shape**, held by a check, not by memory.
- **One page, two doors.** One `status.html` is generated into the OS window, never edited twice.
- **Split large files.** The status page and the runner were cut into parts (ROAD-3748, ROAD-3749).
