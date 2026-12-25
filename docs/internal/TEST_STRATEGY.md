# Test strategy

## What runs, and where

| Layer | What it covers | Where |
|---|---|---|
| Unit and contract tests | Rules, parsers, every service provider, the operation journal | `cargo test`, Windows and Linux on every pull request |
| The real binary in a sandbox | Uninstall, shims, the API, worktrees with real Git and SQLite, an assistant's MCP session, a made-up Herd brought over and taken back | `crates/*/tests`, same |
| The real binary with real apps | A Go and a Node app: agreed to, killed, changed, failing, stopped with all they started | `crates/kiln-cli/tests/apps.rs`; served by name over HTTPS, with Python too, in the Scenario |
| The real binary on real MySQL | Restoring, copying, refusing, a copy cut off, worktrees with their own databases | `crates/kiln-cli/tests/databases.rs`: in the Scenario, and by hand with `KILN_TEST_MYSQL` |
| Scenario | Real services end to end, crash and reboot, both ways to uninstall, the PC the same after | `tests/ci/windows-services.ps1`, on pull requests that touch what it tests |
| Installer | Install, upgrade over a running Kiln, signed update, tampered ones refused | `tests/ci/windows-installer.ps1`, same |
| App | Logic, pages, contrast; the built app end to end | Vitest, Playwright |
| Documentation | The command reference and every `kiln` line against the program; links; each page with axe | `ci.yml` on Windows; `docs.yml` |
| By hand | Beside a running Herd; trust prompts | `tests/manual` |

`cargo test` alone shows the tests in `databases.rs` as ignored: they need MySQL's programs. The top
of the file says how to run them.

## Rules

1. A feature that can lose data has a test that tries to lose it.
2. A test of a refusal checks that nothing changed, not only the message.
3. A fix comes with the test that would have caught it, or its issue says why there is none.
4. A CI failure is read before it is called a flake.
5. Tests never touch the user's own sites, databases or Kiln.
6. A test that can't run says so. One that passes without checking is worse than none.
7. A command the app runs is tested for the events the app waits for, not only its outcome.

## Baseline

`main` at 0.1.3, 2026-12-24, on Windows: 605 passed, 0 failed, 1 ignored. App: 110 passed.

## Not covered, most important first

1. A real service update and the way back: needs two pinned patches of one series.
2. Two changes to one database at once, or a shutdown during a rollback.
3. An older state database, with data in it, opened by a newer Kiln.
4. Copying from Herd's, XAMPP's or a container's server. (DBngin's MySQL 8.4.2 was, by hand, with
   `KILN_TEST_MYSQL_SOURCE`.)
5. A database of several gigabytes.
6. A Herd whose sites have PHP versions of their own.
