# Engineering decisions

Decisions are recorded one per file in [docs/adr](../adr), indexed in [docs/README.md](../README.md).
This page says which matter most, and what is open. It doesn't repeat them.

## Read these first

| Question | Decision |
|---|---|
| How can every change be undone? | [0004](../adr/0004-reversible-operation-engine.md) |
| Why does the app run `kiln` as a program? | [0026](../adr/0026-kilnd-daemon-and-local-api.md), [0053](../adr/0053-api-v2-and-json-output.md) |
| What may run as administrator? | [0009](../adr/0009-windows-privileged-helper.md) |
| How does Kiln live beside Herd and others? | [0019](../adr/0019-coexistence.md), [0037](../adr/0037-service-ports-and-coexistence.md) |
| What does a project say about itself? | [0027](../adr/0027-project-config-kiln-toml.md) |
| When is data deleted? | [0049](../adr/0049-data-safety.md), [0086](../adr/0086-automatic-snapshots.md) |
| How are databases copied? | [0097](../adr/0097-copying-databases.md) |
| How do Herd's sites come over? | [0101](../adr/0101-moving-sites-from-herd.md) |
| When does Kiln run a project's own command? | [0102](../adr/0102-sites-that-serve-themselves.md) |

## Settled in this round

- **`kiln.toml` stays the project file.** A second one (`.kiln.yaml` was considered) would leave two
  that can disagree. New keys go into it; unknown ones are warned about, not refused.
- **Services stay native.** Containers are a source to copy from.
- **Copying databases has a crate of its own** for what needs no server, `kiln-migrate`. The commands
  stay in `kiln-cli`, which the daemon and the MCP server run as a program.
- **The name stays Kiln** (the owner, 2026-12-25), though other developer tools use it too. A new logo
  comes later.

## Open

- **The state database and older versions.** A newer Kiln changes its format when it first opens it,
  and older ones then refuse it. A copy beside it first would be a way back.
- **Toolchains.** Sites that serve themselves use the PC's own ([0102](../adr/0102-sites-that-serve-themselves.md)).
  If Kiln is to install one besides PHP and Node, the smallest seam seems to be a description of a
  toolchain (its tools, version files, how it is found and installed), with Node moved onto it first.
