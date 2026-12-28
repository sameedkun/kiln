# Test strategy

## What runs, and where

| Layer | What it covers | Where |
|---|---|---|
| Unit and contract tests | Rules, parsers, every service provider, the operation journal | `cargo test`, Windows and Linux on every pull request |
| The real binary in a sandbox | Uninstall, shims, the API, worktrees with real Git and SQLite, an assistant's MCP session, a made-up Herd brought over and taken back | `crates/*/tests`, same |
| The real binary with real apps | A Go and a Node app: agreed to, killed, changed, failing, stopped with all they started | `crates/kiln-cli/tests/apps.rs`; served by name over HTTPS, with Python too, in the Scenario |
| The real binary on real MySQL | Restoring, copying, refusing, a copy cut off, worktrees with their own databases | `crates/kiln-cli/tests/databases.rs`: in the Scenario, and by hand with `KILN_TEST_MYSQL` |
| The real binary on other real servers | Redis 8.8 into 8.10 and MongoDB, copied and compared; PostgreSQL run with DBngin's programs | `redis.rs`, `mongodb.rs` in the Scenario; `other_tools.rs` by hand |
| Containers | Copies out of real MySQL, MariaDB, PostgreSQL, Redis and MongoDB containers, by name | `containers.rs`, on Linux in `ci.yml` |
| A service moved to a newer patch and back | Real servers with data: the version, the data, the port, asked first, stopped stays stopped; a patch that doesn't start | `service_update.rs`: Redis and MariaDB in the Scenario, MySQL and PostgreSQL by hand on 2026-12-26 (1.3 GB of downloads) |
| Two changes to one database, and one that is cut off | On a real MySQL that Kiln runs: snapshots and dumps during a rollback, two rollbacks, a shutdown, a `kiln` that is ended, a snapshot that is ended | `database_changes.rs`, in the Scenario |
| A database of several gigabytes | Snapshot, rollback, load, drop, and every row compared | `big_database.rs`, by hand: ten minutes and 20 GB of room, more than CI should spend on each change. 3 GB on 2026-12-26; Kiln used 47 MB of memory |
| Older states | Every format from 1 to 9 with data in every table; several programs that find an old one at once | `crates/kiln-state/src/schema.rs` |
| A change of the state's format | With a made-up next format: the copy, a copy or a step that fails, who is told and where; no word of it in `--json`, a pipe, `kiln mcp`, `php` or `node` | `schema.rs`; `state_format.rs` in `kiln-cli`, `older_state.rs` in `kiln-daemon` and `kiln-runtime` |
| Scenario | Real services end to end, crash and reboot, both ways to uninstall, the PC the same after. Three groups at once, each on a machine of its own; every check runs in exactly one, which its last job proves against `windows-services.checks.txt` | `tests/ci/windows-services.ps1`, on pull requests that touch what it tests |
| Installer | Install, upgrade over a running Kiln, signed update, tampered ones refused; the first public Kiln with sites, a service and a changed `.env`, this one over it, back, and forward again; a Kiln with a made-up next state format over it, and back by the very words of the guide, in PowerShell 5.1 and 7 | `tests/ci/windows-installer.ps1`, same |
| App | Logic, pages, contrast; the built app end to end | Vitest, Playwright |
| Documentation | The command reference and every `kiln` line against the program; links; each page with axe | `ci.yml` on Windows; `docs.yml` |
| By hand | Beside a running Herd; trust prompts | `tests/manual` |

`cargo test` alone shows the tests on real servers as ignored: they need the servers' programs. The top
of each file says how to run them.

## Rules

1. A feature that can lose data has a test that tries to lose it.
2. A test of a refusal checks that nothing changed, not only the message.
3. A fix comes with the test that would have caught it, or its issue says why there is none.
4. A CI failure is read before it is called a flake.
5. Tests never touch the user's own sites, databases or Kiln.
6. A test that can't run says so. One that passes without checking is worse than none.
7. A command the app runs is tested for the events the app waits for, not only its outcome.
8. A new check in the Scenario goes into one group's section, and its name into the list.

## Baseline

After 0.1.8, 2026-12-26, on Windows: 850 passed, 0 failed, 46 ignored (they need real servers). App: 220 passed.

## Not covered, most important first

1. Copying from Herd's own database servers and from XAMPP's. Herd's come with Herd Pro, which isn't at hand. DBngin's
   MySQL, PostgreSQL and Redis were tried by hand, with their programs on data of the test's own.
2. Containers with Docker Desktop on Windows: CI's Windows machines run no Linux containers.
