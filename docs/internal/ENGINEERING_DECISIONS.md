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

## Settled in this round

- **`kiln.toml` stays the project file.** A second one (`.kiln.yaml` was considered) would leave two
  that can disagree. New keys go into it; unknown ones are warned about, not refused.
- **Services stay native.** Containers are a source to copy from.
- **Copying databases has a crate of its own** for what needs no server, `kiln-migrate`. The commands
  stay in `kiln-cli`, which the daemon and the MCP server run as a program.

## Open

- **The name.** "Kiln" is used by other developer tools, one of them an AI app that installs a
  `Kiln.exe` on Windows, another a command called `kiln`. A change touches the update path of installed
  copies, state folders, `kiln.toml` in people's repositories, the certificate authority's name, the
  marks Kiln leaves so that it can undo, the winget id and MCP settings. Old names would have to be
  read for good. No candidate has had a trademark or domain check.
- **The state database and older versions.** A newer Kiln changes its format when it first opens it,
  and older ones then refuse it. A copy beside it first would be a way back.
- **Languages.** The smallest seam seems to be a description of a toolchain (its tools, version files,
  how it is found and installed), with Node moved onto it first, and a site type for "an app that serves
  itself", from the dev processes and proxies Kiln has. PHP's own handling stays.
