# Architecture

A map for someone about to change Kiln. The reasons are in the [decisions](ENGINEERING_DECISIONS.md).

```text
 desktop app (Tauri, React)      an AI assistant         a terminal
        │ JSON-RPC, per-user socket     │ MCP over stdio       │
        ▼                               ▼                      │
     kilnd ── allow.rs: which commands  kiln mcp               │
        │     may run, and how          │                      │
        └──────────► runs `kiln --json …` ◄────────────────────┘
                              │
      ┌──────────────┬────────┴──────┬───────────────────┐
      ▼              ▼               ▼                   ▼
  state.db      kiln-ops         supervisors        kiln-helper
  (SQLite)   prepare, journal,   PHP workers,      the only part run as
             verify, undo        services, dev     administrator: a fixed
                                 processes         list of operations
```

**One implementation.** The app and assistants run the same `kiln` commands a person does. `--json` gives
events, then one result. A command that asks stops at its question when run as a preview, so a preview
never changes anything.

## Crates

| Crate | Holds | Uses |
|---|---|---|
| `kiln-core`, `kiln-ops`, `kiln-sys` | Names; the undo engine; the only `unsafe` code | nothing of Kiln's |
| `kiln-state` | The state database and journal | ops, sys |
| `kiln-platform` | Hosts file, PATH, trust, `.env` edits, each undoable | core, ops, sys |
| `kiln-helper`, `kiln-pki` | Administrator operations; the certificate authority | platform, core, sys |
| `kiln-fetch`, `kiln-php`, `kiln-node` | Checked downloads; runtimes | sys |
| `kiln-sites`, `kiln-runtime` | Which sites there are; which PHP and Node each gets | core, state |
| `kiln-services` | One provider per service, and what copying asks of a server | migrate, sys |
| `kiln-migrate` | Copying databases: what fits, what a dump holds, whether two are the same | nothing |
| `kiln-supervisor`, `kiln-web` | Processes kept up; Caddy | sys |
| `kiln-coexist`, `kiln-doctor` | Other tools, read-only; health rules | platform; nothing |
| `kiln-daemon` | The API, watching, the allow-list | services, state, supervisor, web |
| `kiln-cli` | Every command, and what ties the rest together | all |

## Where things are kept

| Folder | Holds |
|---|---|
| `%APPDATA%\Kiln` | `state.db` (settings, sites, services, the journal), the certificate authority, locks |
| `%LOCALAPPDATA%\Kiln` | Programs, `services\<name>\{data,snapshots}`, `processes`, `migrations`, `backups`, logs |
| A project | `kiln.toml`, if its team wants one |

## A site that serves itself

`kiln-sites/src/app.rs` reads the command from the project's files. `kiln-cli/src/site_app.rs` shows it,
keeps what was agreed to, and is the only way from there to the apps' supervisor, which runs nothing else.
`toolchain.rs` finds the program. `kiln-web` forwards to it, or answers with Kiln's page.

## Locks

- `kiln.lock`: one change at a time, for every command that changes Kiln's state or a database.
- Not held by reads, dumps, an open client, a site's own command, or while an app is waited for.
- `kiln migrate databases` has its own: one per database it makes.

## Known weak spots

- **`kiln-cli` is a third of the Rust code.** What works on instances, dumps, snapshots and attached
  servers (`service.rs`, `dump.rs`, `snapshot.rs`, `external.rs`, `service_update.rs`) mixes rules with
  printing and asking. It would make one crate, taken out when something other than the command line
  needs it, not before.
- **PHP and Node are written into** the shims, `kiln.toml` and the app. Other languages run with the PC's
  own tools. See [Toolchains](ENGINEERING_DECISIONS.md#open).
- **Services are compiled in.** A provider's pinned releases are constants.
