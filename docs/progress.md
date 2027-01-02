# Progress

**Last updated:** 2026-12-26 · **Current phase:** **Phase 4 done** (the desktop app on Windows; exit run P4-14 passed on the installed 0.1.2, 2026-12-22; 0.1.2 published; 0.1.3 brings in-app updates) · Before it: **Phase 3 done** (16 of 16 tasks; exit criteria met on CI and next to a running Herd; ADRs 0035–0049; Windows first, Linux on hold (ADR 0039); Phase 4, the desktop app on Windows: P4-01, P4-02 and P4-15 done (ADRs 0051–0053), P4-03 to P4-06 done (ADRs 0054–0057), P4-07 to P4-11 and P4-16 to P4-20 built (ADRs 0058–0067); P4-12 (WhoDB) dropped; Phase 4c (a richer app, after Lerd) planned, P4C-01 to P4C-13 and P4C-15 built (ADRs 0068 to 0079), P4C-14's spike passed and its ADR waits for the user; the user tests the rest of Phase 4 together at the end) · **Phase 2 done** (11 of 11 tasks; exit criteria met in both VMs; ADRs 0026–0034) · **Phase 1 done** (15 of 15 tasks) · **CI:** green on Windows, Linux, macOS

## At a glance

| Area | State |
|---|---|
| Research (how existing tools work, feature parity, risks) | **done**: private reconnaissance package, outside this repo |
| Architecture and key decisions | **done**: ADRs 0001–0049 accepted |
| Local CA (`kiln-pki`) | **done** (Windows): `.test`-only root, DPAPI-protected key, 30-day intermediate; `kiln ca init/info/trust`; verified on the dev machine: trust → in `CurrentUser\Root` → undo, store identical to baseline ([I-43](issues.md#i-43)) |
| Privileged helper (`kiln-helper`, Windows) | **done**: UAC per batch, private pipe, HMAC-signed messages, fixed operations (protocol v2) |
| Hosts DNS on Windows (`HostsBlockOp`) | **done**: `kiln hosts set` / `clear` and `kiln undo`, journaled, one UAC prompt per change; verified on the dev machine: set → resolve → undo, byte-identical ([I-42](issues.md#i-42)) |
| Repository, CI, license and dependency policy | **done** (plus a CI guard keeping `unsafe` inside `kiln-sys`) |
| Operation engine (`kiln-ops`) | **done**: engine, rollback, undo, recovery, shared journal contract tests |
| Durable state (`kiln-state`) | **done**: SQLite store, journal with full history, one-time JSONL import |
| OS wrappers (`kiln-sys`) | **growing**: `replace_file` / `write_replacing` / `rename_replace`; Windows pipes, SIDs, system directory, UAC launch, process handles, `AF_UNIX` connect, kill-on-close jobs; shared background-process helpers |
| Hosts-file editor (`kiln-platform::hosts`) | **done**: byte-safe, property-tested |
| Web server choice | **done**: Caddy ([spike 01](spikes/results/01-web-server.md)) |
| Windows DNS strategy | **done**: hosts block; NRPT rejected ([spike 02](spikes/results/02-windows-dns-part2.md)) |
| Web server (`kiln-web`, Caddy) | **done** (Windows): `kiln link`, `secure` / `unsecure`, `sites`, `web install/start/stop/reload/status`, `hosts sync`. Site changes **reload live** over a per-user admin socket (P1-07). Sites are **HTTP by default; HTTPS per site**. Verified against real Caddy 2.11.7 and **in Chrome**: HTTP page, HTTPS padlock with no warning, HTTP→HTTPS redirect |
| PHP runtimes (`kiln-php`, `kiln-fetch`) | **done** (Windows): `kiln php available/install/list/remove`; verified downloads from windows.php.net; real install of 8.4.27 checked |
| Serving a PHP site end to end | **works** (Windows): linked or parked projects run PHP through supervised php-cgi workers behind Caddy, with the framework's document root detected (Laravel, Symfony, Drupal, Craft, WordPress, …) |
| Living next to other tools | **done** (Windows): `kiln doctor` names Herd, XAMPP, Laragon, WampServer and who holds each web port; `kiln web start` moves to a free port (80→8080, 443→8443) and says why; `.test` names shared with another tool are flagged. Nothing of theirs is touched |
| Linux (Ubuntu 24.04 Desktop VM) | **part a done**: `kiln link`, `web install/start` (Caddy 2.11.7 for Linux, live reload over a Unix socket), `hosts sync` and `undo` through **one polkit password dialog per action**, `kiln doctor` (nsswitch, systemd-resolved, port owners from `/proc`). Checked in Firefox in the VM. **Part b done:** the CA root key in the desktop keyring; `kiln ca trust` for Chrome and Firefox (no password), `--system` for curl/PHP/Node (one dialog); `kiln uninstall` removes it all, keyring entry included. **Part c done:** `kiln php install 8.4` (Kiln's own static builds from `sameedkun/kiln-php`, SHA-256 pinned in Kiln, ADR 0025) or `--system` (the distribution's PHP), served by PHP-FPM, per-site versions switched live. **Part d done:** `kiln shims install` puts `php`/`composer` shims on PATH through a block in the shell startup files, undone byte for byte. **Linux now matches Windows for Phase 1.** |
| Integration tests in VMs | **done**: scripted runs in Windows 11 (with Laravel Herd running) and Ubuntu 24.04. A full Kiln session, then `kiln uninstall`, leaves the machine **as it was** in both; Herd's site and settings are untouched, and Kiln survives Herd restarting |
| Services (`kiln-services`, Phase 3) | **done** (Windows): MySQL, MariaDB, PostgreSQL, Redis, Mailpit (`mailpit.test`), Meilisearch, RustFS, MongoDB, Reverb (per project); phpMyAdmin and Adminer as sites; `kiln env use` with byte-exact undo; `[services]` and `herd.yml`; `kilnd` brings them back; `kiln db dump/restore`, `--keep-data`. Linux waits for containers (ADR 0039) |
| Integration tests on CI | **done**: the Windows services scenario on every push, in both uninstall modes; Herd coexistence by hand on a developer machine (`tests/manual/herd-check.ps1`). The VMs were deleted on 2026-11-04 |
| GUI | **not started** (Phase 4) |

<a id="phase-0"></a>
## Phase 0: foundations (done)

| Item | Status | Where |
|---|---|---|
| Apache-2.0 repo, README, CONTRIBUTING (clean-room rule, DCO), SECURITY, CODE_OF_CONDUCT, THIRD_PARTY_NOTICES | done | repo root |
| Rust workspace pinned to 1.99.1, edition 2024, `unsafe_code` forbidden, clippy pedantic | done | `Cargo.toml`, `rust-toolchain.toml` |
| `kiln-core`: validated `Tld` / `HostName` (refuses public TLDs) | done | `crates/kiln-core` |
| `kiln-ops`: `Operation` trait, `Engine` (batch all-or-nothing, undo, revert-all, crash recovery), `MemoryJournal`, `FileJournal` (fsync, torn-line repair) | done | `crates/kiln-ops` |
| `kiln-platform`: adapter traits (`DnsProvider`, `TrustStore`, `PathManager`), hosts block editor (bytes) | done | `crates/kiln-platform` |
| `kiln` CLI: `kiln plan hosts` (read-only preview) | done | `crates/kiln-cli` |
| CI: fmt, clippy `-D warnings`, tests on 3 OSes, cargo-deny, Dependabot | done | `.github/` |
| ADRs 0001–0007 | done | `docs/adr` |
| Spike 01: web server (nginx vs Caddy) | done | `docs/spikes/results/01-web-server.md` |
| Spike 02 Part 1: hosts block in Windows Sandbox | done | `docs/spikes/results/02-windows-dns-part1.md` |
| Spike 02 Part 2: NRPT vs hosts in a Hyper-V VM | done (recheck optional, [I-39](issues.md#i-39)) | `docs/spikes/results/02-windows-dns-part2.md` |

**Tests:** 20 unit and property tests (up to 20,000 property cases run locally). Four real bugs
were caught before release ([I-01](issues.md#i-01), [I-02](issues.md#i-02),
[I-04](issues.md#i-04), [I-05](issues.md#i-05)).

**Gate:** ADRs accepted ✓ · operation-engine property tests ✓ · CI green ✓.

<a id="phase-1"></a>
## Phase 1: MVP on Windows + Linux (done)

Tasks are defined in [plan.md](plan.md#phase-1-mvp-on-windows--linux).

| ID | Task | Status | Notes |
|---|---|---|---|
| P1-01 | State store (SQLite) + journal migration | **done** 2026-10-21 | see below |
| P1-02 | `kiln-helper` (Windows) | **done** 2026-10-21 | [ADR 0009](adr/0009-windows-privileged-helper.md); see below. Open: [I-41](issues.md#i-41); [I-42](issues.md#i-42) verified |
| P1-03 | `HostsBlock` provider (Windows) | **done** 2026-10-21 | see below |
| P1-04 | Linux (parts a–d) | **done** 2026-10-23 (a 10-22; b, c, d 10-23) | [ADR 0020](adr/0020-linux-dns-and-privilege.md), [0021](adr/0021-linux-ca-key-and-trust.md), [0022](adr/0022-linux-php-runtimes-and-fpm.md); see below. a: hosts DNS via pkexec, undo, Caddy, port owners. b: CA key in the keyring, trust in browsers and the system store. c: pinned static PHP or the system's, PHP-FPM pools. d: `php`/`composer` shims on PATH via the shell startup files ([ADR 0023](adr/0023-linux-shims-and-path.md)) |
| P1-05 | Local CA + trust stores | **done** 2026-10-21 (Windows) | see below; Linux key encryption + NSS with P1-04 |
| P1-06 | Caddy integration | **done** 2026-10-21 (Windows) | [ADR 0011](adr/0011-caddy-integration.md); see below. HTTP by default, HTTPS per site |
| P1-07 | Caddy admin API lockdown + live reload | **done** 2026-10-21 | [ADR 0012](adr/0012-caddy-admin-channel.md); see below. Admin on a per-user Unix socket, live reload; verified from a normal terminal |
| P1-08 | PHP runtime provider | **done** 2026-10-21 (Windows) | [ADR 0013](adr/0013-downloads-and-php-runtimes.md); see below. Shared verified downloader; `kiln web install` downloads Caddy |
| P1-09 | Process supervisor | **done** 2026-10-22 (Windows) | [ADR 0014](adr/0014-php-cgi-supervisor.md); see below. php-cgi pools behind Caddy, staggered recycling |
| P1-10 | Sites + drivers | **done** 2026-10-22 | [ADR 0015](adr/0015-parked-folders-and-drivers.md); see below. `kiln park`, document-root drivers (no Valet code) |
| P1-11 | Per-site PHP + shims | **done** 2026-10-22 (Windows) | [ADR 0016](adr/0016-per-site-php-and-shims.md); see below. `kiln isolate`, a pool per version, `php`/`composer` shims, reversible user PATH |
| P1-12 | `kiln doctor` | **done** 2026-10-22 | [ADR 0017](adr/0017-kiln-doctor.md); see below. Read-only checks with fixes; `--json` |
| P1-13 | `kiln plan` / `undo` / `uninstall --dry-run` | **done** 2026-10-22 | [ADR 0018](adr/0018-history-undo-uninstall.md); see below. `kiln history`, `kiln undo` (newest), `kiln uninstall` with full plan |
| P1-14 | Coexistence detection | **done** 2026-10-22 | [ADR 0019](adr/0019-coexistence.md); see below. Herd/XAMPP/Laragon/WampServer detected, free ports picked, shared names warned |
| P1-15 | Integration test VMs | **done** 2026-10-26 (Linux 10-23) | [ADR 0024](adr/0024-integration-test-vms.md); see below. Both scenarios pass: uninstall leaves the machine as it was, Herd untouched and restartable. Found and fixed [I-59](issues.md#i-59), [I-60](issues.md#i-60); [I-36](issues.md#i-36) fixed |

### P1-01 delivered (2026-10-21)

- **I-38 decided** ([ADR 0008](adr/0008-unsafe-confined-to-kiln-sys.md)): no crate wraps
  `ReplaceFileW` safely (`atomicwrites`, `atomic-write-file` and `staged_file` all rename).
  The new `kiln-sys` crate is the only place `unsafe` is allowed, with stricter lints: one
  operation per `unsafe` block, each with a `SAFETY` comment. A CI step fails if any other crate
  drops the workspace lints. `kiln_sys::replace_file` / `write_replacing` have tests on real
  Windows, including the I-25 regression: an explicit deny ACE survives `ReplaceFileW`, and a
  rename drops it.
- **`kiln-state`:** per-user SQLite database (`%APPDATA%\Kiln\state.db`, macOS
  `~/Library/Application Support/Kiln`, Linux `$XDG_STATE_HOME/kiln`).
  - WAL with `synchronous = FULL`, so every acknowledged journal entry is durable.
  - Numbered migrations through `user_version`; databases from a newer Kiln are refused.
  - Tables `settings`, `operations` (latest state) and `operation_events` (every transition).
  - `StateStore` implements `kiln_ops::Journal`.
- **Journal migration:** `StateStore::import_jsonl` replays the Phase 0 JSON Lines history in one
  transaction. It's read-only on the source, refused if anything was already imported or recorded,
  and ignores a torn tail without repairing it. `StateStore::open_dir` does this automatically once
  and keeps the old file as `journal.jsonl.imported`.
- **Contract tests:** `kiln_ops::testing` (feature `testing`) is one conformance suite that all
  three journals pass: memory, JSONL and SQLite.
- **End to end:** `tests/engine_on_sqlite.rs` shows a later "process" rolling back an interrupted
  operation and undoing everything, using only the SQLite journal.
- **CLI:** `kiln state info [--dir]` is read-only and never creates a database.
- **Tests:** 42 total (22 new). Clippy pedantic and cargo-deny are clean.

### P1-02 delivered (2026-10-21)

Design: [ADR 0009](adr/0009-windows-privileged-helper.md). Summary of what exists now:

- **`kiln-sys::win`** (the only `unsafe`, strict lints): `ServerPipe` is single instance, local
  only, with an SDDL DACL; `connect_pipe` uses identification-only QoS and retries;
  `client_process_id`; `current_user_sid` / `process_user_sid`; `system_directory`
  (`GetSystemDirectoryW`, never `SystemRoot`); `spawn_elevated` (UAC) plus `ElevatedProcess::wait`.
- **`kiln-helper` crate (no `unsafe`):**
  - `proto`: framed JSON. HMAC-SHA256 over protocol, direction, `seq` and the exact body bytes.
    The body is parsed only after verification. Strictly increasing `seq`, 1 MiB limit,
    unknown fields and operations rejected.
  - Fixed operations: `Ping`, `HostsSetBlock`, `Shutdown`.
  - `validate`: the helper re-checks the TLD (public ones refused), names, loopback only, and at
    most 10,000 entries.
  - `hosts`: `ReplaceFileW` write, read-only refused, sharing violations retried with backoff,
    missing file created (`created: true`), idempotent.
  - `server::serve`: DACL for the client's user only plus a medium label, checks the client PID,
    one session.
  - `client::HelperClient` and `client::launch` (UAC + connect).
  - `kiln-helper` binary with strict argument parsing (unknown flags → exit 64) and a 120 s
    session deadline.
- **Tests:** 28 new. 6 in `kiln-sys` + 1 manual (UAC). 17 helper unit tests: replay, reflection,
  tampering, wrong key, oversized frames, unknown operations, validation, lock retry, read-only.
  5 end-to-end on real pipes: full session byte-identical, raw signed attack requests refused, wrong key
  cut off, wrong process refused even with the key, and the real binary session plus a smuggled
  `--hosts` refused. The end-to-end suite passed 20 of 20 repeated runs.
- **Not yet:** `kiln` doesn't call the helper. That's the hosts `Operation` in P1-03.

### P1-03 delivered (2026-10-21)

- **`kiln_platform::hosts_op::HostsBlockOp`** (platform-neutral, journal kind
  `dns.hosts.block`) makes Kiln's block contain exactly a set of names. It sits behind a small
  `PrivilegedHosts` trait, so Linux reuses it with a polkit writer.
  - `prepare` records the previous Kiln block and whether the file existed.
  - `apply` and `revert` **ask for elevation only when something has to change**. Re-applying,
    verifying and crash recovery never prompt.
  - `revert` restores the *previous block*, so other tools' later edits survive. It refuses a
    hand-edited block unless `--force`, and deletes the file only if Kiln created it.
  - `register_hosts_block` lets a later process rebuild the op from the journal.
- **`kiln_helper::session::HelperSession`**: a lazily launched, shared helper session. The
  first real write launches `kiln-helper` (one UAC prompt), and the rest of the batch reuses
  it. A declined prompt becomes "nothing was changed".
- **Helper protocol v2** ([ADR 0009 amendment](adr/0009-windows-privileged-helper.md)):
  `remove_file_if_empty` deletes a file only if it would be left with zero bytes (undoing a
  creation).
- **CLI:** `kiln hosts set <names…>` / `kiln hosts clear` show a preview with before/after,
  confirm (`--yes` to skip), apply through the engine with the SQLite journal, and print the
  operation number. `kiln undo <n> [--force]` undoes it. Both roll back interrupted operations
  first.
- **Tests:** 12 new (82 total).
  - 8 operation tests with a direct writer: byte-exact undo, no privileged call when nothing
    changes (including recovery), drift protection, foreign edits survive, a created file is
    deleted, the previous block is restored, params round-trip, preview.
  - 1 helper test for deletion of an emptied created file only.
  - 3 full-stack tests on a real pipe: SQLite journal → engine → op → session → helper →
    file, with undo from a separate "process" and session.
- **Verified on the real machine (2026-10-21):** `kiln hosts set demo` → `ping demo.test` →
  `kiln undo 1` left the hosts file byte-identical, with the same ACL ([I-42](issues.md#i-42)).

### P1-05 delivered (2026-10-21)

Design: [ADR 0010](adr/0010-local-certificate-authority.md).

- **`kiln-pki`** (rcgen with the `ring` backend):
  - Root: ECDSA P-256, `CA:TRUE pathlen:1`, **critical Name Constraints permitting only the dev
    TLD**, valid 3 years. The subject names the owner and date and starts with `Kiln Local
    Development CA`.
  - Intermediate: same constraints, `pathlen:0`, valid 30 days, for Caddy (P1-06).
  - `CaStore`: never overwrites a root. The root key is written **only** as a
    `KeyProtector` blob (DPAPI on Windows, Kiln-specific entropy) and decrypted in memory just
    long enough to sign an intermediate.
- **`kiln-sys::wincrypt`:** `dpapi_protect` / `dpapi_unprotect`; `CertStore` (current user)
  `contains` / `add` / `remove`. `add` **refuses any certificate whose subject isn't a Kiln
  root**. Test stores can be deleted; `Root` and `My` can't.
- **`kiln-platform::trust::TrustCaOp`** (`trust.ca.user`): reversible per-user trust. Undo
  removes the root only if Kiln added it.
- **CLI:** `kiln ca init [--tld]` (idempotent; re-issues the intermediate), `kiln ca info`,
  `kiln ca trust` (preview → confirm → the Windows dialog → journaled, so `kiln undo <n>`
  removes it).
- **Tests:** 13 new (95 total).
  - The chain is verified independently with **rustls-webpki**: `blog.test` and
    `api.blog.test` are accepted; `example.com`, `test.example.com` and `bank.test.com` are
    rejected.
  - Critical name constraints and basic constraints are checked; thumbprints are stable;
    `Debug` never prints the key.
  - The store never overwrites a root, holds no plaintext key on disk, a reloaded store
    issues a working intermediate, and a DPAPI blob is useless without DPAPI.
  - DPAPI round-trips and rejects tampering or wrong entropy.
  - Trust round-trips through the journal, a pre-existing cert is left alone, and a foreign
    root is refused.
  - All store tests use private stores, deleted afterwards (0 left behind).
- **Firefox/NSS:** planned in ADR 0010 §10–12. Windows uses Firefox's enterprise-roots setting
  via a journaled `user.js` change, and Linux uses `certutil` NSS imports. Implemented with
  `kiln doctor` and P1-04.
- **Manual check done 2026-10-21:** the real `CurrentUser\Root` dialog flow ([I-43](issues.md#i-43)).
  It surfaced [I-44](issues.md#i-44) (renames failing in the user profile), fixed with
  `kiln_sys::rename_replace`.

<a id="p1-06"></a>
### P1-06 delivered (2026-10-21)

Design: [ADR 0011](adr/0011-caddy-integration.md). **Sites are plain HTTP by default; HTTPS
is turned on per site.**

- **New crate `kiln-web`:**
  - `config`: Caddy JSON from typed structs.
    - The HTTP server always runs. The HTTPS server exists only when a site is secure.
    - A secure site gets a `308` redirect on HTTP and a certificate from Kiln's intermediate
      (`internal` issuer, `install_trust: false`). The root key is never given to Caddy.
    - Every listener is loopback, every server ends in a 404 catch-all, and both automatic
      HTTPS and the admin endpoint are off.
  - `release`: Caddy 2.11.7 archives pinned by SHA-512 (Windows x64/arm64). The binary is
    extracted as `kiln-caddy.exe` into `%LOCALAPPDATA%\Kiln\bin`.
  - `process`: background start (validate first, no console window, its own process group),
    readiness check, and a PID file with the executable path.
    - Stop and status open the process and compare its image path, so a reused PID is
      never killed.
    - A port in use (Herd on 80/443) is reported, with `--http-port` / `--https-port` suggested.
- **`kiln-state`:** migration v2, a `sites` table (`secure` defaults to 0).
  `default_local_dir()` points at `%LOCALAPPDATA%\Kiln`.
- **`kiln-sys::win::Process`:** open by PID, image path, is running, terminate, wait.
- **CLI:**
  - Sites: `kiln link [name] [--path] [--secure]`, `kiln unlink`, `kiln secure` /
    `kiln unsecure`, `kiln sites`.
  - Web server: `kiln web install --archive`, `kiln web start [--http-port] [--https-port]`,
    `kiln web stop`, `kiln web restart`, `kiln web status`, `kiln web config`.
  - DNS: `kiln hosts sync`.
  - Site changes restart a running server.
  - Making a site secure re-issues the intermediate if it has fewer than 10 days left, and
    warns if the root isn't trusted.
- **Tests:** 24 new, 119 total.
  - Config invariants, the installer (pinned / unpinned / missing executable), PID-file safety,
    process handles and site storage.
  - **A real-Caddy end-to-end test** (`KILN_TEST_CADDY=<caddy.exe> cargo test -p kiln-web
    --test caddy`):
    - HTTP returns 200, an unknown host returns 404, and the secure site redirects (308).
    - HTTPS verifies against Kiln's root with rustls. A plain site has no certificate.
    - With no secure sites, the HTTPS port isn't bound, and stopping releases the ports.
    - It passes locally against Caddy 2.11.7. CI runs it on Windows and Linux since 2026-10-26, against the Caddy `kiln web install` downloads.
- **Manual run from the agent session:** install, link `hello` (HTTP) and `shop` (`--secure`),
  then start.
  - With default ports, start refused: `127.0.0.1:80 is already in use … Herd?`.
  - On 8080/8443: HTTP returned 200, `shop.test` redirected (308) to
    `https://shop.test:8443/some/page`, unknown hosts got 404, and all four listeners were on
    loopback.
  - HTTPS failed there only because Caddy can't write its certificate storage inside the
    Claude app's MSIX container ([I-45](issues.md#i-45)).

**Browser check (passed 2026-10-21, run by the user in Chrome: all three URLs as expected, HTTPS with no warning; hosts and trust undone afterwards)** to run from a normal terminal (Windows Terminal or PowerShell from the Start
menu, not from the Claude app; state created inside the app isn't visible there):

```powershell
cd D:\Code\Rea\laravel-herd\kiln
.\target\debug\kiln.exe web install --archive spikes\web-server\.cache\dl\caddy_2.11.7_windows_amd64.zip
.\target\debug\kiln.exe ca init
.\target\debug\kiln.exe ca trust            # Windows dialog: Yes
.\target\debug\kiln.exe link hello --path D:\Code\Rea\laravel-herd\demo-sites\hello
.\target\debug\kiln.exe link shop  --path D:\Code\Rea\laravel-herd\demo-sites\shop --secure
.\target\debug\kiln.exe hosts sync          # UAC prompt: Yes
.\target\debug\kiln.exe web start --http-port 8080 --https-port 8443
# Browser: http://hello.test:8080/ (plain) and https://shop.test:8443/ (padlock, no warning)
.\target\debug\kiln.exe web stop
.\target\debug\kiln.exe undo <n>            # the hosts and trust operation numbers printed above
```

<a id="p1-07"></a>
### P1-07 delivered (2026-10-21)

Design: [ADR 0012](adr/0012-caddy-admin-channel.md). Resolves [I-20](issues.md#i-20).

- **Spike:** Caddy's admin endpoint works on a Unix socket on Windows.
  - No TCP admin port is opened, `POST /load` reloads live, and `POST /stop` shuts down
    cleanly and removes the socket.
  - Paths must stay under 108 bytes.
  - On Windows the first admin request after each load gets an EOF ([I-46](issues.md#i-46)).
- **Config:** `admin.listen = unix/<local data>/caddy/admin.sock` (was: admin disabled).
  Socket paths over 107 bytes are refused.
- **`kiln-sys::win::connect_unix`:** `AF_UNIX` connect over Winsock, returned as a std socket
  stream. Path bytes are UTF-8, as in Go. Tested against a test-only `AF_UNIX` listener.
- **`kiln-web::admin::AdminClient`:** minimal HTTP/1.1 over the socket (length-delimited,
  chunked, or read to end of stream). Retries until a response arrives (I-46). `load`, `stop`,
  `config`.
- **`WebServer`:**
  - `reload`: refuses up front if a newly needed port is taken. Caddy validates the config
    atomically and keeps the old one on error. The config file is updated only on success.
  - `stop`: graceful through the admin API first, with the verified terminate as a fallback.
  - The run directory is private (inherits the profile ACL on Windows, `0700` on Unix).
  - A leftover socket no longer blocks or hides start-up errors, which now include the errors
    Caddy logged during that start.
- **CLI:** `link`, `unlink`, `secure` and `unsecure` reload instead of restarting. New
  `kiln web reload`. `restart` stays for port changes.
- **Tests:** 9 new, 128 total. The real-Caddy end-to-end test now covers:
  - start HTTP-only, then reload HTTPS on (same PID, certificate issued) and off (HTTPS
    listener released);
  - 9 reloads under continuous load (the server never goes down; at most one empty close per
    reload, [I-47](issues.md#i-47));
  - a reload refused for a taken port while the old config keeps serving;
  - a graceful stop (socket removed, ports released).
- **Honest numbers ([I-47](issues.md#i-47)):** under a saturating load (about 1,400 new
  connections/s), a reload drops one brand-new connection per 3–7 reloads. A restart refuses
  every connection for about 540 ms.
- **Not checkable from the agent session:** the Claude app's container breaks `AF_UNIX` in
  AppData ([I-45](issues.md#i-45)), so `kiln web start` fails there with Caddy's real error,
  which is now shown.

**Live-reload check (passed 2026-10-21, run by the user: `unsecure` and `secure` both reloaded with the server PID unchanged (21656); `admin.sock` present as a socket reparse point; nothing on port 2019; graceful stop; hosts and trust undone)** to run from a normal terminal (your sites, CA and Caddy from P1-06 are
still there; trust and the hosts entries were undone):

```powershell
cd D:\Code\Rea\laravel-herd\kiln
.\target\debug\kiln.exe hosts sync          # UAC prompt: Yes
.\target\debug\kiln.exe ca trust            # Windows dialog: Yes
.\target\debug\kiln.exe web start --http-port 8080 --https-port 8443
.\target\debug\kiln.exe web status          # note the PID
.\target\debug\kiln.exe unsecure shop       # "Web server reloaded"; http://shop.test:8080/ now loads over HTTP
.\target\debug\kiln.exe secure shop         # reloaded; http://shop.test:8080/ jumps to https://shop.test:8443/ (padlock)
.\target\debug\kiln.exe web status          # same PID: no restart
dir $env:LOCALAPPDATA\Kiln\caddy            # admin.sock is there
netstat -ano | findstr :2019                # prints nothing: no TCP admin port
.\target\debug\kiln.exe web stop            # admin.sock is gone afterwards
.\target\debug\kiln.exe undo <n>            # the hosts, then the trust operation numbers printed above
```

<a id="p1-08"></a>
### P1-08 delivered (2026-10-21)

Design: [ADR 0013](adr/0013-downloads-and-php-runtimes.md).

- **New crate `kiln-fetch`:** verified downloads.
  - The expected SHA-256/SHA-512 is known before the first byte. The body is hashed while it
    streams to `.partial`, and only a matching file is moved into
    `%LOCALAPPDATA%\Kiln\downloads`.
  - HTTPS only, redirects included. Server certificates are checked against the Windows
    certificate store (`rustls-platform-verifier`), and proxies come from the environment.
  - The cache is reused only after re-hashing. There is a 512 MB cap and a 1 h body timeout
    ([I-48](issues.md#i-48)).
  - Client: `ureq` 3 with rustls and ring, so no OpenSSL.
- **New crate `kiln-php`:**
  - `index`: parses `releases.json` from `downloads.php.net/~windows/releases/` (where
    windows.php.net redirects). Per version it picks the x64 NTS build (`nts-vs16/17-x64`).
    File names must be plain, and SHA-256s are validated.
  - `resolve`: `8.4` → the latest patch. An exact older patch is refused, because it can't be
    verified (archives have no checksums).
  - `install`: verified download; extraction that refuses `..`/absolute paths and symlinks,
    with a 1 GB cap; `php.ini` from `php.ini-development` plus a Kiln section; `php -v` must
    report the version with no extension warnings.
    - A missing Visual C++ runtime is explained, with Microsoft's link, and not installed.
    - The folder carries an incomplete-marker until the check passes ([I-49](issues.md#i-49)).
- **`kiln-state`:** migration v3, a `php_versions` table (version, folder, archive, SHA-256).
- **CLI:** `kiln php available`, `kiln php install <8.4|8.4.27>`, `kiln php list`,
  `kiln php remove <version>` (only deletes inside Kiln's PHP folder). `kiln web install` now
  downloads the pinned Caddy itself; `--archive` stays for offline use.
- **`deny.toml`:** licences are judged for the platforms Kiln ships for. A wasm-only CDLA crate
  in `rustls-platform-verifier`'s graph is never built into Kiln.
- **Tests:** 20 new, 148 total.
  - The downloader against a local server: cache reuse offline, mismatch discarded, tampered
    cache refetched, SHA-512, redirect, 404, size limit, HTTP refused.
  - Index parsing and resolution, including an index pointing outside its folder.
  - `php.ini` rendering, extraction escape refused, interrupted install redone, a failed check
    leaving nothing behind, `php -v` parsing, and PHP state rows.
- **Real run (agent session, 2026-10-21):**
  - `kiln php available` listed 7.4.33 to 8.5.12 from the live index.
  - `kiln php install 8.4.26` was refused, pointing to 8.4.27.
  - `kiln php install 8.4` downloaded 34 MB and verified SHA-256 `93bd8a81…a41bf5236`. The
    first try hit I-48 and then I-49; both are fixed. PHP 8.4.27 installed, with
    `curl, fileinfo, gd, intl, mbstring, exif, openssl, pdo_mysql, pdo_pgsql, pdo_sqlite,
    sqlite3, sodium, zip` enabled and loading cleanly. PDO SQLite and OpenSSL work.
  - Install again was a no-op, remove deleted it, and a reinstall worked offline from the
    cache.
  - `kiln web install` downloaded Caddy 2.11.7 from GitHub through its CDN redirect and
    accepted it on the pinned SHA-512.

<a id="p1-09"></a>
### P1-09 delivered (2026-10-22)

Design: [ADR 0014](adr/0014-php-cgi-supervisor.md). Linked sites now run PHP.

- **New crate and binary `kiln-supervisor`** (next to `kiln.exe`, so rebuilding `kiln` isn't
  blocked by a running server):
  - `pools.json` is the desired state, re-read when it changes.
  - Worker *i* of *N* recycles after `500 + i·500/N` requests (staggered, I-14).
  - Exited workers restart on the same port.
  - Only a non-zero exit is a failure ([I-51](issues.md#i-51)), and a quick failure backs off
    0.25 s → 5 s.
  - Every worker sits in a **kill-on-close job**, so workers can't outlive the supervisor and
    nothing is ever killed by image name (Herd's php-cgi is safe).
  - Removing `pools.json` stops it gracefully.
- **`kiln-sys`:** `win::KillOnCloseJob`, and `background` (PID files that verify the
  executable, background spawn, verified terminate), now shared by Caddy and the supervisor.
- **`kiln-web`:** with a pool, every site gets Caddy's `php_fastcgi` route as typed JSON
  (checked against `caddy adapt`):
  - directory redirect, `index.php` front controller, `*.php` → FastCGI, static files direct;
  - `least_conn`, retries bounded by time (2 s / 50 ms), no passive health checks (I-14, I-15).
  - Without PHP, sites stay static.
- **CLI:**
  - `kiln web start` starts the workers first, then Caddy. `stop` stops Caddy, then the
    supervisor. `status` shows the PHP pool.
  - `kiln php default <version>` and `kiln php workers <n>` switch a running server live
    (both pools side by side, Caddy reload, 5 s drain, retire old).
  - `kiln php remove` refuses the version that's serving sites.
- **Tests:** 19 new, 167 total. The real end-to-end test (`KILN_TEST_CADDY` +
  `KILN_TEST_PHP`) uses a real supervisor, real php-cgi 8.4.27 and real Caddy:
  - PHP, front controller, directory redirect, `.php` files and static files;
  - **400 requests while workers recycle every 10–16 requests: 0 failures, 25–34 different
    php-cgi processes**, in all 12 runs;
  - a live pool switch under load costs at most one request at the Caddy reload
    ([I-50](issues.md#i-50));
  - stopping the supervisor leaves no worker running.
- **Found and fixed on the way:**
  - healthy workers held back as "crashes" ([I-51](issues.md#i-51));
  - perl edits using `|` delimiters mangled two files. Caught by the compiler, rewritten, and
    such edits are no longer used.
- **Checked by the user from a normal terminal (2026-10-22):** see the P1-10 log row.

**Check to run from a normal terminal** (the demo site
`D:\Code\Rea\laravel-herd\demo-sites\phpdemo` is ready):

```powershell
cd D:\Code\Rea\laravel-herd\kiln
.\target\debug\kiln.exe php install 8.4      # ~34 MB from windows.php.net, SHA-256 verified
.\target\debug\kiln.exe link phpdemo --path D:\Code\Rea\laravel-herd\demo-sites\phpdemo
.\target\debug\kiln.exe hosts sync           # UAC prompt: Yes; note the operation number
.\target\debug\kiln.exe web start --http-port 8080 --https-port 8443
# Browser: http://phpdemo.test:8080/ and http://phpdemo.test:8080/any/path
#          (PHP version, the path, and the php-cgi PID; reload: the PID changes as workers take turns)
.\target\debug\kiln.exe web status           # Caddy + "PHP 8.4.27: 4 php-cgi workers on …"
Get-Process php-cgi | Select-Object Id, Path # 4 workers, all under %LOCALAPPDATA%\Kiln\php
.\target\debug\kiln.exe web stop             # stops Caddy, then the supervisor and all 4 workers
Get-Process php-cgi -ErrorAction SilentlyContinue | Where-Object Path -like "*\Kiln\php\*"   # nothing
.\target\debug\kiln.exe undo <n>             # the hosts operation number
```

<a id="p1-10"></a>
### P1-10 delivered (2026-10-22)

Design: [ADR 0015](adr/0015-parked-folders-and-drivers.md).

- **New crate `kiln-sites`:**
  - `driver::detect` picks the document root from a project's documented layout:
    Laravel/Symfony → `public/`; Drupal/Craft/Bedrock → `web/`; WordPress, plain PHP and
    static sites → the folder itself. `public/index.php` and `web/index.php` fall back to
    generic PHP.
  - `resolve` merges links with parked folders. A link wins; the folder parked first wins.
    Hidden and invalid names are skipped and reported.
- **Valet's drivers were considered and not used.** Kiln only needs the document root, and its
  Caddy route already does the rest. No Valet code is included, and
  `THIRD_PARTY_NOTICES.md` says so.
- **`kiln-state`:** migration v4, a `parked` table.
- **`kiln-web`:** `SiteSpec.php`. Static sites get the plain file server even when a PHP pool
  runs.
- **CLI:**
  - `kiln park [folder]` / `kiln unpark [folder]`.
  - `kiln sites` shows URL, driver, link/parked and document root, plus skipped folders.
  - `kiln link` reports the detected driver.
  - `kiln secure` on a parked site pins it as a link; `unlink` returns it to parked.
  - `kiln hosts sync` covers parked sites and reloads a running server.
- **Tests:** 10 new, 177 total.
  - Every driver rule, including "a folder named `artisan` doesn't count".
  - Parking precedence, pinning, unreadable folders, and parked rows in the database.
  - In the real Caddy + PHP test, a parked Laravel-shaped project is served from `public/`
    with its front controller. `/.env`, `/../.env`, `/%2e%2e/.env` and `/artisan` never reveal
    the project's secrets.
- **Smoke run in the agent session:** parking `demo-sites` found `larademo` (laravel → `public`)
  and `phpdemo` (php). The existing `hello`/`shop` links took precedence over their parked
  folders. Securing `larademo` pinned it, and unlinking returned it to parked.
- **CI:** macOS now runs nightly (03:17 UTC) and on manual dispatch. Windows and Linux run on
  every push (`c37bf8a`).

**Check to run from a normal terminal** (`demo-sites` now also holds `larademo`, a minimal
Laravel-shaped project):

```powershell
cd D:\Code\Rea\laravel-herd\kiln
.\target\debug\kiln.exe park D:\Code\Rea\laravel-herd\demo-sites   # lists each subfolder and its driver
.\target\debug\kiln.exe sites                # larademo: laravel, serving ...\larademo\public
.\target\debug\kiln.exe hosts sync           # UAC prompt: Yes; note the operation number
.\target\debug\kiln.exe web start --http-port 8080 --https-port 8443
# Browser: http://larademo.test:8080/any/path   ("Laravel-style front controller: /any/path")
#          http://larademo.test:8080/../artisan (must not show the artisan file)
#          http://phpdemo.test:8080/            (the P1-09 PHP page)
.\target\debug\kiln.exe web stop
.\target\debug\kiln.exe unpark D:\Code\Rea\laravel-herd\demo-sites
.\target\debug\kiln.exe undo <n>             # the hosts operation number
```

<a id="p1-11"></a>
### P1-11 delivered (2026-10-22)

Design: [ADR 0016](adr/0016-per-site-php-and-shims.md).

- **Per-site PHP:** `kiln isolate <version> [site]` / `kiln unisolate [site]`. The site defaults
  to the one containing the current folder.
  - Pins are stored per host (`isolations`, migration v5), so they work for links and parked
    sites alike.
  - A minor pin (`8.3`) follows the newest installed 8.3.x.
  - A removed version falls back to the default, with a warning.
- **One pool per version in use.** `WebConfig.php_pools` (id → upstreams) and
  `SiteSpec.php_pool` route each site to its own version's workers.
  - Changing pins, the default version or the worker count on a running server reuses pools
    that are still needed (same ports, untouched sites). Only new pools start, and unused ones
    retire after the grace period.
  - `kiln sites` shows each site's PHP, marking pins and fallbacks.
- **New crate `kiln-runtime`:** the single "which PHP" logic (default, pins, folder → site),
  shared by the CLI, the pool planner and the shim.
- **Shims:** the `kiln-shim` binary, installed as `php.exe` and `composer.exe`.
  - It runs the folder's PHP with the same arguments and console, and passes the exit code
    back.
  - It survives Ctrl+C itself without stopping PHP from handling it.
  - `kiln which [folder]` explains the choice.
- **Composer:** `kiln composer install` downloads the current stable `composer.phar`
  (version from getcomposer.org, SHA-256 from its checksum file).
- **PATH:** `kiln shims install` copies the shims and puts their folder first on the **user**
  `PATH` as a journaled operation (`env.user_path.prepend`).
  - The preview shows which `php`/`composer` new terminals get now and after.
  - `kiln undo` removes only Kiln's entry, keeping later edits.
  - The registry type is kept, and Windows is notified.
- **`kiln-sys`:** current-user registry strings (`REG_SZ`/`REG_EXPAND_SZ`, unexpanded),
  `WM_SETTINGCHANGE` broadcast, and `survive_ctrl_c`.
- **Tests:** 15 new, 192 total. Real checks with PHP 8.4.27 + 8.3.36 + Composer 2.10.3:
  - The real `kiln-shim` as `php.exe` in a throwaway Kiln state reports 8.3.36 inside the
    pinned site and 8.4.27 elsewhere. Exit codes and `a b "c" ^%PATH%! & | < >` pass through
    unchanged. `composer --version` runs on the site's 8.3.36.
  - One Caddy serves `modern.test` from PHP 8.4.27 and `legacy.test` from 8.3.36.
  - The PATH operation is tested in memory: undo keeps later edits, an existing entry isn't
    duplicated, an empty PATH works. Registry access is tested in a private throwaway key,
    never your real `PATH`.
- Installed in the agent session for testing: PHP 8.3.36 and Composer 2.10.3, both verified.

**Check to run from a normal terminal** (changes your user PATH, with your confirmation and
undoable):

```powershell
cd D:\Code\Rea\laravel-herd\kiln
.\target\debug\kiln.exe php install 8.3
.\target\debug\kiln.exe composer install
.\target\debug\kiln.exe park D:\Code\Rea\laravel-herd\demo-sites
.\target\debug\kiln.exe isolate 8.3 larademo
.\target\debug\kiln.exe sites                 # larademo: 8.3.36 (pinned); phpdemo: 8.4.27
.\target\debug\kiln.exe hosts sync            # UAC: Yes; note the number
.\target\debug\kiln.exe web start --http-port 8080 --https-port 8443   # two PHP pools listed
# Browser: http://phpdemo.test:8080/ → PHP 8.4.27 ; http://larademo.test:8080/x → "(PHP 8.3.36)"
.\target\debug\kiln.exe shims install         # shows today's `php` (e.g. Herd's) vs Kiln's; y to apply; note the number
# NEW terminal:
#   cd D:\Code\Rea\laravel-herd\demo-sites\larademo ; php -v      → 8.3.36
#   cd ..\phpdemo ; php -v                                       → 8.4.27
#   composer --version                                           → Composer 2.10.3 … PHP 8.4.27
.\target\debug\kiln.exe web stop
.\target\debug\kiln.exe undo <shims number>   # PATH back as it was (your own later edits kept)
.\target\debug\kiln.exe unisolate larademo ; .\target\debug\kiln.exe unpark D:\Code\Rea\laravel-herd\demo-sites
.\target\debug\kiln.exe undo <hosts number>
```

<a id="p1-12"></a>
### P1-12 delivered (2026-10-22)

Design: [ADR 0017](adr/0017-kiln-doctor.md).

- **`kiln doctor`** checks state, environment, ports, web server, PHP, sites, DNS,
  certificates and shims. It **changes nothing**: each finding says what to run.
  - It opens the database without migrating it.
  - `--json` prints the same findings for scripts and the later GUI.
  - The exit code is 1 if anything failed.
- **New crate `kiln-doctor`:** the rules are pure functions from observed facts to findings,
  unit-tested with made-up facts. The CLI gathers the facts.
- **`kiln-sys`:**
  - `tcp_listeners()` (IPv4/IPv6 listener table with owning PIDs), so a taken port names its
    program and path, e.g. Herd's nginx;
  - `process_parents()` (ToolHelp snapshot);
  - `Process::open_for_query` (works on packaged apps that refuse terminate rights).
- **What it catches:**
  - operations left half-done (→ `kiln undo <n>`);
  - **running inside a packaged app's container (I-45)**;
  - ports held by other programs;
  - Caddy not installed or not running, or its admin socket silent;
  - incomplete PHP builds, pins without their version, the supervisor down or workers not
    listening, recent `php-errors.log` lines;
  - skipped folders;
  - sites missing from the hosts file, not resolving, or resolving elsewhere, and stale hosts
    entries;
  - an untrusted CA, the intermediate expiring, the **Schannel revocation note (I-12)**, and
    Firefox;
  - shims installed but not first on `PATH`.
- **Found while building it:** Windows reports a packaged app's real path (`E:\WindowsApps\…`
  on this machine, where apps are installed to E:), not `C:\Program Files\WindowsApps\…`. The
  first version missed the container for that reason. The fix and a test with the real paths
  are in.
- **Tests:** 11 new, 203 total. Run in the agent session, it flags the container, lists the
  ports as free, PHP 8.3.36 and 8.4.27, sites missing from the hosts file and the untrusted
  CA, and says shims aren't first on `PATH`.

**Check from a normal terminal:**

```powershell
cd D:\Code\Rea\laravel-herd\kiln
.\target\debug\kiln.exe doctor            # Environment: "normal terminal"; your real sites, PHP, shims state
.\target\debug\kiln.exe web start
.\target\debug\kiln.exe doctor            # Ports: "Kiln's web server (PID …)"; PHP pools listening
.\target\debug\kiln.exe doctor --json     # the same, as JSON
.\target\debug\kiln.exe web stop
```

<a id="p1-13"></a>
### P1-13 delivered (2026-10-22)

Design: [ADR 0018](adr/0018-history-undo-uninstall.md).

- **`kiln history [--all]`:** what Kiln changed, newest first, with time, state and a plain
  description, e.g. `hosts file: blog.test, shop.test`, `trusted for your account: CN=Kiln…`,
  `C:\…\shims first on your user PATH`. By default it shows only changes still in effect or
  needing attention.
- **`kiln undo [n]`:** without a number it undoes the newest change still in effect. It
  describes the change before asking, and refuses one that's already undone, giving its state.
- **`kiln uninstall [--dry-run] [--keep-files] [--yes]`** (and `kiln plan uninstall`) always
  prints the full plan first:
  - what it stops;
  - every change it undoes, newest first;
  - stuck changes that need attention;
  - Kiln's two folders with their sizes;
  - what is never touched (projects, Herd and other tools, the kiln programs).

  The order is stop → undo (`revert_all`) → delete, with the state folder last.
  - If an undo fails, it stops and deletes nothing, so it can be re-run.
  - The state folder is kept while anything is still in effect or stuck.
  - It deletes only folders named `Kiln` under a parent, never one holding a linked or parked
    project, and doesn't follow junctions.
- **`kiln-platform::describe`:** one-line descriptions from journal parameters.
  **`kiln-state`:** `operation_times()`.
- **Tests:** 9 new, 212 total. A sandboxed run of the real `kiln` binary (own APPDATA /
  LOCALAPPDATA) checks that:
  - the dry run deletes nothing;
  - `uninstall --yes` removes both Kiln folders while the parked project survives;
  - **a junction inside Kiln's folder pointing elsewhere is removed without deleting what it
    points to**;
  - a Kiln folder holding a project is kept, even when APPDATA is spelled with 8.3 short names
    ([I-52](issues.md#i-52): a real bug the first CI run caught, fixed by comparing canonical
    paths);
  - `--keep-files` keeps everything.

  Real journal undos in order are covered by the engine's `revert_all` tests. In the sandbox
  they would touch the real hosts file, trust store or PATH.

**Check from a normal terminal** (the last, optional part really uninstalls):

```powershell
cd D:\Code\Rea\laravel-herd\kiln
.\target\debug\kiln.exe hosts sync           # UAC: Yes (gives history something to show)
.\target\debug\kiln.exe history              # "#n … in effect  hosts file: …"
.\target\debug\kiln.exe uninstall --dry-run  # stop / undo #n / delete both Kiln folders (sizes) / never touched
.\target\debug\kiln.exe undo                 # no number: undoes that newest hosts change (UAC: Yes)
.\target\debug\kiln.exe history --all        # now shows it as "undone"
# Optional, real: removes Kiln completely (PHP builds and downloads too; `kiln php install` brings them back)
# .\target\debug\kiln.exe uninstall
```

<a id="p1-14"></a>
### P1-14 delivered (2026-10-22)

Design: [ADR 0019](adr/0019-coexistence.md). Surveyed first, read-only, on the dev machine:
Herd's `nginx.exe` holds 127.0.0.1:80 and :443 (as 12 processes sharing the sockets), Herd's
block in the hosts file lists 44 `.test` names, and `php` on PATH is Herd's `php.bat`.

- **New crate `kiln-coexist`** (read-only):
  - installed tools from their well-known folders: Herd, XAMPP, Laragon, WampServer;
  - which tool a program belongs to, from the folders in its path;
  - a port holder described for people: `Laravel Herd (nginx.exe)`,
    `Apache httpd (C:\Apache24\bin\httpd.exe)`, `the Windows HTTP service (IIS / http.sys)`;
  - names other programs claim in the hosts file, outside Kiln's block, credited to Herd
    when inside Herd's marked block;
  - the port lists and first-free picking.
- **`kiln web start` picks free ports.** Without `--http-port` / `--https-port` it uses 80,
  else 8080, 8000, 8081, 8888 (HTTPS: 443, else 8443, 4443, 9443), and says why:
  `HTTP port 80 is used by Laravel Herd (nginx.exe); Kiln uses 8080.`
  - The pick is saved with a marker, so URLs stay the same and the next start keeps it while
    it is free ([I-53](issues.md#i-53): a real bug a unit test caught).
  - A port the user chose is never moved. If it's busy, the start is refused with the owner,
    a free suggestion and `--auto-ports`; nothing is saved. Ports saved before this task
    count as chosen.
  - `kiln web start --auto-ports` hands both ports back to Kiln.
- **`kiln link` / `kiln park`** print a note when a site name is also another tool's, with
  the Kiln URL that opens Kiln's site.
- **`kiln doctor`** has an **Other tools** area: installed tools, who listens on the web ports
  (one line per program), shared site names (the only warning), `php` on PATH when it is
  another tool's, and Herd's `nginx.exe` killing ([I-11](issues.md#i-11)) explained. It is
  shown even before Kiln has been used. The **Ports** area names the tool too, and a port
  Kiln picks itself is only info, since the next start moves it.
- **Tests:** 10 new, 222 total. Unit tests use a real held port for the picking rules.
  Checked here against the running Herd: `kiln doctor` and a sandboxed `kiln web start`
  reported Herd on 80/443 and chose 8080/8443.

**Check from a normal terminal** (Herd running; Kiln has no state yet after the P1-13
uninstall):

```powershell
cd D:\Code\Rea\laravel-herd\kiln
.\target\debug\kiln.exe doctor                    # "Other tools": Herd installed, its nginx on :80/:443, php is Herd's
.\target\debug\kiln.exe web install               # downloads Caddy again (SHA-512 verified)
.\target\debug\kiln.exe link phpdemo --path D:\Code\Rea\laravel-herd\demo-sites\phpdemo
.\target\debug\kiln.exe link herd-studio --path D:\Code\Rea\laravel-herd\demo-sites\phpdemo   # Note: also Herd's name
.\target\debug\kiln.exe web start                 # "HTTP port 80 is used by Laravel Herd (nginx.exe); Kiln uses 8080."
.\target\debug\kiln.exe doctor                    # Ports: Kiln's server; Other tools: herd-studio.test warning
.\target\debug\kiln.exe web stop
.\target\debug\kiln.exe web start --http-port 80  # refused: names Herd, suggests 8080 or --auto-ports
.\target\debug\kiln.exe web start                 # still 8080 (nothing was saved)
.\target\debug\kiln.exe web stop
.\target\debug\kiln.exe unlink herd-studio
```

<a id="p1-04a"></a>
### P1-04 part a delivered (2026-10-22)

Design: [ADR 0020](adr/0020-linux-dns-and-privilege.md). P1-04 is split into parts a–d;
this is part a. Reference system: the new **Ubuntu 24.04 Desktop** Hyper-V VM
(`tests/vm/ubuntu/new-vm.ps1`, see [dev-setup](dev-setup.md)).

- **DNS:** `.test` names go in Kiln's block in `/etc/hosts`, as on Windows. Ubuntu's
  nsswitch puts `files` first, and systemd-resolved answers from `/etc/hosts` too.
- **Privilege:** `pkexec kiln-helper --stdio`, once per action, with `sudo` if `pkexec` is
  missing.
  - The same authenticated protocol as on Windows, over the helper's stdin/stdout.
  - The session key is the first stdin line, never an argument (`/proc` is readable).
  - A dismissed dialog, or no way to ask (SSH), is "approval was declined; nothing was
    changed".
- **`/etc/hosts` writes** keep mode, owner and extended attributes (the SELinux label; new
  `kiln-sys::xattr`). A symlinked hosts file is refused. A mount point (containers, WSL) is
  written in place. An immutable file is explained, never unlocked.
- **`kiln hosts sync`, `kiln undo`, `kiln uninstall`** work on Linux.
- **Web server:** Caddy 2.11.7's Linux `.tar.gz` releases are pinned (SHA-512), and installs
  read `.tar.gz` (`tar` + `flate2`). A normal user can't bind ports below 1024, so automatic
  ports use 8080/8443 and say why.
- **`kiln doctor` on Linux:** the nsswitch order, who manages `resolv.conf`, and port owners
  from `/proc` ([I-55](issues.md#i-55)). `which` follows Unix `PATH` rules.
- **Tests:** 7 new, 230 total on Windows; 198 run in the VM (the rest are Windows-only),
  all passing. New: stdio sessions on real OS pipes (wrong key, malformed key line, a public
  TLD refused inside the helper), xattrs kept on ext4, symlink refusal, `.tar.gz` install,
  the `/proc/net/tcp{,6}` parser, nsswitch order.

**Checked over SSH in the VM:**
- the build and every test;
- the web server serving a site on 8080;
- a site added live (same Caddy PID, owner-only admin socket, nothing on :2019);
- the doctor's DNS lines;
- `hosts sync` over SSH failing safely, with `/etc/hosts` byte-identical (SHA-256) and the
  operation rolled back;
- with Python on 8080, `web start` naming it and moving to 8000.

**Checked by the user in the VM's own Terminal:** see the log entry for 2026-10-22.

<a id="p1-04b"></a>
### P1-04 part b delivered (2026-10-23)

Design: [ADR 0021](adr/0021-linux-ca-key-and-trust.md). Measured first in the Ubuntu VM, with
Kiln's root and an HTTPS site:
- the system store (`update-ca-certificates`) makes curl trust the site, but **not Chrome**;
- the user NSS database `~/.pki/nssdb` makes Chrome trust it, and removing the root
  untrusts it again;
- the Firefox snap keeps its own NSS database per profile.

- **Root key in the desktop keyring:** a Secret Service item
  (`org.freedesktop.secrets`, over `zbus` 6), with only a reference in
  `root.key.protected`.
  - No usable keyring (a server, or SSH to a desktop nobody is logged in to): a `0600` file
    as before, and `kiln ca init` / `kiln ca info` / `kiln doctor` say how the stored key is
    kept.
  - A locked keyring with a desktop shows the desktop's unlock dialog. Without a desktop,
    Kiln explains at once instead of waiting.
- **`kiln ca trust`** (no password) adds the root to every browser NSS database with
  `certutil`: `~/.pki/nssdb`, created as Chrome would if a Chromium browser is installed;
  the Chromium snap; Firefox deb, snap and Flatpak profiles.
  - One journaled `trust.ca.nss` operation per database. Undo removes only what Kiln added,
    and a database Kiln created goes again if nothing else moved in.
  - Without `certutil`, Kiln says what to install per distribution.
- **`kiln ca trust --system`** adds `trust.ca.system` through the helper (protocol v3:
  `TrustSystemCa` / `UntrustSystemCa`). The helper accepts only a CA with a Kiln subject
  whose **critical name constraints permit one non-public TLD**
  (`kiln_pki::kiln_root_tld`). It writes the certificate from the parsed DER into the
  distribution's anchor folder and runs its update tool, with a cleared environment.
  Supported: Debian/Ubuntu, Fedora/RHEL, Arch, openSUSE.
- **`kiln doctor`** (Linux) reports each browser database's trust, `certutil`, the system
  store, where the key is kept, and stale site certificates ([I-57](issues.md#i-57)).
- **`kiln uninstall`** also removes the keyring item, and its plan says so.
- **Fixed on the way:** [I-57](issues.md#i-57), site certificates from an old CA (found in
  the user's check). [I-58](issues.md#i-58), two dependency advisories.
- **Tests:** 13 new on Windows (243 total) and 15 in the VM (213 total), all passing. They
  cover:
  - the NSS operation against a fake `certutil` (undo, created databases, already trusted);
  - finding the databases;
  - the system operation (distribution detection, undo);
  - the helper's certificate check (impostors refused, no paths through the fingerprint);
  - the constrained-root check;
  - stale-certificate clearing;
  - the doctor rules.

  The real keyring test runs by hand in the VM.

**Checked over SSH in the VM:** `kiln ca trust` added the root to Chrome's database and the
Firefox snap profile (#4, #5, no password). Headless Chrome then loaded the site, and after
two `kiln undo`s it rejected it again (`ERR_CERT_AUTHORITY_INVALID`). The I-57 reproduction
and fix are described in the issue.

<a id="p1-04c"></a>
### P1-04 part c delivered (2026-10-23)

Design: [ADR 0022](adr/0022-linux-php-runtimes-and-fpm.md). Checked first:
- static-php-cli (`dl.static-php.dev`) builds run on any distribution, but **publish no
  checksums**;
- the `bulk` set lacks `pdo_sqlite` and `pdo_pgsql` (checked with `php -m`), so Kiln pins the
  `common` set;
- the distribution's PHP is verified by its package manager, but is one version per release.

- **`kiln php install 8.4`** (Linux): the static CLI and FPM builds of 8.2.32, 8.3.32,
  8.4.23 or 8.5.8 for x86-64.
  - Each SHA-256 is pinned in `kiln-php::linux`, recorded from two separate downloads (in
    the VM and on Windows) that agreed for all eight files. Every build ran before pinning
    (`php -v`, `php -m`, `php-fpm -t`).
  - Only the named binary is extracted from each archive, never links or nested paths.
  - `kiln php available` lists the pins and any distribution PHP found.
- **`kiln php install 8.3 --system`** links the distribution's `php8.3` and `php-fpm8.3` (or
  Fedora/Arch's unversioned ones) into `<data>/php/8.3.6-system/` with Kiln's `php.ini`. The
  distribution's extension files still load. `kiln php list` marks it, and removing it
  deletes only the links.
- **PHP-FPM pools:** `pools.json` gains `kind: fpm`.
  - One master per version on one loopback port, with Kiln's `php-fpm.conf`: dynamic,
    `kiln php workers` children, `pm.max_requests = 500`, `clear_env = no`, running as the
    user.
  - The supervisor runs it in the foreground and stops it with SIGTERM (killing it after
    5 s). With `PR_SET_PDEATHSIG` (new `kiln-sys::linux`), it can't outlive the supervisor.
- `pools.json` written before this still reads (`php_cgi` → `program`).
- `kiln web start` reports `PHP 8.4.23: PHP-FPM on 127.0.0.1:<port>`.
- **Tests:** 247 on Windows and 218 in the VM, all passing. New: archive extraction
  (only the top-level binary), finding distribution PHP (Debian and Fedora layouts), pin
  resolution and shape, the FPM config, FPM pool specs and the old `pools.json` format.

**Checked over SSH in the VM:**
- `kiln php install 8.4` downloaded and verified both builds. A linked PHP site was served by
  PHP-FPM from two children, with `pdo_sqlite` loaded.
- `kiln web stop` left no `php-fpm` processes (there were three). After `kill -9` of the
  supervisor, none were left either.
- `kiln php install 8.3`, then `kiln isolate 8.3 phpapp` on the running server: the 8.3 pool
  started beside 8.4, the site moved without a restart, and the 8.4 pool retired after the
  grace period. `unisolate` moved it back.
- With Ubuntu's `php8.3-fpm` installed: `kiln php install 8.3 --system` found 8.3.6. A site
  isolated to it reported PHP 8.3.6 with **intl** (from Ubuntu's packages) and Kiln's
  `php.ini`. Ubuntu's own `php8.3-fpm` service, running as root, kept running untouched.

<a id="p1-04d"></a>
### P1-04 part d delivered (2026-10-23): P1-04 complete

Design: [ADR 0023](adr/0023-linux-shims-and-path.md). Linux has no user `PATH` value: it comes
from shell startup files (`~/.profile` for the desktop and login shells, `~/.bashrc` for
terminals).

- **Shims:** `kiln shims install` copies `kiln-shim` as `php` and `composer` into
  `~/.local/share/kiln/bin/shims`. They are real copies, not links: `/proc/self/exe` resolves
  links. The shim now takes its role from `argv[0]` first. The shim path constants use `/` on
  Linux.
- **`PATH`:** Kiln writes `~/.local/share/kiln/env` (and `env.fish`), which put the shims
  first on `PATH` once.
  - A journaled `env.shell_profile` operation per file adds a marked block sourcing it at the
    end of `~/.profile` (created if missing), `~/.bashrc` and `~/.zshrc` if present, and
    `~/.config/fish/conf.d/kiln.fish` if fish is installed.
  - The block is edited as bytes like the hosts block: other bytes, line endings and mode are
    kept, ambiguous markers are refused, and a file Kiln created is removed on undo.
- `kiln composer install` and `kiln which` work on Linux.
- **Tests:** 251 on Windows and 222 in the VM, all passing. New: block round trips (LF,
  CRLF, no final newline, empty), refused markers, the operation keeping user edits and file
  mode, created files removed, an older block restored, and the new journal description.

**Checked over SSH in the VM** (shims need no password):
- `kiln shims install` showed `php` moving from `/usr/bin/php` to Kiln's shim, and wrote
  blocks to `~/.profile` and `~/.bashrc` (#5, #6).
- In a new terminal, `php` in the project pinned to 8.3 ran 8.3.32, and elsewhere the default
  8.4.23. `composer --version` worked, and `exit(7)` came through as 7.
- A login shell found the shim too. A shell reading both files had the shims folder on
  `PATH` once.
- `kiln doctor` in a new terminal: "`php` on this terminal's PATH is Kiln's shim".
- Two `kiln undo`s left `~/.profile` and `~/.bashrc` **byte-identical** to before (SHA-256),
  and `php` was Ubuntu's again.

### P1-15 delivered (2026-10-26)

[ADR 0024](adr/0024-integration-test-vms.md). Each scenario follows the same steps:

1. Snapshot everything Kiln may touch.
2. Run a full Kiln session.
3. Run `kiln uninstall --yes`.
4. Snapshot again and compare.

Plain files are compared byte for byte. Trust stores and the keyring are compared by their
entries.

- **Ubuntu 24.04** (`tests/vm/ubuntu/run.sh`), passed 2026-10-23: **16 checks; 14 facts
  identical** after uninstall.
  - The session covers PHP 8.4, Caddy, the CA in the keyring, NSS and the system store,
    hosts, PHP-FPM sites over HTTP and HTTPS, and the shell-profile shims.
  - The polkit prompts are allowed by a test-VM-only rule.
- **Windows 11 with Laravel Herd running** (`tests/vm/windows/run.ps1`), passed 2026-10-26:
  **all 20 checks pass; 14 facts identical** after uninstall.
  - **Port:** Kiln moved off port 80, which Herd holds, and said so. HTTP and HTTPS sites
    answered at the URLs it printed, and the HTTPS site was trusted.
  - **Doctor:** `kiln doctor` named Herd.
  - **Shims:** the `php` shim worked in a new terminal.
  - **Herd restart:** `herd restart` left Kiln's server running with the same PID
    ([I-11](issues.md#i-11)), and both tools' sites still answered.
  - **After uninstall:** Herd's site still answered, and its hosts block and settings were
    unchanged.
  - **Prompts:** UAC is set to not prompt (test VM only). Windows' two certificate dialogs
    (add and delete) are clicked by the host with the VM's mouse, at the Yes position the
    scenario reports.
- **Found by these runs:**
  - [I-59](issues.md#i-59): with a locked keyring, uninstall orphaned the CA key's item.
  - [I-60](issues.md#i-60): on Windows, reading `kiln web start`'s output waited forever,
    because the background server inherited `kiln`'s output pipe. Both are fixed.
- **Extended 2026-10-27 to Phase 1's full exit criteria** (plan.md). Both scenarios now
  also cover a new Laravel project made with Kiln's `composer` shim, WordPress, and a site
  pinned to PHP 8.3 next to 8.4. They passed: **Windows 29 checks, Ubuntu 28**, each with
  the machine as it was after uninstall.
  - [I-61](issues.md#i-61): windows.php.net's new `8.4.27-1` rebuild names had broken every
    `kiln php install`.
  - [I-62](issues.md#i-62): WordPress needs `mysqli`. It is now enabled on Windows. On Linux
    it led to Kiln's own static PHP builds ([ADR 0025](adr/0025-own-static-linux-php-builds.md),
    `sameedkun/kiln-php`).
  - Stall detection for downloads ([I-48](issues.md#i-48)) and the real-Caddy test in CI
    were added on the way.
- **VM build:** the Windows test VM now builds unattended ([I-36](issues.md#i-36) fixed).
- **How to run them:** in [dev-setup.md](dev-setup.md#integration-tests-in-vms-p1-15).
  They are manual, not CI.

<a id="phase-2"></a>
## Phase 2: developer tooling (done)

Tasks and exit criteria are in [plan.md](plan.md#phase-2-developer-tooling-windows--linux).
Planned 2026-10-27, with [ADR 0026](adr/0026-kilnd-daemon-and-local-api.md) for the daemon,
its local API and autostart.

| ID | Task | Status | Notes |
|---|---|---|---|
| P2-01 | `kilnd` daemon + versioned local API | **done** 2026-10-27 | [ADR 0026](adr/0026-kilnd-daemon-and-local-api.md); see below. Watchdog, API, `kiln daemon …`, change lock; VM-checked on Windows and Ubuntu |
| P2-02 | Per-user autostart (journaled) | **done** 2026-10-27 | ADR 0026 §6 (amended: XDG entry on Linux); see below. Checked across real reboots on Windows and Ubuntu |
| P2-03 | Automatic intermediate renewal | **done** 2026-10-28 | ADR 0026 §2 (amended: a brief restart, not a live reload); see below. VM-checked on Windows and Ubuntu |
| P2-04 | `kiln.toml` project config + `herd.yml` import | **done** 2026-10-28 | [ADR 0027](adr/0027-project-config-kiln-toml.md); see below. VM-checked on Windows and Ubuntu |
| P2-05 | Node runtimes and shims | **done** 2026-10-28 | [ADR 0028](adr/0028-node-runtimes-and-shims.md); see below. Signature-checked installs; VM-checked on Windows (next to Herd's Node) and Ubuntu |
| P2-06 | PHP patch updates with rollback | **done** 2026-10-29 | [ADR 0029](adr/0029-php-patch-updates-and-rollback.md); see below. A real update and rollback round-trip in both VMs |
| P2-07 | PHP extension toggles | **done** 2026-10-29 | [ADR 0030](adr/0030-php-extension-toggles.md); see below. Journaled one-line toggles, live and undoable; VM-checked on Windows and Ubuntu |
| P2-08 | `kiln new` (Laravel) | **done** 2026-10-30 | [ADR 0031](adr/0031-kiln-new-laravel-projects.md); see below. A Laravel app over HTTPS in one command; VM-checked on Windows and Ubuntu |
| P2-09 | Proxy sites | **done** 2026-10-30 | [ADR 0032](adr/0032-proxy-sites.md); see below. A dev server (Vite and others) at `<name>.test`, with HTTPS and live reload; VM-checked on Windows and Ubuntu |
| P2-10 | Configurable TLD | **done** 2026-10-30 | [ADR 0033](adr/0033-configurable-tld.md); see below. `kiln ca init --tld internal` and the rest of Kiln follows; VM-checked on Windows and Ubuntu |
| P2-11 | VM scenarios for Phase 2 | **done** 2026-10-31 | [ADR 0034](adr/0034-phase-2-vm-scenarios.md); see below. A real reboot inside each scenario, a timed renewal restart; fixed I-73. Exit criteria met on Windows (with Herd) and Ubuntu |

### P2-01 delivered (2026-10-27)

[ADR 0026](adr/0026-kilnd-daemon-and-local-api.md).

- **New crate `kiln-daemon`**, with the `kilnd` binary:
  - **Protocol:** JSON-RPC 2.0, one message per line, lines capped at 1 MiB.
  - **Socket:** a per-user Unix socket, `<local data>/kilnd.sock`.
  - **Server:** a blocking accept loop with one thread per connection.
  - **Client:** what `kiln daemon …` uses.
  - **Events:** `events.subscribe`, delivered as notifications on the same connection.
  - **Methods:** `kiln.hello` (API version 1), `daemon.status`, `daemon.shutdown`,
    `web.status`.
  - **One daemon per user:** `<state>/kilnd.lock`.
  - **Log:** `<local data>/logs/kilnd.log`, rotated at 5 MB with 3 old files kept. On
    Windows the daemon has no console window.
- **Watchdog:** every 15 s it reads the web server's and PHP supervisor's PID files.
  - It repairs only a program that exited without `kiln web stop` (a crash or a reboot): it
    runs `kiln web start`, or `kiln web restart` if only PHP exited.
  - It backs off between repairs (0 s up to 10 min) and resets after 10 healthy minutes.
  - Repairs are logged, counted in `daemon.status` and sent as `web.repaired` events.
- **`kiln daemon start | stop | status | call <method> [json]`.**
  - `stop` leaves the web server running.
  - `kiln uninstall` stops the daemon first.
- **Change lock:** every `kiln` command that can change state now takes `<state>/kiln.lock`.
  - A second command waits and says so; read-only commands don't take the lock.
  - This also closes an older gap where two `kiln` commands could change state at once.
- **`kiln-sys`:** an `AF_UNIX` listener for Windows. Neither the listener nor the
  connections it accepts can be inherited, so a program the daemon starts can't hold its
  socket open (as in I-60).
- **Tests:** 263 on Windows (new: protocol, repair rules, backoff, log rotation, and socket
  tests for calls, errors, a too-long line and events). Clippy and the tests also pass on
  Linux in the VM.
- **VM scenarios gained a `kilnd` section:**
  - start the daemon;
  - force-kill `kiln-caddy` and check the daemon brings it back with a new PID (18 s on
    Windows), with the sites answering again and the restart counted;
  - call the API;
  - check `daemon stop` leaves the web server running;
  - check `uninstall` stops a running daemon.

  **Windows passed 37 checks, Ubuntu 35**, each leaving the machine as it was.
- **On the way:** the WordPress checks now open setup step 1 directly. Step 0 fetches the
  language list from api.wordpress.org, and a slow answer ran past PHP's 30 s limit in the
  VM ("critical error").

### P2-02 delivered (2026-10-27)

[ADR 0026](adr/0026-kilnd-daemon-and-local-api.md) §6, amended.

- **`kiln daemon enable`:** a journaled `daemon.autostart` operation, which starts the
  daemon now too.
  - **Windows:** the `Kiln` value under `HKCU\…\CurrentVersion\Run`.
  - **Linux:** `~/.config/autostart/kiln-kilnd.desktop`.
  - **Undo:** `kiln daemon disable`, `kiln undo` and `kiln uninstall` restore exactly what
    was there. That means an entry Kiln replaced, or nothing. The `autostart` folder goes
    too if Kiln created it and it's empty, and an entry edited by hand since is left alone
    unless forced.
  - `kiln daemon status` shows "Starts at login".
- **Linux uses an XDG autostart entry, not a systemd user unit** (ADR amended).
  - The desktop session starts it after login, when the keyring that renewal (P2-03)
    needs is unlocked.
  - It's one file with an exact undo.
- **No special startup mode:** after a reboot, the web server's PID files are stale, so
  `kilnd`'s first watchdog pass runs `kiln web start`. A server the user had stopped stays
  stopped.
- **Found on the way:**
  - [I-64](issues.md#i-64): a hard reset right after enabling lost the `Run` value. Windows
    writes the registry lazily. `kiln-sys` now flushes `HKCU` keys after each write or
    delete, which covers the user PATH too.
  - [I-63](issues.md#i-63): piping `kiln` into `head` panicked with "Broken pipe". It now
    exits quietly with code 141.
- **Tests:** the operation against an in-memory login item and a real file (replace and
  restore, hand edits, the folder Kiln created); registry value delete.
- **Checked in the VMs:**
  - Scenarios: `enable`, `disable`, `enable` again, then uninstall. The snapshots list the
    `Run` values and the `autostart` folder. **Windows 39 checks, Ubuntu 37**, each leaving
    the machine as it was.
  - **Real reboots** (`tests/vm/windows/autostart.ps1`, `tests/vm/ubuntu/autostart.sh`): a
    site served, `kiln daemon enable`, reboot with automatic login. Each time, `kilnd` was
    running again, had restarted the web server within seconds of login, and the site
    answered.
  - That held on Windows after a graceful reboot and after a hard reset (`-HardReset`), and
    on Ubuntu after a reboot.

### P2-03 delivered (2026-10-28)

[ADR 0026](adr/0026-kilnd-daemon-and-local-api.md) §2, amended.

- **`kiln ca renew [--force]`:**
  - With fewer than 10 days left (or with `--force`), it issues a new intermediate.
    Otherwise it says how many days are left.
  - A running server with HTTPS sites then restarts, in under a second, to use it.
- **Restart, not live reload (ADR amended):** Caddy keeps the old site certificates in
  memory across a reload ([I-57](issues.md#i-57)), so the server restarts instead. That is
  about once a month.
- **`kilnd`:**
  - It checks the intermediate every 6 hours and once at start, reading the certificate
    only, so the CA key stays locked until a renewal is due. When one is, it runs
    `kiln ca renew`.
  - Its output goes to the log, and it sends `ca.renewed` or `ca.renewal_failed`. A failure,
    such as a locked keyring, is retried at the next check.
  - New API methods: `ca.status`, and `ca.renew` with an optional `force`.
  - `kiln daemon status` shows the days left and the renewals made.
- **Plan wording:** the Phase 2 exit criterion now says HTTPS keeps working across a renewal
  "without anything from the user", not "with no restart".
- **Tests:** the due rule (fewer than 10 days, including none and expired). 269 on Windows.
- **VM scenarios:**
  - `daemon status` shows the days left.
  - A renewal forced through the API gives a new intermediate fingerprint and a restarted
    server, and the PHP site still answers over trusted HTTPS.
  - The renewal is counted.

  **Windows passed 42 checks, Ubuntu 40**, each leaving the machine as it was.
- **On the way:**
  - `composer create-project` in the scenarios retries once, after a dropped download in
    the VM (Composer exit code 100).
  - A PowerShell mistake in the new check was fixed: `Kiln ca info -split …` passed
    `-split` to `kiln`.

### P2-04 delivered (2026-10-28)

[ADR 0027](adr/0027-project-config-kiln-toml.md).

- **`kiln.toml` in the project folder:**
  - `[site]` `name`, `secure` and `aliases`; `[php] version`; `[node] version` (used by
    P2-05).
  - It is read live each time sites are resolved, never copied into Kiln's state, so
    editing it and running `kiln web reload` (or any site change) is enough.
  - Versions must be quoted: an unquoted `8.10` would read as `8.1`, so it is an error.
    Unknown keys and sections are warnings, not errors.
- **Precedence:** a `kiln isolate` pin beats `kiln.toml`, which beats the default PHP.
  `kiln which` and the shims say when the version comes from `kiln.toml`. `kiln isolate`
  notes when it overrides the file.
- **`secure = true`** serves the site over HTTPS. `kiln unsecure` says when `kiln.toml`
  keeps it on.
- **Aliases** become extra site names served from the same folder, with the same PHP.
  `kiln sites` lists them as `alias`. A name that is taken or invalid is skipped with a
  warning.
- **`kiln link`** takes its default name from `[site] name`.
- **`kiln doctor`** reports problems in a project's `kiln.toml`: a parse error or a skipped
  alias, with the fix.
- **`kiln import herd [path] [--force]`:**
  - It reads Laravel Herd's `herd.yml` (name, PHP version, `secured`, aliases) and writes
    `kiln.toml`, which must parse back before it is kept. It won't overwrite an existing
    `kiln.toml` without `--force`.
  - It notes what it doesn't import: services, workspaces, an unquoted PHP number.
  - It links the folder if Kiln doesn't serve it yet, else reloads.
- **New dependencies:** `toml` 1.x (parse only) and `yaml-rust2` 0.13, both MIT/Apache-2.0.
- **Fixed I-65:** PHP's limits are now the same on both systems: 512 MB of memory, 60 s per
  request, 64 MB uploads. Windows had PHP's 30 s default, and WordPress's first page timed
  out in the VM.
- **Tests:** the parser (quoting, unknown keys, Node `v` prefix), the `herd.yml` import,
  aliases and precedence. 279 on Windows, 248 on Linux.
- **VM scenarios:**
  - A parked project whose `kiln.toml` asks for PHP 8.3 and an alias: both names get 8.3,
    `kiln which` names `kiln.toml`, and the `php` shim in that folder runs 8.3.
  - A project with a `herd.yml`, imported: its name and alias are served over trusted
    HTTPS on PHP 8.3.

  **Windows passed 46 checks, Ubuntu 47**, each leaving the machine as it was.
- **On the way:**
  - Right after a renewal restart, Caddy issues site certificates in the background, and
    a handshake in the first second or two can fail. The scenarios retry for up to 20 s
    (noted in ADR 0026).
  - A Windows run timed out when Composer's downloads stalled in the VM; the rerun passed.

### P2-05 delivered (2026-10-28)

[ADR 0028](adr/0028-node-runtimes-and-shims.md).

- **`kiln node available | install | list | remove | default`:**
  - Builds come from nodejs.org: `win-x64.zip`, `linux-x64` / `linux-arm64.tar.gz`. Node 18
    and later.
  - Specs: `22`, `22.11`, `22.11.0` (with or without `v`), `lts`, `lts/jod`, `latest`.
  - Installs go to `<local data>/node/<version>/`, with an in-progress marker until
    `node --version` checks out, as for PHP.
- **Signature-checked:**
  - `SHASUMS256.txt.sig` is verified against Node's release keys, copied verbatim from
    `nodejs/release-keys` into `crates/kiln-node/keys/` (29 files, current and former
    releasers). Only then is the archive's SHA-256 taken from it.
  - A small OpenPGP reader in the new `kiln-node` crate handles v4 RSA and Ed25519 keys,
    subkeys included. `ring`, already in the tree, does the arithmetic: no new crates.
  - A key Kiln doesn't know is refused, with its fingerprint and "update Kiln".
- **Which Node runs in a folder:** the nearest `kiln.toml` `[node] version`, `.nvmrc` or
  `.node-version` up the tree, else `kiln node default`, else the newest installed. A missing
  version falls back to the default, with a note on stderr. `kiln which` shows the line and
  why.
- **Shims: `node`, `npm`, `npx`, `corepack`** are more copies of `kiln-shim`.
  - npm, npx and corepack run `node <bundled script>`, with no `.cmd` file and no
    `cmd.exe`. The chosen version's folder goes first on the child's `PATH`.
  - **While Kiln has no Node, they step aside** to the next `node` on `PATH`, so
    `kiln shims install` never breaks an existing Node.
  - **Windows:** a Node on the machine `PATH` stays first. `kiln shims install` and
    `kiln doctor` say so, and Kiln doesn't change the machine `PATH`.
- **`kiln-fetch`** gained `get_bytes`, for the binary signature.
- **Tests:**
  - Real release signatures: RSA (v20.20.2), Ed25519 (v22.23.4) and an Ed25519 subkey
    (v24.12.0). Tampered data and signatures fail; garbage is refused without panics.
  - Every key file parses to the fingerprint in its name.
  - Spec parsing; the index; zip and tar extraction, refusing escaping links; the
    version-file search; the shims' commands and `PATH` search; doctor's Node findings.

  301 on Windows.
- **Checked by hand** in an isolated folder: real installs of 22 and 20 from nodejs.org,
  and the shims, including the step-aside to an existing Node.
- **VM scenarios:**
  - Node 22 and `lts/iron` installed and signature-checked.
  - `node` follows `kiln.toml` (20), `.nvmrc` (`lts/iron`) and the default (22).
  - `kiln which` names the `.nvmrc`.
  - `npm install` and `npm run build` build the new Laravel app's assets with Kiln's Node.
  - **Windows, next to Herd:** Herd's Node is on the machine `PATH`, and stays first in new
    terminals; `kiln shims install` and `kiln doctor` say so. Kiln's shims, run directly,
    choose the versions above.

  **Windows passed 52 checks, Ubuntu 53**, each leaving the machine as it was.
- **On the way:**
  - The first Windows run lost DNS for nodejs.org for a moment ("No such host is known");
    the rerun passed.
  - The Ubuntu scenario piped `kiln node install` into `grep -q`, which stops reading at its
    match. Kiln then stopped, by design (I-63), before installing. The scenario now reads the
    whole output first, and the `kiln import herd` check too.

### P2-06 delivered (2026-10-29)

[ADR 0029](adr/0029-php-patch-updates-and-rollback.md).

- **The previous patch of each line is pinned**, so it can be installed again
  (`kiln php install 8.4.26`), and an update can be tested for real:
  - **Linux:** `sameedkun/kiln-php` now builds exact patches on request (a `versions` input).
    Its new release `2026-10-29` holds 8.2.34, 8.3.35, 8.4.26 and 8.5.11. Each pin now names
    its release.
    - Checked as before: the release's `.sha256` files, a download on Windows and one in the
      Ubuntu VM agree.
    - Each build ran there: `php -v`; `php -m` with mysqli, pdo_sqlite, intl, sodium and
      OPcache; `php-fpm -t`.
  - **Windows:** SHA-256s for windows.php.net's archived builds of the same patches. They
    matched from both of its addresses, and each ran (`php -v`). Older patches are still
    refused.
- **`kiln php update [minor]`:**
  - It installs the newest patch of each installed line (or the one named) beside the
    current one: from the release index on Windows, the newest pin on Linux. A
    distribution's PHP is skipped.
  - An exact `php.default` moves with it. Lines pinned as `8.4` follow by themselves; exact
    pins stay, and it says so.
  - A running server switches pools live.
  - It records the patch it replaced, and names older patches nothing uses any more.
- **`kiln php rollback [minor]`:**
  - It goes back to the recorded patch: the default moves back first, then the newer patch
    is taken out of use, the pools switch live, and its folder is deleted. A file held by
    an exiting worker is retried, else the folder is marked incomplete.
  - It refuses while a site is pinned exactly to the newer patch.
  - The download stays cached, so updating again is offline.
- **Not journaled,** like installs: it all lives in Kiln's folder and state.
- **`kiln-state`** gained `remove_setting`.
- **Tests:** the pinned previous patches resolve (Windows `archives/` URLs, Linux release
  URLs), a minor resolves to its newest pin, and rollback picks the recorded line. 304 on
  Windows.
- **VM scenarios:**
  - Both start from 8.4.26 and serve a page showing its PHP version.
  - `kiln php update 8.4` switches it live to the newest patch, keeping 8.4.26.
  - `kiln php rollback` switches it back live and removes the newer patch. A second rollback
    has nothing to do.

  **Windows passed 56 checks, Ubuntu 57**, each leaving the machine as it was.
- **On the way:**
  - One kiln-php build failed downloading a library through the GitHub API, likely its rate
    limit. A re-run passed, and the workflow now passes its token to static-php-cli.
  - The Ubuntu VM's address changed after a reboot. Its host key matched before the new
    address was trusted.

### P2-07 delivered (2026-10-29)

[ADR 0030](adr/0030-php-extension-toggles.md).

- **`kiln php ext list|on|off [--php X]`:**
  - It works on the default PHP, or on the build `--php` names.
  - **What's loaded:** PHP itself says, with `php -c <its php.ini> -m`.
  - **What `list` shows:** the extensions that can be turned on or off, those built in, and
    those a distribution's PHP loads from `/etc`. It also prints the `php.ini` path.
  - **Names:** any case; `php_xsl.dll` and `xsl.so` both mean `xsl`.
- **One journaled line per toggle** (`php.ini.extension`, new `PhpExtOp` in
  `kiln-platform`):
  - **On** appends `extension=` (`zend_extension=` for OPcache and Xdebug).
  - **Off** marks every active line as `;[kiln off] …`.
  - **Undo** takes back just that line, keeping the user's later edits.
  - `kiln history` shows "PHP 8.4.26: xsl turned on".
- **Checked and live:**
  - **After `on`,** `php -m` must list the extension. If it doesn't, the toggle is undone
    and PHP's start-up warning is shown.
  - **Running workers of that build restart:** a new pool starts, Caddy switches to it, and
    the old one retires.
  - **`kiln undo` of a toggle** restarts them the same way.
- **Lifecycle:**
  - `kiln php update` carries the toggles in effect over to the new patch.
  - `rollback` and `remove` undo the toggles of the folder they delete, so the journal never
    points at a file that's gone.
- **Linux:**
  - **Kiln's static builds** have everything compiled in. `list` says so, and `on`/`off`
    are refused.
  - **A system PHP:** Kiln can turn on a `.so` that isn't loaded. For one its `conf.d`
    loads, Kiln names `sudo phpdismod`. Kiln never edits `/etc`.
- **Tests:**
  - **The edit:** on/off and undo are byte-exact, including CRLF files and a missing final
    newline.
  - **Undo:** works out of order, and after the user edits the file.
  - **The rest:** `php -m` parsing and the toggle/built-in/distribution split.
  - 314 tests on Windows; clippy is also clean on Linux.
- **VM scenarios:**
  - **Windows:**
    - `xsl` on: live in the site and the `php` shim.
    - `curl` off: the site loses it, and `kiln undo` brings it back.
    - Unknown and built-in names are refused.
    - `xsl` carried through `php update`.
    - Still on after `php rollback`.
    - Finally undone, leaving `php.ini` byte-identical.
  - **Ubuntu:**
    - The static build lists everything as built in.
    - `off` is refused, and `php.ini` is unchanged.
    - The VM's own `php8.3` (`--system`) lists the distribution's modules and names
      `phpdismod` for `sqlite3`.

  **Windows passed 61 checks, Ubuntu 60**, each leaving the machine as it was.
- **On the way:**
  - **A transient DNS failure** for windows.php.net in the Windows VM. A re-run passed.
  - **One `npm run build` failure** (Vite/rolldown) in the Ubuntu VM. A re-run passed.
  - **A bulk edit broke two Linux-only lines.** The first Ubuntu run used the previous
    binary as a result. Caught there, then clippy and the tests were run in the VM.
- **Not covered by a VM:** turning a system PHP's unloaded `.so` on. Every module the VM's
  distribution installed is already enabled. Unit tests cover the edit.

### P2-08 delivered (2026-10-30)

[ADR 0031](adr/0031-kiln-new-laravel-projects.md).

- **`kiln new <name> [--path <folder>] [--php <version>] [--secure]`:**
  - **Creates the app:** `composer create-project laravel/laravel <name>` in the folder,
    with Kiln's PHP (the one `--php` names, else the default) and Kiln's Composer.
    - Composer is installed first if it's missing, verified as `kiln composer install`
      does.
    - That PHP's folder goes first on `PATH` for Composer's scripts.
    - The skeleton's own scripts write `.env` and `APP_KEY` and create the SQLite database.
  - **Serves it:**
    - **Linked** as `<name>.test`, with HTTPS if `--secure`, and the URL is printed.
    - **In a parked folder** it's already served, so Kiln only secures it if asked.
  - **`--php`** is also written to the project's `kiln.toml`, so the site and the shims keep
    that version.
  - **Checked first:**
    - The name must be a single site label.
    - An existing folder is refused before anything is downloaded.
  - **On failure:** Composer's exit code is passed on, any partial folder is named, and
    nothing is linked or deleted.
- **I-66 fixed on the way:** since 2026-10-29, nodejs.org's `index.json` begins with a Node
  27 alpha. Kiln refused the whole index, so `kiln node install` failed for everyone.
  Pre-releases are now skipped, with a test using the real entry.
- **Tests:**
  - Project names, Composer's arguments, `kiln.toml` round-trips, and `PATH` order.
  - The node index with the alpha entry.
  - 319 on Windows; clippy and tests are also clean on Linux.
- **VM scenarios:**
  - **Both:** `kiln new shop --secure --php 8.3`, outside the parked folder. Then `hosts
    sync`; the Laravel page answers over HTTPS; `kiln which` in the project names
    `kiln.toml` and PHP 8.3. A second `kiln new shop` is refused.
  - **Windows passed 63 checks, Ubuntu 62**, each leaving the machine as it was.
- **On the way:** the Ubuntu VM's address changed again. Its host key matched the known one
  before the new address was added.

### P2-09 delivered (2026-10-30)

[ADR 0032](adr/0032-proxy-sites.md).

- **`kiln proxy <name> <target> [--secure]`:** serves `<name>.test` from a local dev server
  (Vite, Next, a Node or Go server) through Kiln's Caddy.
  - **Target:** a port (`5173`), `host:port`, or `http(s)://host:port`. It must be on
    this machine (`localhost`, a `127.x` address or `[::1]`), so a `.test` name never
    forwards to another machine.
  - **Forwarding:**
    - The dev server sees its own host (`localhost:5173`) in `Host`, which Vite's host
      check accepts. The site's name arrives in `X-Forwarded-Host`.
    - WebSocket upgrades pass through, so live reload keeps working.
    - An HTTPS target is reached without checking its certificate, since it's on loopback.
  - **HTTPS** with `--secure`, the same way as for folder sites; `kiln secure` and `kiln
    unsecure` work on proxies too.
  - **Names:** a proxy takes precedence over a parked subfolder with the same name, and
    says so. A linked site's name is refused: unlink it first.
  - **Listed** in `kiln sites` with its target. `kiln hosts sync` covers it.
- **`kiln unproxy <name>`** removes it.
- **Stored in its own table** (state schema v6). Like links, proxies are Kiln's own
  settings, not journaled system changes.
- **I-67 fixed on the way:** replacing php.ini on Windows failed once with "Access is
  denied" while another process briefly held it. Kiln's rename now retries for up to about
  two seconds.
- **I-69 fixed on the way:** right after `--secure`, Caddy refused HTTPS for a moment while it
  issued the certificate in the background. `kiln` now waits for the certificate, up to 10 s,
  before it reports the change done. This affects `secure`, `link`, `new` and `proxy`.
- **I-68 (test harness):** in the Windows VM, the firewall prompt Vite set off covered the
  certificate dialog during uninstall. The test VM now has that prompt turned off. Kiln
  doesn't touch firewall rules.
- **Tests:**
  - Target parsing (loopback only, no paths), the Caddy route, and the proxy table.
  - Against a real Caddy: the dev server's `Host` and the forwarded headers, a WebSocket
    echo, and 502 once the dev server is gone.
  - 325 on Windows; clippy and tests are also clean on Linux.
- **VM scenarios:**
  - **Both:** `npm run dev` in the Laravel app starts Vite. `kiln proxy vite 5173
    --secure`, then `hosts sync`: Vite's HMR client answers over HTTPS at `vite.test`, and
    `kiln sites` lists the target. After `kiln unproxy vite` the name is no longer served.
  - **Windows passed 66 checks, Ubuntu 65**, each leaving the machine as it was.
  - Both also retry the Laravel build once and give Node longer to reach Bunny Fonts (I-70,
    a slow route, not Kiln). Windows' passing run came before that change to its build step;
    Ubuntu's ran with it.
- **Not done:** while the dev server is stopped, the name answers 502. Kiln doesn't start
  or watch dev servers.

### P2-10 delivered (2026-10-30)

[ADR 0033](adr/0033-configurable-tld.md), amending [ADR 0010](adr/0010-local-certificate-authority.md).

- **`kiln ca init --tld <name>`** chooses the development TLD when it creates the root.
  - **Allowed names:** `test` (the default), `internal`, `example` or `invalid`, the names
    set aside so that they never resolve publicly. Any other name is refused.
  - **Recorded** as the `tld` setting. Every command and the shims read it:
    - site names in `link`, `proxy`, `new`, `secure` and `isolate`;
    - parked folders and `hosts sync`;
    - the defaults of `hosts set`, `hosts clear` and `plan hosts`.
  - **The root decides:**
    - `ca init` records the existing root's own TLD.
    - Intermediates are always issued for the root's TLD, at `ca init`, at `ca renew` and
      at a start with a stale intermediate.
    - Another TLD over an existing root is refused, since it needs a new root. For now the
      way is `kiln uninstall`, then `ca init --tld`.
    - Links or proxies under another TLD are listed and refused when the root is created.
  - **Reading back:** `Tld::recorded` reads names that the earlier rules allowed (such as
    `wip`), so `kiln undo` and `kiln ca trust` still work for what Kiln made then.
- **I-71 fixed on the way:**
  - Serving a `.internal` site made Caddy set up its own default CA and install its root
    into the system and NSS trust stores. The test VM's passwordless sudo let that happen
    silently.
  - Kiln's Caddy config now declares that CA with `install_trust: false`.
  - Found by the new stage's before/after comparison.
- **I-69 extended:** `kiln web start` now also waits for new site certificates before it
  prints the URLs.
- **I-70:** the scenarios now give Node 10 s to reach Bunny Fonts. 2 s still failed once.
- **I-72 fixed:** the first `kiln web start` never recorded which intermediate issued the
  site certificates. So the first `link`, `secure` or `kiln new` after it took that for a
  changed CA and restarted the server. Now the record is written whenever Caddy gets the CA.
  A Windows run's `kiln new` also stalled once before linking, for reasons not found.
- **Tests:**
  - The allowed and recorded TLD rules, and the setting with a legacy or broken value.
  - Project names under another TLD, and Caddy's `local` CA without trust installation.
  - 327 on Windows, 297 on Linux; clippy clean on both.
- **VM scenarios:**
  - **Both:**
    - `ca init` refuses `--tld lan` (not reserved), and `--tld internal` over the `.test`
      root.
    - A new stage after the uninstall comparison: a fresh `kiln ca init --tld internal`,
      then a static site linked as `static-site.internal`, `hosts sync`, and the site
      served. Then `kiln uninstall` again, and the machine is compared with the start once
      more.
  - **Ubuntu:** the `.internal` site over HTTPS, checked against the new root. 72 checks
    passed.
  - **Windows:** the `.internal` site over HTTP, since trusting a root needs a dialog. 71
    checks passed.
  - **Windows `kiln new`:** it now runs with a 20-minute limit and logs where it stopped
    (I-72).
- **On the way:** the Ubuntu VM got a new address after a host restart. Its host key matched
  the known one before the new address was added.

### P2-11 delivered (2026-10-31)

[ADR 0034](adr/0034-phase-2-vm-scenarios.md), extending
[ADR 0024](adr/0024-integration-test-vms.md). **Phase 2's exit criteria are met in both
VMs.**

- **A reboot inside each scenario:**
  - The session part ends at `kiln daemon enable`, with `kilnd` left running.
  - The runner reboots the VM and waits for the automatic login.
  - The after-reboot part checks what the login brought back, then uninstalls and
    compares with the very first snapshot.
  - Shared helpers moved to `lib.ps1` and `lib.sh`. The Ubuntu work folder moved from
    `/tmp` to `~/kiln-test`, since a reboot can clear `/tmp`.
- **I-73 fixed:** the restart after a CA change left sites unanswered for 8.1 s on Windows,
  found by the new timed check.
  - It now restarts only Caddy (`WebServer::restart`). The PHP workers keep running, and
    Caddy validates the new config while the old server still serves.
  - Caddy's log shows about 0.12 s between the two servers. A client on Windows sees about
    0.6 s, because Windows retries a refused connection.
- **Tests:**
  - A real-Caddy test of `restart`, and of a rejected config leaving the server running.
  - 328 on Windows, 298 on Linux; clippy clean on both.
- **Exit criteria, and the checks that cover them** (both VMs unless noted):

  | Criterion | Checks |
  |---|---|
  | `kiln.toml` pins PHP and Node for `php`, `node`, `npm` and the site | `toml-app`: its site and the `php` shim on PHP 8.3; the `node` shim on its Node 20 (22 is the default); **new:** `npm version` names Node 20 there and 22 in `laravel-app` |
  | `herd.yml` imported to the same result | `kiln import herd`: HTTPS, PHP 8.3 and the alias, in the site and the shim. `herd.yml` has no Node setting |
  | `kilnd` starts at login | **new:** a real reboot; `kilnd` running, started by the login item; the web server and PHP back as new processes; the sites over trusted HTTPS; `daemon status` |
  | Its versioned API | `daemon call web.status`; the renewal through `daemon call ca.renew` |
  | HTTPS across a renewal forced through the API, a restart under a second | a new intermediate, a restarted server, HTTPS on the new chain; **new:** the longest time without an answer, measured |
  | `php update` then `php rollback` round-trips | a real update to the newest patch and back, live in a site |
  | Extensions on and off, undoable | Windows: `xsl` on and `curl` off, live, then undone byte for byte. Ubuntu: Kiln's static builds refuse, with `php.ini` unchanged, and a system PHP's are left to `phpdismod` |
  | `kiln new` over HTTPS | `kiln new shop --secure --php 8.3` |
  | A proxy serves a dev server | Vite over HTTPS at `vite.test`, with its HMR client; `unproxy` |
  | Uninstall leaves the machine as it was, autostart, Node and shims included | the comparison after a session whose `kilnd` the login had started, and again after the `.internal` stage |

- **VM scenarios:**
  - **Windows (with Herd):** 80 checks passed. The renewal's restart left sites without an
    answer for 672 ms. After the reboot the scenario opens Herd's app, as its user would,
    since the test VM's Herd has no login item.
  - **Ubuntu:** 80 checks passed. The renewal's restart left sites without an answer for
    66 ms (115 ms in an earlier run).
- **On the way:**
  - The first runs checked too early after the login: Windows starts the `Run` key's
    programs a while after the logon. Each after-reboot check now waits for its condition,
    up to a limit.
  - The Ubuntu keyring lists its items in another order after a login, so the snapshot now
    sorts them, keeping the unlocked and locked counts. The five items it lists are the
    orphans from earlier runs (open item), the same before and after.
  - The P2-02 reboot scripts (`autostart.ps1`, `autostart.sh`) stay, for quick checks and
    `-HardReset`.

<a id="phase-4"></a>
## Phase 4: the desktop app, Windows (in progress)

Plan: [plan.md, Phase 4](plan.md#phase-4-the-desktop-app-windows); design: [ADR 0050](adr/0050-desktop-app.md).

| ID | Task | Status | Notes |
|---|---|---|---|
| P4-01 | The API for the app (`--json`, previews, progress, API v2) | **done** 2026-11-12 | [ADR 0053](adr/0053-api-v2-and-json-output.md); CI and both Scenario modes (93 checks each) |
| P4-02 | The visual design | **done** 2026-11-12 | [ADR 0051](adr/0051-desktop-visual-design.md); [the approved mockup](design/desktop-mockup.html); `apps/desktop`: design values, base components, the design gallery; contrast, axe and high-contrast checks on CI |
| P4-03 | The app's shell: tray, close to tray, starts at login | **done** 2026-11-13 | [ADR 0054](adr/0054-desktop-app-shell.md); the user's by-hand check passed (starting after sign-in and transparency off still to see, in P4-14); CI blocked ([I-91](issues.md#i-91)), checked locally |
| P4-04 | Sites, PHP and Node pages | **done** 2026-11-13 | [ADR 0055](adr/0055-sites-php-node-pages.md); the user linked a project and tried the pages; three issues fixed |
| P4-05 | Services page | **done** 2026-11-13 | [ADR 0056](adr/0056-services-page.md); the user's look passed |
| P4-06 | First-run onboarding | **done** 2026-11-13 | [ADR 0057](adr/0057-first-run-onboarding.md); the user's run passed |
| P4-07 | History, doctor, settings | built | [ADR 0058](adr/0058-history-doctor-settings.md); checked locally; the user's look comes with the rest of Phase 4 |
| P4-08 | Log viewer | built | [ADR 0059](adr/0059-log-viewer.md); checked locally; the user's look comes with the rest of Phase 4 |
| P4-09 | Dev processes (queue, scheduler, Vite) | built | [ADR 0060](adr/0060-dev-processes.md); checked locally; the user's look comes with the rest of Phase 4 |
| P4-10 | Xdebug | built | [ADR 0061](adr/0061-xdebug.md); checked locally; the user's look comes with the rest of Phase 4 |
| P4-11 | Dump capture | built | [ADR 0062](adr/0062-dump-capture.md); checked locally; the Scenario is the spike's evidence |
| P4-12 | WhoDB | **dropped** 2026-11-14 | the user's decision: a desktop app whose server binds every interface; Adminer and phpMyAdmin stay, pgAdmin on request (P4C-07) |
| P4-13 | Tests on CI | built | frontend unit and render tests, the gallery in Edge with axe, API checks against a real `kilnd` in the Scenario, and the built app end to end (WebView2 through its debugging port, with a real `kilnd`) |
| P4-14 | Phase 4 exit run | **done** 2026-12-22 | on the installed 0.1.0 to 0.1.2, see the log; `tests/manual/exit-check.ps1` |
| P4-15 | The screens | **done** 2026-11-12 | [ADR 0052](adr/0052-phase-4-screens-and-scope.md); every page in the gallery, checked with axe in light and dark |
| P4-16 | Footprint | built | [ADR 0063](adr/0063-footprint.md); checked locally |
| P4-17 | Updates | built | [ADR 0064](adr/0064-updates.md); checked locally |
| P4-18 | Request timing | built | [ADR 0065](adr/0065-request-timing.md); checked locally and against a real Caddy |
| P4-19 | MCP server | built | [ADR 0066](adr/0066-mcp-server.md); checked locally with a piped session |
| P4-20 | PECL extensions (phpredis first) | built | [ADR 0067](adr/0067-pecl-extensions.md); pins computed on a runner, checked by the Scenario |

## Phase 4e: what Lerd has that Kiln doesn't, Windows (built; the user tests it)

Plan: [plan.md, Phase 4e](plan.md#phase-4e-what-lerd-has-that-kiln-doesnt-windows).

| ID | Task | Status | Notes |
|---|---|---|---|
| P4E-01 | A cloned project set up in one step | built | [ADR 0080](adr/0080-setting-up-a-cloned-project.md); `kiln init`, Sites → "Set up a cloned project…" |
| P4E-02 | Site doctor | built | [ADR 0081](adr/0081-site-doctor.md); `kiln doctor <site>`, the site page's Check tab; [I-102](issues.md#i-102) found |
| P4E-03 | `env use` for WordPress | built | [ADR 0082](adr/0082-wordpress-config.md); `wp-config.php` constants (journaled), Bedrock's `.env` |
| P4E-04 | Extra names per site; `APP_URL` follows HTTPS | built | [ADR 0083](adr/0083-extra-site-names.md); `kiln domain add/remove/list`, the site page's Other names |
| P4E-05 | A site's commands from the site page | built | [ADR 0084](adr/0084-site-commands.md); `kiln run`, the site page's Commands tab, `jobs.stop` |
| P4E-06 | Open in your editor | built | [ADR 0085](adr/0085-open-in-editor.md); `kiln code`, `kiln editor`, Settings → Editor, file links in a site's logs |
| P4E-07 | Snapshots taken for you | built | [ADR 0086](adr/0086-automatic-snapshots.md); before switch/migrate/drop/rollback, daily, retention, keep |
| P4E-08 | Notifications | built | [ADR 0087](adr/0087-notifications.md); kilnd collects (mail, failed process, long job), the app's toasts and Notifications page |
| P4E-09 | Xdebug's other modes | built | [ADR 0088](adr/0088-xdebug-modes.md); `kiln php xdebug mode/status/clear`, coverage in `kiln run` |
| P4E-10 | Editing config files | built | [ADR 0089](adr/0089-editing-config-files.md); `kiln config show/save/backups/restore`, editors on the PHP, site and service pages |
| P4E-11 | Service updates | built | [ADR 0090](adr/0090-service-updates.md); `kiln service updates/update/rollback`, Services page notice, service page buttons |
| P4E-12 | Database servers Kiln doesn't run | built | [ADR 0091](adr/0091-database-servers-kiln-doesnt-run.md); `kiln service attach/detach`, wiring, dumps and snapshots on them |

## Phase 4d: from the user's second run, Windows (done)

Plan: [plan.md, Phase 4d](plan.md#phase-4d-from-the-users-second-run-windows).

| ID | Task | Status | Notes |
|---|---|---|---|
| P4D-01 | pgAdmin without PostgreSQL on PATH | built | [I-99](issues.md#i-99) |
| P4D-02 | Names without the hosts file | built | [ADR 0078](adr/0078-names-without-the-hosts-file.md); the spike and a Scenario check on CI |
| P4D-03 | Forms and notices | built | toasts above dialogs, labels above selects, new-site dialog, snapshots tab |
| P4D-04 | Framework icons | built | Simple Icons (CC0) |
| P4D-05 | RustFS console as `rustfs.test` | built | |
| P4D-06 | Git's dubious ownership | built | `kiln git trust` |
| P4D-07 | WordPress from wordpress.org, set up | built | ADR 0070 amended |
| P4D-08 | Using a service from the site's page | built | |
| P4D-09 | Features from Lerd's source | done | read 2026-11-15; Phase 4e planned from it |

## Phase 4c: a richer app, Windows (in progress)

Plan: [plan.md, Phase 4c](plan.md#phase-4c-a-richer-app-windows). Asked for by the user on
2026-11-14.

| ID | Task | Status | Notes |
|---|---|---|---|
| P4C-01 | Fixes from the user's run | built | below, in the log |
| P4C-02 | A page per service | built | [ADR 0068](adr/0068-service-pages.md); render-tested; the Scenario checks `db create/list/drop` against MySQL |
| P4C-03 | A site's dev processes and their logs in its page; several queue workers | built | [ADR 0069](adr/0069-site-processes-and-logs.md); the Scenario runs two queue workers for one site |
| P4C-04 | Frameworks on the sites list | built | no ADR: an addition to ADR 0055 §1; marks checked with axe in the gallery, light and dark |
| P4C-05 | A site's overview | built | additions to ADR 0065's figures; render-tested; the Scenario checks the hours against a real Caddy |
| P4C-06 | New site from the app | built | [ADR 0070](adr/0070-new-site-templates.md); the Scenario makes and serves an empty site; the starter kits wait for the user's run (they download from Packagist and npm) |
| P4C-07 | pgAdmin on request | built | [ADR 0071](adr/0071-pgadmin-on-request.md); the zip's layout read by range request; the Scenario runs it |
| P4C-08 | phpredis with every new PHP | built | [ADR 0072](adr/0072-phpredis-by-default.md); the Scenario's PHP 8.5 comes with it |
| P4C-09 | Stripe listener | built | [ADR 0073](adr/0073-stripe-webhooks.md); pin checked against Stripe's checksums file; the Scenario runs it with a fake key |
| P4C-10 | Site groups | built | [ADR 0074](adr/0074-site-groups.md); render-tested; the Scenario sets and clears one |
| P4C-11 | Git branches and worktrees | built | [ADR 0075](adr/0075-git-branches-and-worktrees.md), [0098](adr/0098-worktrees-ready-to-use.md); `tests/worktrees.rs` with real Git; the Scenario makes two at once with their own databases |
| P4C-12 | LAN and tunnel sharing | built | [ADR 0076](adr/0076-sharing-sites.md); the Scenario fetches the site through a real tunnel |
| P4C-13 | Elasticsearch and OpenSearch | built | [ADR 0077](adr/0077-search-engines.md); pins computed on a runner; their own CI workflow |
| P4C-14 | Names without the hosts file (spike) | spike passed; waiting for the user | [ADR 0078](adr/0078-names-without-the-hosts-file.md) (proposed): building it changes a Windows setting once, so it waits for the user's yes |
| P4C-15 | Database snapshots, Tinker | built | [ADR 0079](adr/0079-snapshots-and-tinker.md); render-tested; the Scenario rolls a table back and runs Tinker |

## Phase 3: services, Windows first (done)

Tasks and exit criteria are in [plan.md](plan.md#phase-3-services-windows--linux). Planned
2026-10-31, with [ADR 0035](adr/0035-services.md) for instances, providers, ports, data and
`.env` wiring.

- **Scope:** Windows and Linux. macOS moved out to Phase 4b
  ([ADR 0007](adr/0007-platform-delivery-order.md), amended): there's no Apple hardware to
  test on, and no Apple Developer account for notarization yet.
- **Binary sources,** checked 2026-10-31:
  - MySQL and MariaDB come from the vendor on both platforms.
  - PostgreSQL has no Linux binaries since version 10, so Kiln builds its own (P3-05).
  - Valkey has no Windows build, so a spike (P3-02) checks Garnet.

| ID | Task | Status | Notes |
|---|---|---|---|
| P3-01 | Service framework, instances, second supervisor; Mailpit | **done** 2026-10-31 | [ADR 0036](adr/0036-service-framework.md); see below. VM-checked on Windows and Ubuntu |
| P3-02 | Spike: a Redis-compatible cache on Windows (Garnet) | **done** 2026-11-01 | [spike 03](spikes/results/03-windows-cache.md); see below. Garnet once it fixes Lua ignoring `SELECT` (I-75) |
| P3-03 | Ports and coexistence for services | **done** 2026-11-01 | [ADR 0037](adr/0037-service-ports-and-coexistence.md); see below. VM-checked on Windows and Ubuntu |
| P3-04 | MySQL and MariaDB | **done** 2026-11-02 (Windows) | [ADR 0038](adr/0038-mysql-and-mariadb.md); see below. VM-checked on Windows; Linux built and unit-tested, its VM run stopped (Linux on hold) |
| P3-05 | PostgreSQL on Windows (EDB) | **done** | ADR 0040; 18.6 and 17.11; services run without admin rights; CI scenario 24 checks |
| P3-06 | Redis on Windows | **done** | ADR 0041; redis-windows MSYS2 builds, 8.10.3 and 8.8.3; CI scenario 31 checks |
| P3-07 | Mailpit's UI at `mailpit.test` | **done** | ADR 0044; `MAIL_*` moved to P3-08; CI scenario 54 checks |
| P3-08 | `.env` wiring (`DB_*`, `REDIS_*`, `MAIL_*`) with byte-exact undo | **done** | ADR 0035 §9 |
| P3-09 | `[services]` in `kiln.toml`, `herd.yml` services | **done** | ADR 0046; CI scenario 65 checks |
| P3-10 | `kilnd` and services | **done** | ADR 0048; CI scenario 75 checks |
| P3-11 | Data safety: dump/restore, `--delete-data`/`--keep-data` | **done** | ADR 0049; CI scenario 82 checks |
| P3-12 | Phase 3 exit run (CI scenario + by-hand Herd check) | **done** | CI 89 checks in each uninstall mode; Herd check passed on a developer machine |
| P3-13 | Windows scenario on GitHub Actions | **done** | ADR 0039 §3; `scenario.yml`, `tests/ci/windows-services.ps1`; 17 checks + before/after, green in about 5 minutes |
| P3-14 | Meilisearch, RustFS, MongoDB | **done** | ADR 0042; mongosh as a companion; CI scenario 45 checks |
| P3-15 | phpMyAdmin and Adminer as Kiln sites | **done** | ADR 0043; `kiln tool add`; CI scenario 52 checks |
| P3-16 | Laravel Reverb per project | **done** | ADR 0047; CI scenario 71 checks |

### P3-01 delivered (2026-10-31)

[ADR 0036](adr/0036-service-framework.md), within [ADR 0035](adr/0035-services.md).

- **`kiln service add <kind> [--version] [--name] [--port role=N]`:**
  - downloads the pinned release and checks its SHA-256;
  - installs the executable under a Kiln name (`kiln-mailpit`);
  - sets up the data folder, records the instance (schema v7, `services` table) and starts
    it.

  Also `kiln service list | start | stop | restart | logs | remove`, and `kiln services up |
  down`.
- **A second `kiln-supervisor`** (`<local data>/services/supervisor`):
  - **One binary:** the same as for PHP, which now runs programs too, with their own
    arguments, environment, working folder and log.
  - **Ports:** a program can open several; start-up waits until all of them listen.
  - **Graceful stop:** a program's stop command first, then a wait, then SIGTERM on Linux,
    and only then a kill. The supervisor itself gets 45 s to stop, so it never kills a
    database mid-shutdown.
  - **Independent of the web stack:** `kiln web stop` doesn't touch it.
- **`kiln-services`,** a new crate:
  - the `ServiceProvider` trait, pinned releases and their install;
  - **contract tests** for every provider: unique kinds, port roles with usual numbers,
    well-formed pins, Kiln-named executables, and command lines that name only loopback
    addresses and use every port given.
- **Mailpit 1.31.6,** the first provider:
  - SMTP on 1025 and its UI and API on 8025, loopback only, with `--disable-version-check`;
  - pinned from GitHub's asset digests, re-checked by hand.
- **Ports:** the usual port if free and not another instance's, else the next free one
  above it, recorded with the instance. Naming who holds it comes with P3-03.
- **Data from the start:**
  - `kiln service remove` keeps the data folder unless `--delete-data`, and says where it
    is and how large.
  - `kiln uninstall` lists the services' data in its plan, and refuses before changing
    anything while there is some, unless `--delete-data` (or `--keep-files`). Its flags
    are now one `Options` struct.
- **Tests:** the supervisor's program pools, the `services` table, the installer (digest
  mismatch, missing file), the contract tests, Mailpit's command line, and port choice
  and parsing. 341 on Windows, 311 on Linux; clippy clean on both.
- **VM scenarios,** both, in a new "Services" stage:
  - `service add mailpit`, a mail sent over SMTP and caught (Mailpit's API), `service
    list`;
  - `stop` closing its ports and `start` bringing it back with its mail;
  - `restart` with a new process and the same data, and `logs`.

  After the reboot, uninstall refuses without `--delete-data` and changes nothing; then
  `--delete-data`, and the machine compares clean. **Windows 87 checks, Ubuntu 87.** The
  renewal restart left sites without an answer for 882 ms on Windows and 120 ms on Ubuntu.
- **On the way:** [I-74](issues.md#i-74), downloads that stall mid-file. Two Ubuntu runs
  failed on GitHub stalling the PHP 8.3 download. It worked again within the hour, so a
  retry with resume is noted for later.

### P3-02 delivered (2026-11-01)

[Spike 03](spikes/03-windows-cache.md) ([results](spikes/results/03-windows-cache.md)),
amending [ADR 0035](adr/0035-services.md) §8.

- **The check:** a Laravel artisan command with 22 checks of everything Laravel uses Redis
  for, over `predis`:
  - cache operations, locks, tags and sessions;
  - the queue (immediate, delayed, released and failed jobs);
  - the rate limiter, `Redis::throttle` and `funnel`;
  - pipelines, transactions and SCAN.

  The scripts are in `spikes/windows-cache/`.
- **Control:** Valkey 9.0.7 in the Ubuntu VM passed 22 of 22. Its first run caught three
  mistakes in the checks, which were fixed before Garnet was judged.
- **Garnet 2.2.3 on Windows** passed 19 of 22.
  - `Cache::add`, tag flushes and the rate limiter fail, because Garnet's Lua scripts
    ignore `SELECT` and act on database 0. Laravel's cache uses database 1.
  - Upstream issue: [microsoft/garnet#2258](https://github.com/microsoft/garnet/issues/2258),
    with its fix open in [microsoft/garnet#2311](https://github.com/microsoft/garnet/pull/2311).
  - With the cache in database 0, all 22 pass. But then `cache:clear` would delete queued
    jobs and sessions, so that isn't done.
- **Also found:** Garnet's Windows build needs .NET 10 and doesn't ship it.
  - With Microsoft's runtime zip unpacked privately and `DOTNET_ROOT` set for the
    process, it runs, and nothing is installed system-wide.
  - Size: 80 MB plus 77 MB of runtime.
  - It runs fine as `kiln-garnet.exe`, listens only on `127.0.0.1`, and takes 2.4–2.8 s to
    start.
- **Decision:** Garnet becomes Windows' cache once a release with the fix passes the spike
  unchanged ([I-75](issues.md#i-75)). Until then, Windows has no cache service and Kiln
  says so. Linux uses Valkey (P3-06).

### P3-03 delivered (2026-11-01)

[ADR 0037](adr/0037-service-ports-and-coexistence.md), extending
[ADR 0019](adr/0019-coexistence.md).

- **Who holds a port:** `kiln-coexist` now recognizes service programs by name: MySQL,
  MariaDB, PostgreSQL, Redis, Valkey, Memurai, Garnet, Mailpit, MailHog, Docker's port
  forwarders and WSL's relay. A busy usual port then reads, for example:
  - "Port 1025 (SMTP, where apps send mail) is used by Kiln's mailpit-1; using 1026.";
  - "… is used by XAMPP (mysqld.exe)".

  When the holder can't be inspected (a system service running as another user), Kiln
  names a running system service of that kind.
- **Conflicts at start:** before starting, each port of each instance that should run must
  be free or held by Kiln's own program. Otherwise the command stops, says who holds the
  port, and offers both ways out.
- **`kiln service port <name> <role>=<port>`** moves an instance. A running one restarts
  there, and its data stays.
- **Stop means stopped:** `stop`, `remove` and `restart` now wait until the stopped
  program's ports are released, up to the supervisor's 45 s.
  - The first Windows run showed `stop` returning while Mailpit was still exiting. A
    program that grabbed the port right after was refused, and `remove --delete-data` met
    files still in use. `remove` also retries the delete for 5 s.
- **"Running" means Kiln's program answers,** not just anything on the port: `service
  list` and doctor check who holds it.
- **`kiln doctor`:**
  - **A new Services area:** each instance running, stopped, or kept from running, with
    who holds its port and the fix.
  - **"Other tools"** lists other programs on the usual service ports (3306, 5432, 6379,
    1025, 8025). It also lists the system's database, cache and mail services, read from
    `sc.exe query` or `systemctl list-units` by name and state code only.
  - All of this is information, not warnings.
- **Tests:** service-program recognition, `sc.exe` and `systemctl` parsing (with real
  output shapes), the Services rules, and port choice naming another instance. 346 on
  Windows, 316 on Linux; clippy clean on both.
- **VM scenarios,** both:
  - a second Mailpit moves off the first one's ports and says whose they are;
  - with a stand-in program on 1025, `service start` refuses and names it, and doctor
    warns and lists it;
  - `service port … smtp=1027` works, mail arrives there, and the instance moves back.

  **Windows 92 checks, Ubuntu 92.**
- **On the way:**
  - **The renewal restart, timed directly on Windows** (ADR 0034 §2, amended). One run
    read 1,331 ms through HTTP, because Windows retries a refused connection after about
    0.5 s and again 1 s later. Bare TCP connects measured the server itself: 397 ms. Ubuntu
    measured 62 ms.
  - **One Windows run** saw `kilnd`'s restart of a killed web server not hold. The next run
    passed. The check now records `kilnd`'s and Caddy's logs if it fails again.
  - **The Linux stand-in** first failed to bind: the earlier SMTP checks leave sockets in
    TIME_WAIT. It now sets `SO_REUSEADDR`, as real servers do.
  - **Fixed** a doc comment in `kiln-coexist` that the Phase 3 planning commit had
    damaged.

### P3-04 delivered (2026-11-02, Windows)

[ADR 0038](adr/0038-mysql-and-mariadb.md).

- **The kinds `mysql` and `mariadb`:**
  - MySQL 8.4.13 and 9.7.4, and MariaDB 11.8.9 and 12.3.3: the vendors' archives, pinned by
    SHA-256.
  - MySQL's pins were made after checking Oracle's GPG signatures (MySQL Release
    Engineering's key, fingerprint as in Oracle's manual) and MD5s. MariaDB's come from its
    downloads API.
  - Default instance names follow the series, e.g. `mysql-8.4`.
- **Unpacking:**
  - Whole archives (`.zip`, `.tar.gz`, and `.tar.xz` through `lzma-rust2`), without debug
    symbols, static libraries, tests, docs or headers, and without MariaDB's plugins.
  - The server gets its Kiln name as a hard link: `kiln-mysqld`, `kiln-mariadbd`.
  - A path that would leave the archive's top folder is refused.
- **Running:** a config Kiln writes before every start (loopback only, `skip-name-resolve`,
  no X plugin for MySQL), plus `--no-monitor` for MySQL on Windows.
  - **First start:** creates `root@127.0.0.1` and `root@::1` without a password, through
    MySQL's init file or MariaDB's installers.
  - **Stop:** through `mysqladmin` / `mariadb-admin`, and Kiln waits until the server has
    removed its pid file, so a stopped database has finished writing.
- **`kiln db <instance> [database]`** opens the vendor's client. `kiln service logs` shows
  the server's own error log too.
- **After installing,** Kiln runs the server once:
  - On Windows, a missing DLL becomes the VC++ runtime message.
  - On Linux, a missing `libaio.so.1` is linked from Ubuntu 24.04's renamed `libaio.so.1t64`
    in Kiln's own folder, and any other missing library is named with its package.
- **I-74 fixed:** downloads resume after a stall or a broken connection, with a Range request,
  up to 3 times. MariaDB's 92 MB Windows archive had stalled for 25 minutes on a slow server.
- **Tests:** whole-tree unpacking (zip and tar.gz, filter, hard link, escape refused), the
  config, the stop command, `keep`, series names, missing-library parsing, and download
  resume, including a server that ignores the range. 356 on Windows, 326 on Linux; clippy
  clean on both.
- **Windows VM (with Herd): 99 checks passed.**
  - MySQL 8.4 on 3306 and MariaDB 11.8 beside it on 3307, only on loopback, no X plugin;
  - the Laravel app migrates against both, in databases `kiln db` made;
  - data survives a restart;
  - a stop ends in a clean shutdown.

  The renewal restart measured 656 ms.
- **On the way:**
  - The first Windows run caught `stop` returning while MySQL was still flushing: it
    closes its port first. Hence the pid-file wait.
  - The run's `Get` helper now has a 60 s limit, after a paused VM left one hanging.
- **Linux, on hold:** the code is in place and unit-tested, and the libaio handling was
  checked by hand in the Ubuntu VM. MySQL and MariaDB both ran there, with the private libaio
  link for MySQL. The Ubuntu scenario run was stopped when Linux was put on hold
  (2026-11-02). See the Phase 3 re-plan.

## Open items carried into Phase 1

| Item | Ref | Blocking? |
|---|---|---|
| Caddy admin over a Unix socket on Windows | [I-20](issues.md#i-20) | done (P1-07) |
| P1-07 live-reload check from a normal terminal | [I-45](issues.md#i-45) | done 2026-10-21 (user) |
| Dropped connection at reload, Linux recheck | [I-47](issues.md#i-47) | no (with P1-04) |
| Linux `replace_file`: copy SELinux labels / xattrs | [ADR 0008](adr/0008-unsafe-confined-to-kiln-sys.md) | part of P1-04 |
| Over-the-shoulder elevation verification | [I-41](issues.md#i-41) | P1-15 |
| Manual UAC launch check | [I-42](issues.md#i-42) | done 2026-10-21; repeat before 1.0 |
| Manual `Root` store trust check | [I-43](issues.md#i-43) | done 2026-10-21, repeated from a normal terminal with the browser check |
| Browser check of an HTTPS site from a normal terminal | [I-45](issues.md#i-45) | done 2026-10-21 (Chrome, user) |
| P1-09 PHP site check from a normal terminal | [I-45](issues.md#i-45) | done 2026-10-22 (user) |
| P1-10 park check from a normal terminal | [I-45](issues.md#i-45) | done 2026-10-22 (user) |
| P1-11 check from a normal terminal (shims + PATH) | [I-45](issues.md#i-45) | done 2026-10-22 (user) |
| P1-12 `kiln doctor` from a normal terminal | [I-45](issues.md#i-45) | done 2026-10-22 (user) |
| P1-13 history/undo/uninstall check from a normal terminal | [I-45](issues.md#i-45) | done 2026-10-22 (user), including a real uninstall |
| P1-14 coexistence check from a normal terminal (Herd running) | [I-45](issues.md#i-45) | done 2026-10-22 (user); found I-54, fixed |
| P1-04 part d (shims) | [ADR 0023](adr/0023-linux-shims-and-path.md) | done 2026-10-23 |
| P1-04b browser recheck after the I-57 fix (Firefox and Chrome windows in the VM) | [I-57](issues.md#i-57) | done 2026-10-23 (user) |
| Caddy reload vs a recycling worker (one request) | [I-50](issues.md#i-50) | no; report upstream |
| Automatic Caddy download | [ADR 0011](adr/0011-caddy-integration.md) §10 | done (P1-08) |
| Download stall detection (idle watchdog) | [I-48](issues.md#i-48) | done 2026-10-26 |
| Real-Caddy test in CI (`KILN_TEST_CADDY`) | P1-15 | done 2026-10-26 (Windows, Linux) |
| Firefox enterprise-roots / NSS import | [ADR 0010](adr/0010-local-certificate-authority.md) §10–11 | no (with `kiln doctor` / P1-04) |
| Reliable unattended VM build | [I-36](issues.md#i-36) | done 2026-10-23 (P1-15) |
| Edge DoH matrix + second WireGuard trial | [I-39](issues.md#i-39) | no |
| OpenVPN, Firefox/Chrome, WordPress and Unicode-path tests | spike results | no (Phase 1 integration suite) |
| rustup auto-install deprecation | [I-09](issues.md#i-09) | no |

## Log

| Date | What happened |
|---|---|
| 2026-10-19 | REA installed. Reconnaissance of an existing tool (architecture, feature inventory, system footprint) and a private planning package. Decisions approved: Rust + Tauri, Apache-2.0, Windows + Linux first, hosts-block DNS. |
| 2026-10-19 | Phase 0 scaffold pushed to `sameedkun/kiln` (`d599527`). CI green on 3 OSes. Bugs I-01 to I-03 fixed before the first commit. |
| 2026-10-19 | CI bumped to `actions/checkout@v5` (Node 24); later v7 via Dependabot PR #1. |
| 2026-10-20 | Spike 01: nginx vs Caddy, interleaved benchmarks plus robustness tests. **Caddy chosen**, 93 vs 80 (`dbf84c9`). Findings I-11 to I-20. |
| 2026-10-20 | Spike 02 Part 1 in Windows Sandbox: hosts block confirmed. Hosts editor made byte-oriented (I-04, I-05) (`3bcc1fa`). |
| 2026-10-20 | Spike 02 Part 2 in a Hyper-V Windows 11 VM: **NRPT rejected** (offline and VPN failures, I-37). ADR 0006 accepted (`49479cc`). VM moved from D: to E: after a disk-space scare (I-28). |
| 2026-10-20 | Docs set added: plan, progress, issues log, dev setup (`7040666`). |
| 2026-10-21 | **Phase 1 started.** I-38 decided (ADR 0008, `kiln-sys`). **P1-01 done:** `kiln-state` SQLite store, journal migration, shared journal contract tests, `kiln state info` (`f9c3f4b`). |
| 2026-10-21 | CI failed only on Windows: the ACL test's PowerShell `Get-Acl` check (I-40). Fixed by switching detection to `icacls /save`. |
| 2026-10-21 | **P1-02 done:** ADR 0009; Windows FFI in `kiln-sys::win`; new `kiln-helper` crate and binary (authenticated pipe protocol, fixed operations, hosts write policy); 28 new tests, 70 total. |
| 2026-10-21 | **P1-03 done:** `HostsBlockOp` (platform-neutral) + `HelperSession` (lazy UAC); helper protocol v2; `kiln hosts set/clear`, `kiln undo`; 12 new tests, 82 total. |
| 2026-10-21 | **I-42 manual end-to-end passed** on the dev machine: `kiln hosts set demo` (1 UAC prompt) → `demo.test` resolves → `kiln undo 1` (1 UAC prompt) → hosts file SHA-256 identical (`4387EA88…`), ACL identical, Herd's block untouched. |
| 2026-10-21 | **P1-05 done (Windows):** ADR 0010; `kiln-pki` (name-constrained root + 30-day intermediate, DPAPI-protected key); `kiln-sys::wincrypt`; `TrustCaOp`; `kiln ca init/info/trust`; 13 new tests, 95 total. |
| 2026-10-21 | **I-43 manual check passed:** `kiln ca init` → `kiln ca trust` (1 Windows dialog) → root in `CurrentUser\Root` (50 → 51) → `kiln undo 2` → back to the 50 baseline thumbprints. Fixed I-44 on the way: renames in `%APPDATA%` failed with os error 17; added `kiln_sys::rename_replace` and banned `std::fs::rename` via `clippy.toml`. |
| 2026-10-21 | **P1-06 done (Windows):** ADR 0011 (HTTP by default, HTTPS per site); new `kiln-web` crate (typed Caddy config, pinned release install, background process control); `sites` table; `kiln link/unlink/secure/unsecure/sites`, `kiln web …`, `kiln hosts sync`; 24 new tests, 119 total, plus a real-Caddy end-to-end test. Root cause of I-44 found: the Claude desktop app's MSIX AppData virtualization (I-45). Browser check left to the user from a normal terminal. |
| 2026-10-21 | **P1-06 browser check passed** (run by the user from a normal PowerShell): `http://hello.test:8080/` served over plain HTTP, `https://shop.test:8443/` shown as secure in Chrome with no warning, and `http://shop.test:8080/` redirected to HTTPS. Hosts block and trust undone afterwards. Confirms I-43 in Chrome and I-45 (fresh state outside the app container). |
| 2026-10-21 | **P1-07 done:** ADR 0012. A spike showed Caddy's admin endpoint works on a Unix socket on Windows. The admin endpoint now listens only on a per-user socket (I-20 resolved); `kiln-sys` gained `AF_UNIX` connect, and `kiln-web` an admin client with retry (I-46). Site changes reload live, and stop is graceful. 9 new tests, 128 total. Measured: a reload drops about 1 new connection per 3–7 reloads under saturating load, versus about 540 ms of refused connections per restart (I-47). The real-terminal check is left to the user (I-45: `AF_UNIX` is broken in the app container). |
| 2026-10-21 | **P1-07 live-reload check passed** (run by the user from a normal PowerShell): `kiln unsecure shop` and `kiln secure shop` each reloaded the running server, the PID was 21656 before and after, `admin.sock` existed, `netstat` showed nothing on :2019, `kiln web stop` stopped it, and hosts (#3) and trust (#4) were undone. |
| 2026-10-21 | **P1-08 done (Windows):** ADR 0013. New `kiln-fetch` (verified HTTPS downloads: digest first, OS trust store, cache) and `kiln-php` (windows.php.net index, latest-patch-only, safe extraction, php.ini defaults, start-up check); `php_versions` table; `kiln php available/install/list/remove`; `kiln web install` downloads Caddy. 20 new tests, 148 total. Real install of PHP 8.4.27 and download of Caddy 2.11.7 verified; fixed I-48 (body timeout) and I-49 (folder rename) on the way. |
| 2026-10-22 | **P1-09 done (Windows):** ADR 0014. New `kiln-supervisor` (separate binary; `pools.json` desired state; staggered recycle limits; respawn on the same port; crash = non-zero exit; kill-on-close job), `kiln-sys::background` shared helpers, PHP routes in the Caddy config (`php_fastcgi` expansion, `least_conn`, time-bounded retries, no passive checks). `kiln web start/stop/status` manage the pool; `kiln php default/workers` switch live. 19 new tests, 167 total; real end-to-end: 400 requests across about 30 recycling workers, 0 failures. Found I-50 (Caddy reload vs recycling, one request) and fixed I-51. |
| 2026-10-22 | **CI:** macOS moved to nightly + manual dispatch; Windows and Linux on every push (`c37bf8a`). The macOS job takes about 30 s but waited many minutes for a runner. |
| 2026-10-22 | **P1-10 done:** ADR 0015. New `kiln-sites` (document-root drivers for Laravel, Symfony, Drupal, Craft, Bedrock, WordPress, PHP, static; links + parked folders with precedence), `parked` table, `kiln park/unpark`, richer `kiln sites`, hosts sync covering parked sites. Valet considered, not used. 10 new tests, 177 total; the real Caddy+PHP test confirms a parked Laravel project never serves `.env`. |
| 2026-10-22 | **P1-08/09/10 checked by the user from a normal PowerShell:** `kiln php install 8.4` (33.7 MB, SHA-256 verified, `php -v` 8.4.27); `kiln park demo-sites` found `larademo` (laravel → `public`) and `phpdemo`; `hosts sync` (#5); `web start` brought up 4 php-cgi workers, all under `%LOCALAPPDATA%Kilnphp8.4.27`; in Chrome `phpdemo.test` served PHP 8.4.27 from different worker PIDs (16624, 2564), `/any/path` and `larademo.test/hello` went through the front controller, and `/artisan` wasn't served; `web stop` left no Kiln php-cgi running; unpark and `undo 5` cleaned up. |
| 2026-10-22 | **P1-11 done (Windows):** ADR 0016. `kiln isolate/unisolate` (pins per host, minor pins follow patches, fallback with warning), one php-cgi pool per version in use with untouched pools reused on change, new `kiln-runtime` (shared "which PHP" logic + `kiln-shim` binary as `php.exe`/`composer.exe`), `kiln which`, `kiln composer install` (SHA-256 verified), `kiln shims install` (journaled user-PATH prepend; undo keeps later edits). 15 new tests, 192 total; real checks with PHP 8.4.27 + 8.3.36 + Composer 2.10.3. |
| 2026-10-22 | **P1-11 checked by the user from a normal PowerShell:** installed PHP 8.3.36 + Composer 2.10.3 (verified); `larademo` pinned to 8.3 → browser and `php -v` showed 8.3.36, `phpdemo` 8.4.27; `web start` ran two pools; `unisolate`/`isolate` on the running server switched `larademo` without a restart while the 8.4 pool kept its ports (61726–61729); `shims install` (#7) showed Herd's `php.bat`/`composer.bat` being displaced, and in a new terminal `php`/`composer` followed each folder (`exit(7)` → 7); `undo 7` restored PATH (`where.exe php` → Herd's `php.bat` again); hosts `undo 6`. |
| 2026-10-22 | **P1-12 done:** ADR 0017. `kiln doctor` (read-only, fixes as commands, `--json`, exit 1 on failure); new `kiln-doctor` crate (pure rules); `kiln-sys` TCP listener owners, process parents, query-only process open. Detects the packaged-app container (I-45: the real path is `E:WindowsApps…` on this machine), ports held by other programs, PHP/pool/DNS/CA/shim problems, and explains Schannel revocation (I-12). 11 new tests, 203 total. |
| 2026-10-22 | **P1-12 checked by the user from a normal PowerShell:** idle: "normal terminal", ports 8080/8443 free, Caddy and PHP 8.3.36/8.4.27 found, and three accurate warnings (old demo links not in hosts, CA trust undone, `php` is Herd's). After `web start`: all four listeners reported as Kiln's web server (PID 15852), pool 8.4.27 with 4 workers listening. `--json` worked; exit code 0. |
| 2026-10-22 | **P1-13 done:** ADR 0018. `kiln history [--all]` (plain descriptions, times), `kiln undo` without a number (newest change in effect; clear refusal otherwise), `kiln uninstall [--dry-run|--keep-files|--yes]` and `kiln plan uninstall` (full plan: stop, undo newest first, delete Kiln's two folders with sizes, never-touched list; stops and deletes nothing if an undo fails; never deletes a folder holding a project; doesn't follow junctions). 9 new tests, 212 total, including a sandboxed real-binary uninstall. |
| 2026-10-22 | **P1-13 checked by the user from a normal PowerShell:** `hosts sync` (#8); `history` showed #8 in effect and `--all` all 8 operations (CA trust ×2, hosts ×5, PATH) with plain descriptions; `uninstall --dry-run` planned undo #8 and the deletion of `LocalKiln` (308.7 MB) and `RoamingKiln`; `undo` without a number undid #8 (1 UAC prompt), and a second `undo` reported nothing in effect; a **real `kiln uninstall`** deleted both Kiln folders and left the programs; `demo-sites` (projects) untouched. The user's machine now has no Kiln state; later manual checks start with `kiln php install` / `kiln web install`. |
| 2026-10-22 | **P1-14 done** (`2d1d787`, `0b7966e`): ADR 0019. New `kiln-coexist` crate (installed tools, port holders by program path, names other tools claim in the hosts file, free-port picking). `kiln web start` moves off ports held by others (80→8080, 443→8443) and says why, keeps chosen ports (`--auto-ports` to undo the choice); `kiln link`/`park` flag names shared with Herd; `kiln doctor` gains "Other tools". Found and fixed I-53 before release; the first Linux CI run failed on Windows path literals in one test (fixed with `Path::join`). 10 new tests, 222 total; CI green. Herd and everything of it left untouched. |
| 2026-10-22 | **P1-14 checked by the user from a normal PowerShell, with Herd running:** before any Kiln state, `doctor` showed only the missing database as a problem, plus "Other tools": Herd installed, its nginx (12 processes) on 127.0.0.1:80/:443, and `php` being Herd's `php.bat`. `web install` re-downloaded Caddy 2.11.7 (SHA-512 verified). `link herd-studio` printed the "also in the hosts file for Laravel Herd" note. `web start` said why and used 8080/8443. `doctor` then showed Kiln's server on 8080 and one warning for `herd-studio.test` with `http://herd-studio.test:8080/`. `web start --http-port 80` was refused, naming Herd and suggesting 8080 or `--auto-ports`. The next plain `web start` still used 8080. Herd was untouched. Found [I-54](issues.md#i-54): URLs printed by `link` before the first start said port 80. Fixed with `planned_port`; 223 tests. |
| 2026-10-22 | **P1-04 part a done** (`a80098e`, `16046fe`, `6eb9ebd`, and the `/proc` fix): ADR 0020. P1-04 split into parts a–d. Built the Ubuntu 24.04 Desktop test VM from Canonical's Hyper-V image (SHA-256 verified). Linux: `pkexec kiln-helper --stdio` with the shared protocol, `/etc/hosts` writes keeping xattrs, `hosts sync`/`undo`/`uninstall`, pinned Caddy `.tar.gz` releases, doctor resolver checks, port owners from `/proc`. Found I-55 (from the user's check) and I-56. 230 tests on Windows, 198 in the VM, CI green. |
| 2026-10-22 | **P1-04a checked by the user in the VM's own Terminal:** `kiln hosts sync` showed the plan, **one polkit password dialog**, recorded #2, and reloaded the server. `getent hosts hello.test` gave 127.0.0.1, and **Firefox in the VM loaded `http://hello.test:8080/`**. `kiln undo` used one more dialog, and the name was gone afterwards. `kiln doctor` showed nsswitch OK and systemd-resolved. Cancelling the dialog on a second `hosts sync` gave "approval was declined; nothing was changed". The doctor called Kiln's own port 8080 free: [I-55](issues.md#i-55), fixed and rechecked in the VM. |
| 2026-10-23 | **P1-04 part b done** (`7510533`, `1834c90`, `c2a30e2`, `c9720fe`): ADR 0021. Measured in the VM which stores Chrome, Firefox and curl read. Root key in the desktop keyring (Secret Service via zbus 6). `kiln ca trust` for every browser NSS database (`certutil`), `--system` for the system store through the helper (protocol v3, constrained-root check inside the helper). Doctor, uninstall and history cover it all. Found I-57 (from the user's check) and I-58. 243 tests on Windows, 213 in the VM, CI green. |
| 2026-10-23 | **P1-04b checked by the user in the VM's desktop:** `kiln ca init` put the root key **in the desktop keyring**. `hosts sync` (#6) and `ca trust --system` (#7–#9, Chrome, Firefox and the system store) each took **one polkit dialog**, and the doctor showed all three trusted. But curl, Chrome and Firefox rejected `https://hello.test:8443/`: [I-57](issues.md#i-57), stale site certificates from the replaced CA. Fixed and verified in the VM. `kiln uninstall` undid #9 → #6 with one dialog, **removed the key from the keyring**, and deleted both Kiln folders. |
| 2026-10-23 | **P1-04b rechecked by the user after the I-57 fix**, in the VM's desktop. `kiln ca info` showed the root key in the desktop keyring. `hosts sync` (#1) and `ca trust --system` (#2–#4) each took one polkit dialog. **curl** printed the page. The doctor showed Chrome's database, the Firefox snap profile and the system store all trusting the root. **Firefox** loaded `https://hello.test:8443/` with no warning, and **Chrome** showed "Connection is secure". |
| 2026-10-23 | **P1-04 part c done:** ADR 0022. Linux PHP: static-php-cli `common` builds of 8.2–8.5 (x86-64) with SHA-256 pinned in Kiln from two agreeing downloads, or the distribution's PHP via `--system`. Served by PHP-FPM masters under the supervisor (SIGTERM stop, parent-death signal), with per-site versions switched live. The `bulk` set was rejected for lacking `pdo_sqlite`. 247 tests on Windows, 218 in the VM. |
| 2026-10-23 | **P1-04 part d done, so P1-04 is complete:** ADR 0023. Linux shims are copies of `kiln-shim` (role from `argv[0]` first), put on PATH by Kiln's `env` script, sourced from a journaled marked block in each shell startup file (`env.shell_profile`). Verified in the VM: per-folder PHP, Composer, exit codes, one PATH entry, and byte-identical undo. 251 tests on Windows, 222 in the VM. **Linux now matches Windows for Phase 1; only P1-15 is left.** |
| 2026-10-23 | **P1-15 started** (`0d04c62`, `4103bd3`): ADR 0024. The Ubuntu scenario passed: 16 checks, 14 facts identical after uninstall. Found and fixed I-59 (uninstall with a locked keyring). The Windows test VM built unattended on the first try (I-36 fixed). Laravel Herd was installed in it and a `clean` checkpoint taken. |
| 2026-10-26 | **P1-15 done, so all 15 Phase 1 tasks are done.** The Windows scenario passed with Herd running: 20 checks, 14 facts identical after uninstall, and Herd restarted without affecting Kiln. Fixed I-60 (Windows: background processes inherited `kiln`'s output pipe). The test harness learned that certificate dialogs open behind focused windows, that a restored VM keeps a stale IP lease, and that the guest's resolution changes between boots. |
| 2026-10-26 | Phase 1 exit criterion reworded: uninstall is verified by scripted VM runs before each release, not by CI VMs (ADR 0024). Fixed I-61: `kiln php install` had failed on every version after windows.php.net started listing rebuilds as `8.4.27-1`. Stalled downloads now give up after a minute (I-48). CI runs the real-Caddy test on Windows and Linux (`a83c527`). |
| 2026-10-27 | **Phase 1 done.** The VM scenarios gained a real Laravel app, WordPress and a second PHP version. They found I-62: WordPress needs `mysqli`, so it is enabled on Windows. On Linux, no published static build had both `mysqli` and `pdo_sqlite`. ADR 0025: Kiln builds its own static PHP 8.2–8.5 in the new public repo `sameedkun/kiln-php` (release `2026-10-27`, licences included), pinned after two independent downloads and runs. Windows passed 29 checks, Ubuntu 28; uninstall left both machines as they were. |
| 2026-10-27 | **Phase 2 planned:** exit criteria and 11 tasks (P2-01 to P2-11) in plan.md. ADR 0026: `kilnd`, an optional per-user daemon that keeps the web stack running, renews the intermediate certificate and serves a JSON-RPC API over a per-user Unix socket. Autostart is journaled. Next: P2-01. |
| 2026-10-27 | **P2-01 done:** new `kiln-daemon` crate and `kilnd` binary (ADR 0026): JSON-RPC API over a per-user socket with `kiln.hello`, `daemon.status/shutdown`, `web.status` and events; a watchdog that restarts a web stack that exited on its own, with backoff; `kiln daemon start/stop/status/call`; a change lock for every changing `kiln` command; a non-inheritable `AF_UNIX` listener on Windows. VM scenarios: Windows 37 checks, Ubuntu 35, including killing Caddy and the daemon bringing it back. |
| 2026-10-27 | **P2-02 done:** `kiln daemon enable/disable`, a journaled autostart (Windows `Run` value, Linux XDG autostart entry; ADR 0026 §6 amended). Checked across real reboots in both VMs, Windows also after a hard reset. Fixed I-64 (flush `HKCU` after registry writes) and I-63 (piping `kiln` into `head` exits quietly). Scenarios: Windows 39 checks, Ubuntu 37. |
| 2026-10-28 | **P2-03 done:** `kiln ca renew [--force]`; `kilnd` checks the intermediate every 6 hours and renews it when fewer than 10 days are left. A running server restarts briefly to use it (ADR 0026 §2 amended: Caddy keeps old site certificates across a reload, I-57). API: `ca.status`, `ca.renew`; events `ca.renewed` and `ca.renewal_failed`. A renewal forced through the API passed in both VMs: Windows 42 checks, Ubuntu 40. |
| 2026-10-28 | **P2-04 done:** ADR 0027. A project's `kiln.toml` sets its name, HTTPS, aliases and PHP (and later Node) version, read live; an isolate pin still wins. `kiln import herd` turns Laravel Herd's `herd.yml` into `kiln.toml` and links the folder. Fixed I-65 (PHP limits now 512 MB, 60 s, 64 MB uploads on both systems). Scenarios: Windows 46 checks, Ubuntu 47. |
| 2026-10-28 | **P2-05 done:** ADR 0028. `kiln node available/install/list/remove/default` from nodejs.org, with `SHASUMS256.txt`'s OpenPGP signature checked against Node's release keys (new `kiln-node` crate; `ring` does the arithmetic, no new crates). `node`/`npm`/`npx`/`corepack` shims follow the nearest `kiln.toml`, `.nvmrc` or `.node-version`, and step aside to an existing Node while Kiln has none. Scenarios: Windows 52 checks (Herd's machine-wide Node stays first, as documented), Ubuntu 53, both building the Laravel app with `npm run build`. |
| 2026-10-29 | **P2-06 done:** ADR 0029. `kiln php update [minor]` installs the newest patch beside the current one and switches live; `kiln php rollback` goes back and removes it. Kiln now pins the previous patch of each line: on Linux from the new kiln-php release `2026-10-29` (the workflow builds exact patches on request), on Windows from windows.php.net's archives. Scenarios: Windows 56 checks, Ubuntu 57, each with a real update and rollback. |
| 2026-10-29 | **P2-07 done:** ADR 0030. `kiln php ext list/on/off [--php X]`: `php -m` says what is loaded; each toggle is one journaled line in the build's `php.ini` (`PhpExtOp`), undone byte for byte by `kiln undo`, checked after `on` and applied live by restarting that build's workers. `php update` carries toggles over; `rollback`/`remove` undo them first. Kiln's static Linux builds list everything as compiled in; a system PHP's `conf.d` modules are left to `phpdismod`. Scenarios: Windows 61 checks, Ubuntu 60. |
| 2026-10-30 | **P2-08 done:** ADR 0031. `kiln new <name> [--path] [--php] [--secure]` runs `composer create-project laravel/laravel` with Kiln's PHP and Composer (installing Composer if missing), then links the project as `<name>.test` (or secures it where a parked folder already serves it); `--php` is kept in the project's `kiln.toml`. Fixed I-66: nodejs.org's index now lists Node 27 alphas, which broke `kiln node install`; pre-releases are skipped. Scenarios: Windows 63 checks, Ubuntu 62. |
| 2026-10-30 | **P2-09 done:** ADR 0032. `kiln proxy <name> <target> [--secure]` serves `<name>.test` from a loopback dev server through Caddy, with the dev server's own `Host`, WebSocket upgrades for live reload, and HTTPS like any site; `kiln unproxy` removes it. Proxies have their own table (schema v6). Fixed I-67 (php.ini replace retried briefly on Windows) and I-69 (`kiln` now waits for Caddy's certificate before reporting a `--secure` change done); I-68 turned off the firewall prompt in the Windows test VM; I-70 logged (Node's 250 ms connect limit vs Bunny Fonts). Scenarios: Windows 66 checks, Ubuntu 65. |
| 2026-10-30 | **P2-10 done:** ADR 0033. `kiln ca init --tld <name>` chooses the development TLD (only `test`, `internal`, `example`, `invalid`), recorded as the `tld` setting that every command and the shims read; the root's own TLD always wins, and another TLD over an existing root is refused. Fixed I-71 (Caddy installed its own `local` root into the trust stores for a `.internal` site; now declared with `install_trust: false`) and I-72 (the first site change after `web start` restarted the server). Scenarios: Windows 71 checks, Ubuntu 72, each with a second stage under `.internal` and a second uninstall comparison. |
| 2026-10-31 | **P2-11 done, Phase 2 done:** ADR 0034. Each VM scenario now reboots after `kiln daemon enable` and checks that the login started `kilnd`, which brought the web server, PHP and the HTTPS sites back, before uninstall and the comparison; `npm` is checked on the project's Node; the renewal restart forced through the API is timed. That found I-73 (8.1 s on Windows): the restart after a CA change now restarts only Caddy, on a config validated while the old server serves (about 0.1 s; a client sees 0.67 s on Windows, 0.07 s on Ubuntu). Scenarios: Windows 80 checks, Ubuntu 80. Phase 2's exit criteria are met in both VMs. |
| 2026-10-31 | **Phase 3 planned:** exit criteria and 12 tasks (P3-01 to P3-12) in plan.md, for Windows and Linux. ADR 0035: services as per-user instances (several versions side by side) behind compiled-in providers, run by a second `kiln-supervisor`, loopback only, on their usual port or the next free one; development credentials; data never deleted without `--delete-data`; GPL services downloaded from the vendor; PostgreSQL built by Kiln for Linux; a spike decides Windows' cache (Garnet). macOS moves to a new Phase 4b (ADR 0007 amended): no Apple hardware to test on and no Developer account yet. Next: P3-01. |
| 2026-10-31 | **P3-01 done:** ADR 0036. `kiln service add/list/start/stop/restart/logs/remove` and `kiln services up/down`; instances in a `services` table (schema v7); a second `kiln-supervisor` that now runs programs too, stopped gracefully; the new `kiln-services` crate with contract tests for every provider; Mailpit 1.31.6 as the first provider, running as `kiln-mailpit` on loopback. Uninstall refuses while services hold data unless `--delete-data`. I-74 logged (GitHub downloads stalling mid-file). Scenarios: Windows 87 checks, Ubuntu 87. |
| 2026-11-01 | **P3-02 done:** spike 03. Garnet 2.2.3 on Windows passed 19 of 22 Laravel checks (Valkey control: 22 of 22). Its Lua scripts ignore `SELECT` (microsoft/garnet#2258, fix open), which breaks `Cache::add`, tag flushes and the rate limiter on Laravel's cache database. Using one database would pass but make `cache:clear` delete queued jobs, so it isn't done. Garnet also needs .NET 10, which Kiln would keep privately. ADR 0035 §8 amended: Windows gets Garnet once a release with the fix passes the spike; until then, no Windows cache (I-75). |
| 2026-11-01 | **P3-03 done:** ADR 0037. A busy service port names its holder (database, cache, mail and Docker programs recognized; a running system service of that kind when the holder can't be inspected); a start refuses a port another program took, and `kiln service port` moves the instance; stop and remove wait until the program has let go of its ports; doctor gains a Services area and lists other services and system services (`sc.exe`, `systemctl`). ADR 0034 §2 amended: Windows times the restart with bare TCP connects (397 ms; HTTP read 1,331 ms through Windows' connect retries). Scenarios: Windows 92 checks, Ubuntu 92. |
| 2026-11-02 | **P3-04 done (Windows):** ADR 0038. MySQL 8.4/9.7 and MariaDB 11.8/12.3 from their vendors (MySQL pins after checking Oracle's GPG signatures); whole archives unpacked without the extras, the server hard-linked under a Kiln name; a loopback-only config; root for 127.0.0.1 and ::1 at first start; stop waits for the pid file to go; `kiln db`. I-74 fixed: downloads resume. Windows VM: 99 checks. Linux unit-tested; its VM run stopped as Linux goes on hold. |
| 2026-11-02 | **Phase 3 re-planned:** ADR 0039. Windows first; Linux on hold (its code keeps building and passing unit tests; its services will run as rootless Podman containers, like Lerd, when it resumes). The Windows catalog follows Herd Pro: PostgreSQL, Redis, MongoDB, Meilisearch, RustFS, Reverb, plus phpMyAdmin and Adminer; MinIO publishes source only now. Integration tests move from local VMs to GitHub Actions' Windows runners (P3-13); Herd coexistence is checked by hand before releases. Tasks P3-13 to P3-16 added. Next: P3-13. |
| 2026-11-02 | **P3-13 done:** the Windows services scenario runs on `windows-latest` on every push to `main` (`.github/workflows/scenario.yml`, `tests/ci/windows-services.ps1`, reusing the VM's `lib.ps1` and `snapshot.ps1`). Mailpit with SMTP, a second instance moving ports, a squatter refused and named by `service start` and `doctor`, MySQL 8.4 and MariaDB 11.8 side by side on loopback with `kiln db`, restart and clean stop, uninstall refused then `--delete-data`, and the machine identical before and after. Green on the first run in about 5 minutes (Windows Server 2025). Ports are read from Kiln's output, since a runner may have its own services. The snapshot now tolerates a missing `Run` key. Next: P3-05 PostgreSQL. |
| 2026-11-02 | **P3-05 done:** PostgreSQL on Windows ([ADR 0040](adr/0040-postgresql.md)). EDB's 18.6 and 17.11 builds, pinned by Kiln's own SHA-256 since EDB publishes none, keeping about 140 MB of each 960 MB archive (pgAdmin, Stack Builder, docs and headers left out). `initdb` with `--auth=trust` (loopback lines only), UTF-8 and the C locale; superuser `postgres`; Kiln's `kiln.cnf` includes `initdb`'s config and sets `listen_addresses='127.0.0.1'` and the port; `pg_ctl stop -m fast`; `kiln db` opens `psql`. PostgreSQL refuses admin rights, so the services supervisor now starts with a restricted token (Administrators and Power Users deny-only, the user in its default DACL), as `pg_ctl` does: every service runs with least rights, elevated or not ([I-76](issues.md#i-76)). Providers gain `ready()`: PostgreSQL is ready when `postmaster.pid` says so, not when its port opens ([I-78](issues.md#i-78)). A daemon test race fixed ([I-77](issues.md#i-77)). The CI scenario (elevated runner) now has 24 checks, green. Next: P3-06 Redis. |
| 2026-11-02 | **P3-06 done:** Redis on Windows ([ADR 0041](adr/0041-redis.md)). `zkteco-home/redis-windows` was rejected: its binaries are committed with no source for the Windows port and no build workflow, and are labelled MIT though Redis 8 is RSALv2/SSPLv1/AGPLv3. Kiln uses `redis-windows/redis-windows`' MSYS2 builds instead: upstream tags built by a public workflow, digests matching GitHub's. Redis 8.10.3 and 8.8.3, downloaded at the user's request and not redistributed; relative paths in a Kiln-written config ([I-80](issues.md#i-80)); `redis-cli shutdown` saves; `kiln db redis-8.10 [n]`. The supervisor now opens program logs for writing at the end, not append-only, which MSYS2 programs couldn't write through ([I-79](issues.md#i-79)). CI checks databases 0 and 1, a Lua script in database 1 (Garnet's I-75 case), data across a restart and a clean shutdown: 31 checks, green. Laravel's own cache, session and queue checks move to P3-08 with `.env` wiring. Next: P3-14 (Meilisearch, RustFS, MongoDB). |
| 2026-11-02 | **P3-14 done:** Meilisearch, RustFS and MongoDB on Windows ([ADR 0042](adr/0042-meilisearch-rustfs-mongodb.md)). Meilisearch 1.56.1 (Community Edition, development mode, no analytics); RustFS 1.0.4 (both addresses pinned to 127.0.0.1, as its defaults listen everywhere; relative volume, as it splits paths at spaces; credentials `rustfsadmin`); MongoDB 9.0.4 and 8.0.34 (SSPL, from MongoDB at the user's request; debug symbols, mongos and installers left out; 256 MB WiredTiger cache). Providers gain companion archives: MongoDB brings `mongosh` for its clean shutdown (`mongod --shutdown` is Linux-only) and `kiln db`, kept inside the instance folder and with telemetry and update checks off. Single-file installs now stream to disk, and downloads may be up to 2 GB ([I-81](issues.md#i-81)). CI round trips: Meilisearch index and search, S3 bucket and object over signed requests, MongoDB through `kiln db` and a clean shutdown: 45 checks, green. Windows now has Herd Pro's services except Reverb (P3-16). Next: P3-15 (phpMyAdmin and Adminer). |
| 2026-11-03 | **P3-15 done:** phpMyAdmin and Adminer as Kiln sites ([ADR 0043](adr/0043-phpmyadmin-and-adminer.md)). `kiln tool add phpmyadmin|adminer` downloads phpMyAdmin 5.2.3 (its published SHA-256) or Adminer 6.2.0 (GitHub's digest) into `<local data>/tools`, writes Kiln's config beside it and links it as `pma.test` or `adminer.test`; `kiln tool remove` undoes it. Both read `tools/servers.json`, which the CLI rewrites after every service change, so they always list the current instances: phpMyAdmin logs in to each MySQL and MariaDB instance as root, and a small Adminer plugin offers MySQL, MariaDB and PostgreSQL instances by name and logs in without a password (Adminer's CSRF token stays). No PHP pin: CI runs both on PHP 8.5 and fails on any warning or deprecation. Fixed on the way: a failed `servers.json` write blocked service commands ([I-82](issues.md#i-82)); uninstall kept Kiln's folder because a tool's site looked like a project ([I-83](issues.md#i-83)). CI: 52 checks, green. Next: P3-07 (Mailpit at `mail.test`, `MAIL_*` wiring). |
| 2026-11-03 | **P3-07 done:** Mailpit's inbox at `mailpit.test` ([ADR 0044](adr/0044-service-web-uis.md)), the full name instead of the planned `mail.test`, at the user's request. Providers can name a web UI (a site and a port role); `kiln service add` serves it as a proxy site, over HTTPS once Kiln's CA is set up, and never takes over an existing name (a second Mailpit is told how to proxy it by hand). The site follows `kiln service port` and goes with `kiln service remove`; a proxy the user pointed elsewhere is left alone. `MAIL_*` wiring moves to P3-08 with the other `.env` keys. CI: the inbox and its API through Kiln's web server, and again after a port change: 54 checks, green. Next: P3-08 (`.env` wiring). |
| 2026-11-03 | **P3-08 done:** `.env` wiring ([ADR 0045](adr/0045-env-wiring.md)). `kiln env use <instance>` shows each key's old and new value, then sets the provider's keys as a journaled operation: databases (`mariadb` falls back to `mysql` for Laravel 10 and earlier), Redis (with `REDIS_CLIENT=predis`, as Kiln's Windows PHP has no phpredis; `--cache`, `--session`, `--queue` choose it as Laravel's drivers), Mailpit, Meilisearch, RustFS (`AWS_*`) and MongoDB. Keys are edited where they are: in place, by uncommenting Laravel's `# DB_HOST=` examples, or after their group; line endings and every other byte stay. `kiln undo` writes the old bytes back if the file is untouched since, stops if it was edited, and with `--force` sets back only Kiln's keys. A database instance gets the project's database, made through its client. `kiln new --db mysql|mariadb|pgsql|<instance>` wires a new project and migrates it. Uninstall leaves projects' `.env` alone and lists them, since an edited `.env` would otherwise stop it (ADR 0018 amended). CI: `kiln new --db mysql-8.4`, spike 03's Laravel checks on Kiln's Redis with `failed_jobs` in MySQL, a mail into Mailpit, byte-exact undo, and the wiring kept by uninstall: 63 checks, green on the first run. Next: P3-09 (`[services]` in `kiln.toml`). |
| 2026-11-03 | **P3-09 done:** project services ([ADR 0046](adr/0046-project-services.md)). `kiln.toml` gains `[services]` (`mysql = "8.4"`, `redis = "*"`, or `{ version, port }`, in the file's order; the `toml` crate's `preserve_order` is on). `kiln services up` in such a project resolves each release (asked, else its major line, else the newest, saying so), reuses an instance of that series or adds one, starts them and wires the `.env` with `kiln env use`, the first database only. Outside a project it starts every instance, as before. `kiln import herd` carries `herd.yml`'s services over as Kiln's kinds (`postgresql` → `postgres`, `minio` → `rustfs`), keeping each version's line and fixed ports, dropping `${…}` placeholders with a note; this finishes ADR 0027. CI imports a `herd.yml` in Herd's documented shape and brings it up: MySQL 8.0 → 8.4 reused, Redis 7.0 → the newest, MinIO → RustFS, MariaDB 12.3 added but not wired: 65 checks, green on the first run. Next: P3-16 (Reverb). |
| 2026-11-03 | **P3-16 done:** Laravel Reverb ([ADR 0047](adr/0047-reverb.md)), the first service that runs in a project. Providers gain `runs_in_project()` (no releases) and `project_launch(project, php, ports)`; the contract tests check those on their own terms. State schema v8 adds the instance's project folder. `kiln service add reverb [--project]` names the instance after the site (`reverb-shop`), takes the version from `composer.lock`, and runs `php artisan reverb:start --host=127.0.0.1 --port=<port>` with the PHP Kiln picks for that folder, under the services supervisor (without admin rights, restarted on a crash, skipped with a note if the project can't run). `kiln env use reverb-shop` wires its own project: `BROADCAST_CONNECTION=reverb`, `REVERB_SERVER_*` and `REVERB_HOST/PORT/SCHEME` on 127.0.0.1, never the app's keys. `[services]` and `kiln import herd` take `reverb`. Found on the way: Reverb needs `composer require laravel/reverb -W` on Laravel 13 ([I-84](issues.md#i-84)). CI: a WebSocket handshake, a signed broadcast from Laravel, a restart: 71 checks, green. Next: P3-10 (`kilnd` and services). |
| 2026-11-04 | **Test VMs deleted** at the user's request: `kiln-win11`, `kiln-ubuntu` and `kiln-spike02` (about 124 GB on E:). Tests run on GitHub Actions (P3-13); Herd coexistence and the certificate dialog are checked by hand before a release on a developer machine with Herd. ADR 0039 amended, ADR 0024 and `dev-setup.md` updated; the VM scripts stay for rebuilding one. |
| 2026-11-11 | **P3-10 done:** `kilnd` and services ([ADR 0048](adr/0048-kilnd-and-services.md)). The watchdog checks the services supervisor on each pass, with its own backoff: a stale PID file (a crash or a reboot) makes it run `kiln services resume`, a new hidden command that starts the supervisor again with the instances that should run and leaves stopped ones stopped; restarts are logged, counted and published as `services.repaired`. The API gains `services.status` (supervisor and instances, read from Kiln's state) and `service.start/stop/restart` (the name is checked against the state first, then the CLI does it). `kiln daemon status` shows how many services answer and how many restarts the daemon made. Also: `rusqlite` 0.41 for RUSTSEC-2026-0459 in the bundled SQLite ([I-85](issues.md#i-85)). CI kills the services supervisor and the daemon brings all 12 instances back: 75 checks, green. Next: P3-11 (data safety). |
| 2026-11-11 | **P3-11 done:** data safety ([ADR 0049](adr/0049-data-safety.md)). `kiln db dump <instance> [database] [--output]` writes portable SQL with the service's own tool (`mysqldump`/`mariadb-dump` with a consistent snapshot, routines, events and triggers; `pg_dump --no-owner` for one database, `pg_dumpall` for the server), never over an existing file; `kiln db restore <instance> <file> [database]` loads it through the client, making the database if missing, with `psql` stopping at the first error. `kiln db <instance>` still opens the client. `kiln uninstall --keep-data` (exclusive with `--delete-data`) copies each data folder to `~/Kiln data (<date>)/<instance>` after the services stop and before anything is undone, checked by size; a failed copy stops uninstall with nothing changed. CI dumps the Laravel app's MySQL database and restores it under a new name with the same rows, does the same on PostgreSQL, and uninstalls with `--keep-data`: 82 checks, green on the first run. Next: P3-12, Phase 3's exit run. |
| 2026-11-12 | **P3-12 done: Phase 3 is complete.** The CI scenario now covers every exit criterion: the Laravel app migrates and serves pages on MySQL, MariaDB and PostgreSQL (a page load writes its database session); `https://mailpit.test` is checked against Kiln's own root; services keep running through `kiln web stop`; a simulated reboot (daemon and services supervisor gone, the daemon started as at login) brings all 12 instances back; and the run happens twice, ending with `--delete-data` and with `--keep-data`: 89 checks each, green on the first run. The by-hand part, `tests/manual/herd-check.ps1`, ran on the developer's own machine next to a running Laravel Herd (nginx on 80 and 443): Kiln took other ports and named Herd, served an HTTPS site with a certificate Windows trusted, ran Mailpit and Redis; Herd's six listening ports and a Herd site's answer were unchanged during the run and after; uninstall removed the same certificate it had added (thumbprint checked in both Windows prompts), and the machine matched its snapshot (21 facts). Next: Phase 4 (the GUI). |
| 2026-11-12 | **Phase 4 planned** (Windows only, at the user's request): [ADR 0050](adr/0050-desktop-app.md), a Tauri tray app over `kilnd`'s API that keeps running when its window is closed; 14 tasks (P4-01 to P4-14). WhoDB added as a data viewer beside phpMyAdmin and Adminer, after a spike: its server binds every network interface and its Windows release is a desktop app. Next: P4-01 (the API) and P4-02 (the visual design, with the user). |
| 2026-11-12 | **P4-02 started:** [ADR 0051](adr/0051-desktop-visual-design.md), the visual design the user chose: glass only for what floats (sidebar, page header, dialogs, menus, tray popup) over Kiln's own painted backdrop, not Mica; ink primary actions and an ember brand colour, so it doesn't look templated; tray left click opens the window and right click a glass popup, as in Herd; "start in the tray". [The mockup](design/desktop-mockup.html) (home page and tray popup, light and dark, transparency off) is with the user for review. |
| 2026-11-12 | **P4-02 done:** the user approved [the mockup](design/desktop-mockup.html) after two fixes it asked for (the selected page lost its colour with transparency off; content peeked round the page header). `apps/desktop` (frontend only; Tauri in P4-03): every design value in `tokens.css`, Tailwind 4 reading them, one glass recipe, `setAppearance` as the one place that sets theme and transparency, and the base components (title bar, sidebar with a sliding selection, page with a floating header, notice, rows, buttons, status, switch, text field, menu, dialog, toast, tray popup) in a design gallery. Measured contrast moved five colours from the mockup; stop and start became filled icons. CI job `desktop`: types, 26 unit tests (contrast in 4 appearances), build with no network calls, `npm audit`, axe in Edge in 4 appearances plus high contrast. |
| 2026-11-12 | **P4-15 done** ([ADR 0052](adr/0052-phase-4-screens-and-scope.md)): after the user compared the gallery with Lerd's dashboard, every page is drawn in the design gallery and can be clicked through: Home, Sites (by parked folder, link, proxy), a site's page (Overview with PHP, Node, HTTPS, workers and services; Requests with timing and the slowest requests; Logs; `.env`), Services by category with the catalog, PHP with updates and extensions, Node, Logs, History, Settings (the PC's health, Kiln's footprint, updates, AI assistants). New components: tabs, filter chips, select, meter, log view, bar chart, setting row. Phase 4 grows by P4-16 to P4-19 (footprint, updates, request timing, MCP server); worktrees, snapshots, Tinker, LAN sharing, plugins and themes go to Phase 5. The gallery's checks cover every screen and tab in light and dark (26 browser checks). |
| 2026-11-12 | **P4-01 done** ([ADR 0053](adr/0053-api-v2-and-json-output.md)), in four pushed slices: (1) `kiln --json` and `--confirmed`: every `println!`/`eprintln!` in `kiln-cli` goes through `out.rs`, so in JSON mode standard output is JSON Lines (`note`, `warning`, `progress` about every 2%, `preview` from the operations' own previews, `confirm`) ending in exactly one `result` or `error`; a declined confirmation ends with `needs_confirmation` and exit 3; Composer and artisan output under `kiln new` is forwarded as notes; the database client refuses JSON mode. (2) Read commands give `data`: `sites`, `php list/available/ext list`, `node list/available`, `service list`, `history`, `doctor`, and the new `kiln service catalog`. (3) `kilnd` API version 2: the read methods run `kiln --json` (2-minute limit); `jobs.start` (allow-list of change commands, `preview` only for the seven that ask before changing anything, reserved flags refused) runs the CLI on its own thread and sends `job.event`, `job.finished` and `state.changed`; `jobs.get`/`jobs.list` keep the newest 20 jobs and 1,000 events each; every request is answered on its own thread. (4) Scenario: `--json sites`, `--json undo` stopping with exit 3, four read methods, and a preview job, an apply job and refused jobs: all pass in both uninstall modes. A unit test caught the job store keeping one finished job too many (pruning moved to finishing). Not yet checked: UAC and certificate prompts from jobs (ADR 0053 §5, by hand before P4-06). |
| 2026-11-13 | **P4-03 built** ([ADR 0054](adr/0054-desktop-app-shell.md)): `apps/desktop/src-tauri`, a Tauri 2.12 project outside the workspace (Linux CI can't build Tauri), building `kiln-desktop.exe` next to `kiln.exe`. The bridge opens one `kilnd` connection per call and follows events on a thread of its own, starting `kilnd` if it's missing and refusing an API older than 2. Main window (frameless, Kiln's title bar, close hides it, a one-time "Kiln keeps running" dialog), tray (left click: window; right click: the popup, placed by a pure function tested for every taskbar edge and a secondary monitor; a click that hid it doesn't reopen it), single instance, the tray icon's state from the services, a native menu if the popup can't open. WebView2's profile and `app.json` live in Kiln's folders; uninstall stops the app before the daemon. Home and the popup read `sites.list` and `services.list`, start and stop services as jobs, and undo through a preview dialog; other pages say which task connects them. `kiln app enable|disable` writes the one `Kiln` login item (`"…kiln-desktop.exe" --background`); previews and History now name what it starts. `cargo deny` for the app: five MPL-2.0 crates through Tauri allowed by name, Windows targets only. **CI couldn't run** ([I-91](issues.md#i-91)): everything was checked locally. Waiting for the by-hand check. |
| 2026-11-13 | **P4-03 done: the by-hand check** on the user's machine (`tests/manual/app-check.md`, release build). Passed: the window opens on Home with mailpit-1 running; the tray icon; left click; right click opens the popup above the icon, and a second right click, a click elsewhere and Esc close it; stopping and starting from the popup and from Home; close to tray with the one-time dialog; a second start shows the open window; Quit leaves the daemon and Mailpit running; Snap Layouts on the maximise button work; light and dark follow Windows; "Start Kiln when I sign in" shows the Run value in its preview, and `kiln daemon status` then says the app starts; `ca trust` as a job brought up Windows' certificate prompt; uninstall stopped the app first, then the daemon and the services, and left no folders. Fixed from it: Home didn't list proxies (mailpit.test) and said "1 proxies"; a service showed its first port by name (Mailpit's web page, :8025), now its main port (`main_port` in `kiln --json service list`); the page stopped at 980 px in a maximised window; the preview dialog showed the preview run's own "Nothing was changed."; "When Kiln starts" is now a switch, "Start in the tray", as in Herd. Not seen yet: the app starting in the tray after signing out and in, and transparency off (P4-14). The "Starting Kiln's daemon…" banner didn't show because the daemon was up before the page asked. |
| 2026-11-13 | **The repository is public** (I-91): Actions minutes are free; the Scenario now runs only when what it tests changes, and nightly. The first CI run since then passed except the app's `cargo deny` step (`--config` must come before `check`; fixed) and one Scenario mode (I-92). |
| 2026-11-13 | **P4-04 built** ([ADR 0055](adr/0055-sites-php-node-pages.md)): the Sites page (by parked folder, links, proxies; a filter; Add a site: link a folder or park one through Windows' folder dialog, proxy to a port; HTTPS on or off; unlink, unpark and remove a proxy after a confirmation), a site's page (its PHP picked from the installed versions or the default, HTTPS, its Node and why, where it is, adding it to the hosts file through the preview dialog, unlink), the PHP page (versions, the default, which sites use each, make default, update, remove; install from windows.php.net with a progress bar; extensions on and off per version) and the Node page (the same, from nodejs.org). `kiln --json sites` adds each site's folder, framework version and Node. Names and proxy targets typed in the app are checked before they reach a job. Fixed on the way: RustFS counted as ready before its access control loaded (I-92). Waiting for the user's look. |
| 2026-11-13 | **P4-04 done** after the user's look: linking a project worked (Laravel 12.56 detected, PHP 8.4, its page). Fixed: the "Add a site" menu wrapped "Park a folder of projects…" (menus now size to their items); the rows' ⋯ button sat on the edge (rows have right padding); a site's HTTPS switch failed silently without Kiln's certificate authority (the page now says so and offers "Set up HTTPS": `ca init`, then `ca trust` through its preview). `target/debug` (16.6 GB of build cache) cleared at the user's request, `target/release` kept. |
| 2026-11-13 | **P4-05 built** ([ADR 0056](adr/0056-services-page.md)): the Services page (by kind with filter chips; start, stop, restart, the web page, the log, ports, wiring a site through the `env use` preview, dump and restore through Windows' save and open dialogs, browsing in phpMyAdmin or Adminer or adding them, remove keeping the data unless ticked; "Add a service" from the catalog with a progress bar, Reverb into a chosen Laravel site). A site's page lists the services its `.env` points at and its `.env` (secrets hidden until shown, Kiln's keys tagged). CLI: `kiln --json service list` adds `used_by` (from each site's `.env`), `web` and `databases`; `service logs` as data; new `kiln env show`. API: `services.logs` (names checked) and `env.show` (only the folder of one of Kiln's sites). Scenario: shop.test uses mysql-8.4, Mailpit's page, `env show` hides APP_KEY and marks DB_PORT as Kiln's, and the daemon refuses another folder. Waiting for the user's look. |
| 2026-11-13 | P4-05's CI and Scenario passed (both uninstall modes), with the new checks: shop.test uses mysql-8.4, Mailpit's page, `env show` hides APP_KEY and marks DB_PORT as Kiln's, the daemon refuses another folder. |
| 2026-11-13 | **P4-06 built** ([ADR 0057](adr/0057-first-run-onboarding.md)): `kiln setup` (and `setup.status`) reports what's set up from the doctor's facts (web server, PHP and Composer, Node, Kiln's CA and its trust, sites missing from the hosts file, shims on PATH, the login item, `ready`). The app's onboarding walks eight steps below the title bar, skipping what's done: install and start the web server; pick and install PHP (and Composer) with a progress bar; make and trust Kiln's CA through the preview; park or link projects, then the hosts file through its preview; the shims on PATH and starting at sign-in, each through its preview; a summary. It opens on its own when Kiln isn't ready unless dismissed ("Not now", kept in `app.json`), and from Settings ("Set up Kiln"). The Scenario checks `kiln setup` on the runner. Waiting for the user's run. |
| 2026-11-13 | **The user's run of P4-04 to P4-06**, with Herd running beside Kiln. Explained: Herd holds ports 80 and 443, so Kiln serves on 8080 and 8443; a name without the port reaches Herd ("Site not found"); `mailpit.test` didn't resolve because it wasn't in the hosts file (the onboarding's Projects step or `kiln hosts sync` adds it). Fixed: opening a site whose name isn't in the hosts file now offers `hosts sync` through its preview, everywhere a site opens (the app's `open_site` refuses with a marked error); menus and toasts sit on Kiln's solid surface (glass doesn't blur inside the scrolling page, so the row below showed through a menu); the onboarding's heading is "Set up" and its lists have bullets; a site's page has tabs (Overview, `.env`), Logs and Requests to join with P4-08 and P4-18; switching a site's PHP says "Switching…" while the other version's workers start. Planned: P4-20, PECL extensions (phpredis), after a spike for verified Windows builds. |
| 2026-11-13 | **Kiln stayed on 8080 after Herd quit** ([I-93](issues.md#i-93)): a port Kiln picked now moves back to 80 and 443 once they're free; a port the user chose never moves. The user says P4-05 and P4-06 look good, and asks to build the rest of Phase 4 and test it together at the end. |
| 2026-11-13 | **P4-07 built** ([ADR 0058](adr/0058-history-doctor-settings.md)): `kiln settings` (and `settings.get`) reads the TLD, the web server's ports with who picked them, and PHP's workers. The app's History page groups changes by day with Undo through its preview and a Show undone switch; the Doctor page shows `kiln doctor`'s findings by area, problems first, each with its fix; Settings gains Kiln's section: the ports (Let Kiln pick, or two ports, applied by stopping and starting the web server), PHP workers, the TLD (shown). The Scenario checks `kiln settings`. |
| 2026-11-13 | **P4-08 built** ([ADR 0059](adr/0059-log-viewer.md)): `kiln logs` lists every log Kiln knows of (its daemon, the web server, PHP's errors and workers, each service's, each Laravel site's newest `storage/logs` file) and `kiln logs <id>` shows one's last lines; through the API, `logs.sources`, and `logs.tail`, which the daemon reads itself by byte offset (complete lines only, `reset` when the file rolled) and only for a log `kiln logs` lists. The app's Logs page follows the chosen log about once a second, with level filters, Find, and staying at the newest line unless scrolled up; lines are read into time, level and text for Caddy, Laravel (stack traces joined), PHP, Kiln, Redis and ISO-timestamped logs. A site's page has a Logs tab with its own log. The Scenario follows the daemon's log and checks a path isn't accepted. |
| 2026-11-13 | **Review of P4-07 and P4-08** (a second reading of the code): the ports dialog sat inside the settings list, and a refused start on new ports left every site down (it now starts again where it was); a log line longer than one read stalled a follow. Fixed, with render tests for the real History, Doctor, Logs and Settings pages (the gallery only covers its mock screens). |
| 2026-11-13 | **P4-09 built** ([ADR 0060](adr/0060-dev-processes.md)): `queue` (`php artisan queue:listen`), `scheduler` (`php artisan schedule:work`) and `vite` (the project's `node_modules/vite`, on 127.0.0.1 and port 5173 or the next free, `--strictPort`) run in a project like Reverb, kept up by the services supervisor. Providers say what they run on (PHP or Node) and read the project's version, or refuse naming `composer install` or `npm install`. A process may listen on nothing (port 0, counted running with the supervisor). Each program gets its own nested kill-on-close job on Windows, so stopping it ends its children. A stopped Vite's `public/hot` is removed when it names that instance. Through the API, `service add` of these kinds must name a Kiln site's folder. A site's page gets a Dev processes section; the Services page groups them. The Scenario runs a dispatched job on the queue worker, checks no queue process is left after a stop, runs the scheduler and checks Vite's refusal. |
| 2026-11-13 | **P4-09 on CI: two races, fixed.** The Scenario ran a dispatched job on the queue worker, but found no queue process right after `service add` and one still there right after `service stop`: a process on no port can't be waited for by its port. The supervisor now logs `<name> :0 started|stopped` for them, and `service add`, `stop` and `remove` wait for those lines. Also from review: the API's `--project` check now finds the folder anywhere among the arguments and covers `services up`; the Scenario checks the queue isn't `sync` and the job shows in the worker's log, and that the instance's folder equals the site's; I-94 records that a crash-looping port-less process still shows "Running". |
| 2026-11-13 | **P4-10 built** ([ADR 0061](adr/0061-xdebug.md)): `kiln php xdebug on|off [--php X.Y]`. Xdebug 3.5.3's NTS x64 builds for PHP 8.2 to 8.5 are pinned (SHA-256 from xdebug.org; CI downloads all four and checks them), fetched into Kiln's own folder when asked, and proven to load before anything changes. A PHP with Xdebug on gets a debug worker (`<version>+xdebug`, one php-cgi with the PHP's own `php.ini` plus `xdebug.mode=debug`, `start_with_request=trigger`, client 127.0.0.1:9003, JIT off), and Caddy sends a `*.php` request there only when it carries the `XDEBUG_SESSION`/`XDEBUG_TRIGGER` cookie or an `XDEBUG_*` query trigger. The PHP page's menu turns it on and off. The Scenario checks plain without a trigger, debug with the cookie and the query, Xdebug's init packet on 9003, and nothing left after off. |
| 2026-11-13 | **P4-11 built** ([ADR 0062](adr/0062-dump-capture.md)): the collector is Symfony VarDumper's own dump server (MIT, in every Laravel project). A new dev-process kind, `dumps`, runs `var-dump-server --host=127.0.0.1:<port> --format=cli` in the project; `kiln env use dumps-<site>` sets `VAR_DUMPER_FORMAT=server` and `VAR_DUMPER_SERVER`; each dump lands in its log, shown on the Logs page and a new Dumps tab on the site's page. Starting it in the app asks for the `.env` change through its preview. The Scenario checks a route's `dump()` leaves the page and reaches the server's log. |
| 2026-11-14 | **P4-09 to P4-11 on CI.** The routing of Xdebug worked first time (no trigger: plain workers; the cookie or the query: the debug worker), and so did the queue worker, the scheduler and dump capture. Fixed in the Scenario itself: the pin check now downloads with curl (Windows PowerShell rejects xdebug.org's response line), `php list`'s compact JSON is parsed, the editor-listener check quotes its Cookie header for Start-Process, and the queue process and a retired debug worker are polled for. WhoDB (P4-12) waits: its spike means running a third-party desktop app on the user's PC to watch its network use, which is the user's call. |
| 2026-11-14 | **P4-16 built** ([ADR 0063](adr/0063-footprint.md)): `kiln footprint` (and `footprint.get`) groups Kiln's processes by what they are (found by where their program is) with memory and CPU, and sizes Kiln's folders; `kiln cache clear` empties the download cache. `kiln-sys` gains a process list with names and a process's memory and CPU time. Settings shows both, with "Clear the download cache" asking first. |
| 2026-11-14 | **P4-17 built** ([ADR 0064](adr/0064-updates.md)): `kiln updates` (and `updates.check`) lists each installed PHP against windows.php.net's newest patch, and Kiln against its newest GitHub release only when `kiln updates check-kiln on` (off by default). The PHP page tags versions with a patch available; Settings has the GitHub switch and opens the releases page (a fixed address). |
| 2026-11-14 | **P4-18 built** ([ADR 0065](adr/0065-request-timing.md)): Caddy writes an access log (JSON, `access.log`, rolled like `caddy.log`, which no longer gets those lines); `kiln requests [site]` (and `requests.get`, which takes a site's name only) gives each site's count, failures, median, slowest 5% and ten slowest requests. A site's page has a Requests tab; the Logs page lists "Web server (requests)". The real-Caddy test now checks a request lands in the access log with its host, status and duration. |
| 2026-11-14 | **P4-19 built** ([ADR 0066](adr/0066-mcp-server.md)): `kiln mcp` is an MCP server on standard input and output (`initialize`, `ping`, `tools/list`, `tools/call`). Its tools read through `kiln --json`: sites, services, logs, request timing, history, the doctor. With `kiln mcp allow-changes on` (off by default) it also offers starting, stopping and restarting services and undoing an operation, each the same command the user would run, with its arguments checked so none becomes an option. It doesn't hold Kiln's change lock while it serves. Settings has an AI assistants section with the command to add and the switch. The Scenario drives a session: reads, a refused restart, then an allowed one. |
| 2026-11-14 | **I-96 seen once**: in one of the two Scenario jobs for P4-18, Mailpit still answered after its supervisor was killed, and the services then didn't come back; the other job and every other run passed. The crash and reboot checks now print which process held the port and both logs, for the next time. |
| 2026-11-14 | **P4-20 built** ([ADR 0067](adr/0067-pecl-extensions.md)): phpredis 6.3.0's Windows builds for PHP 8.2 to 8.5 come from downloads.php.net, which publishes no checksums, so a new manual workflow ("Pin downloads") computed their SHA-256 on a fresh runner, and the Scenario checks them again. `kiln php ext add redis` downloads and checks the build, puts `php_redis.dll` in that PHP's `ext` folder and turns it on (journaled, undoable); `php update` carries it over. The PHP page offers "Add phpredis". |
| 2026-11-14 | **P4-13 built**: the CI desktop job builds `kiln` and `kilnd` beside the built app and runs it end to end: Playwright attaches to the app's WebView2 through its debugging port, waits for "Kiln is running" (the app started `kilnd` through `kiln`), sees the first-run onboarding and leaves it, then opens Sites, Settings (its `.test` and the assistants switch, read through `kilnd`) and Doctor. With the frontend's unit and render tests, the gallery's accessibility checks in Edge, and the Scenario's API checks against a real `kilnd`, every layer runs on CI. `kiln mcp` now skips a byte-order mark, which Windows PowerShell puts before piped text. |
| 2026-11-14 | **The user's look at Phase 4, and Phase 4c.** WhoDB (P4-12) dropped at the user's request; pgAdmin comes on request instead (P4C-07). The user asked for Kiln to be as complete on Windows as Lerd is on Linux: fifteen tasks planned as Phase 4c. **P4C-01 built**, from what the user hit: `kiln daemon stop` said the web server keeps running when it wasn't; installs now send `step` lines after the download (unpacking, checking it runs, setting up its data folder, starting), and the app shows a change that takes a moment in a toast that stays and follows those steps and the download; a second click on a change that is still running (adding Adminer, say) no longer starts it again; "used by" lists two sites and how many more; a site's log opens on its newest `laravel*.log` rather than the newest of any name (`browser.log`), and its page lists the other files in `storage/logs` to switch to; artisan's own lines (`  INFO  Processing jobs…`, a job's `…… 12ms DONE`) read properly in the log viewer; adding a site, a parked folder, a proxy, a tool or a service with a web page offers the hosts file at once when a name is missing from it (writing it still needs Windows' administrator prompt, so it's offered, not done). |
| 2026-11-14 | **[I-97](issues.md#i-97) fixed:** the built app's end-to-end run on CI caught several `kiln` processes setting up a fresh state database at once ("table settings already exists"); each migration step now takes the write lock before reading the version, and the setup retries on "database is locked". |
| 2026-11-14 | **P4C-02 built** ([ADR 0068](adr/0068-service-pages.md)): each service has its own page, opened from its name on the Services page: its version, port and state in the header with Start/Stop and its web page; tabs for Overview (its ports, what starts it, the sites that use it), Databases for MySQL, MariaDB and PostgreSQL (each database's size and the sites whose `.env` names it; create one; dump one; delete one after typing its name, with "Dump it first" beside), Logs (followed live, switching between a service's files), `.env` (what `kiln env use` writes) and Tools (wire a site, change a port, dump, restore, phpMyAdmin or Adminer, restart, remove). New in the CLI: `kiln db list`, `kiln db create` and `kiln db drop` (asks first; names are checked strictly since they go into SQL); in kilnd, `services.databases`. A queue worker's flaky Scenario check now waits for its `DONE` line. |
| 2026-11-14 | **P4C-03 built** ([ADR 0069](adr/0069-site-processes-and-logs.md)): a site's Logs tab chooses between "App" (its `storage/logs` files) and each of its processes ("Queue worker", "Queue worker 2", "Scheduler", "Vite", "Dumps"); a process's Log button opens that tab rather than the Logs page. The queue worker's row shows how many workers run, with − and + (up to 8): each extra worker is a queue instance of the same project named `queue-<site>-2`, `-3` and so on, its own program in the supervisor with its own log; Start and Stop act on all of them. |
| 2026-11-14 | **P4C-04 built**: `kiln --json sites` names each site's framework (`framework`): the driver, refined where one serves several (a Laravel app built on Statamic is `statamic`, with Statamic's version); the app shows a mark beside each site and on its page: Kiln's own two letters on a tint per framework (Lv, St, Sf, Dr, Cr, Bd, Wp, Php, Ht for static HTML), never a framework's logo, which is its owner's mark. The Scenario's queue check now counts `queue:listen` processes as an array: one process came back as a single object, which made the earlier failure look like a lost worker. |
| 2026-11-14 | **P4C-05 built**: a site's Overview opens with "At a glance": the last 24 hours' requests, median, slowest 5% and failures; a chart of requests by hour with failing hours in red; how many answered 2xx, 3xx, 4xx and 5xx; its Git branch; the services it uses and how many of its processes run. `kiln requests` now gives each site `hours`, `failing_hours` and `statuses`; `kiln --json sites` gives `git_branch`, read from `.git/HEAD` (a worktree's `.git` file is followed; a detached HEAD shows its commit) without running Git. |
| 2026-11-14 | **P4C-06 built** ([ADR 0070](adr/0070-new-site-templates.md)): `kiln new <name> --template laravel|react|vue|livewire|symfony|bedrock|empty`; the packages are a fixed table, the starter kits' front end is built once with Kiln's Node (`npm install`, `npm run build` through `npm-cli.js`), `--db` is refused for non-Laravel templates before anything is made, and an empty site is a folder with a first page. The app's "Add a site" menu has "New site from a template…" (name, template with what each gives, folder defaulting to a parked one, PHP, database for Laravel, HTTPS); the working toast now also follows a command's own lines, such as Composer's. |
| 2026-11-14 | **P4C-07 built** ([ADR 0071](adr/0071-pgadmin-on-request.md)): the PostgreSQL 18.6 zip Kiln pins holds pgAdmin 9.18 with an embedded Python 3.13 (its table of contents read by HTTP range requests: 777 MB unpacked, 384 of them the desktop shell). `kiln service add pgadmin` unpacks only its Python and web app (about 340 MB) from that same download, and runs it through a launcher Kiln writes before each start: desktop mode on 127.0.0.1 and its port, every data path in its own folder (`APPDATA` pointed there too, so another pgAdmin's settings are untouched), no update check, Kiln's PostgreSQL tools for backup and restore, and Kiln's PostgreSQL instances loaded from a `servers.json` Kiln writes. It's served as `pgadmin.test`; PostgreSQL's page offers "Add pgAdmin…" under Tools, never by default. Also fixed: the site-at-a-glance render test raced its three reads on CI. |
| 2026-11-14 | **P4C-07 on CI:** pgAdmin ran first time in both Scenario jobs (its page at `pgadmin.test` in about 76 s, loopback only, Kiln's servers loaded, `%APPDATA%\pgAdmin` untouched, removed cleanly); a unit test had assumed `.exe` and failed on Linux. **P4C-08 built** ([ADR 0072](adr/0072-phpredis-by-default.md)): `kiln php install` adds phpredis to a new PHP it has a build for, journaled like `php ext add redis`; `--without-redis` skips it, a failure is only a note, and `php update` carries the old version's choice instead. The app's PHP install dialog says so. |
| 2026-11-14 | **P4C-09 built** ([ADR 0073](adr/0073-stripe-webhooks.md)): "Stripe webhooks" joins a Laravel site's dev processes: the Stripe CLI 1.55.11 (Apache-2.0, pinned by GitHub's digest and Stripe's own checksums file) runs `stripe listen --forward-to <APP_URL>/stripe/webhook`, kept up by Kiln. The key is the project's `STRIPE_SECRET`, read from its `.env` at each start into the process's environment only; a project without it, or without `APP_URL`, is refused. It's the first project process with a program of its own (`Runtime::Own`), downloaded when added. |
| 2026-11-14 | **P4C-09 on CI:** with a fake key `stripe listen` exits and is restarted, so the Scenario once read an empty command line; it now catches one run's, and always removes the listener (a crash-looping one had failed the later service counts). **P4C-10 built** ([ADR 0074](adr/0074-site-groups.md)): `kiln group <site> [<name>]` puts a site in a group or takes it out (a label in Kiln's settings, not journaled); `kiln --json sites` gives each site's `group`; the Sites page shows a section per group above the parked and linked ones, each site's menu has "Put in a group…", and finding a site matches its group. |
| 2026-11-14 | **P4C-11 built** ([ADR 0075](adr/0075-git-branches-and-worktrees.md)): `kiln git branches <site>` (also `git.branches` in kilnd), `kiln git switch <site> <branch>` (only on a clean tree; never forced, stashed or discarded), `kiln git worktree add <site> <branch> [--new]` (a worktree beside the project, linked as `<branch>.<site>`) and `kiln git worktree remove` (unlinked, then `git worktree remove` without `--force`), all through the user's own Git with branch names checked by Git's `check-ref-format`. The site's Overview has a Git section: switch branch (off with uncommitted changes, saying why), its worktrees and their sites, "New worktree…". |
| 2026-11-14 | **[I-98](issues.md#i-98) fixed:** the built app's first-run onboarding asked `setup.status` once and dropped a failure; it now asks again. **P4C-12, tunnels** ([ADR 0076](adr/0076-sharing-sites.md)): `kiln share <site>` runs a Cloudflare quick tunnel (cloudflared 2026.11.0, Apache-2.0, pinned) as one of the site's processes, forwarding to Kiln's server on loopback with the site's name as the host (over HTTPS for a secure site), and prints its `https://….trycloudflare.com` address; `--stop` ends it. cloudflared gets Kiln's own empty config, so a user's own tunnel config never applies. The site's Overview has Sharing: asked for in words (anyone with the address can open it), then the address with Copy and Stop sharing. LAN sharing is next, as its own change. |
| 2026-11-14 | **Tunnels on CI:** a real quick tunnel served the shop through `trycloudflare.com` in both Scenario jobs (about 12 s), nothing new listening. **The user's answers** for the rest of Phase 4c: LAN sharing per site, opt-in; both OpenSearch and Elasticsearch; a CI spike for names without the hosts file. **P4C-12, LAN sharing** ([ADR 0076](adr/0076-sharing-sites.md) §4): `kiln share <site> --lan` serves that one site on this PC's private network address and a port of its own (8101 up) to any host name, until `--lan --stop`; a public address is refused. Each share is its own server in the web config, the only listeners beyond loopback (a test keeps all others on loopback); Windows' firewall prompt is the consent, Kiln adds no rule. The site's Sharing section has "Share on the network…", asked in words. |
| 2026-11-14 | **LAN sharing on CI:** one listener on the runner's private address served the shop and went with `--stop`, in both jobs. **P4C-13 built** ([ADR 0077](adr/0077-search-engines.md)): OpenSearch 3.9.0 and Elasticsearch 9.5.6 as service kinds, from their Windows zips (their launchers and `jvm.options` read by range request; SHA-256 pins computed by the pin workflow, the vendors' SHA-512 checked by CI). Each runs its bundled Java under a Kiln name with `-E` settings (loopback, its HTTP and transport ports, its folders, single node), security off, a 512 MB heap and its own config folder. A workflow of their own ("Search engines") starts each, indexes and finds a document, and checks loopback and removal. |
| 2026-11-14 | **P4C-13 on CI:** both engines pass their own workflow: OpenSearch (needed its temp folder made with the instance) healthy in about 2 minutes, Elasticsearch in about 1.5, each on loopback only, a document indexed and found, removed with no JVM left; the workflow sends request bodies through a file, as Windows PowerShell strips quotes from native arguments. **P4C-14, the spike** begins, on a throwaway runner only (`spike-dns.yml`): a resolver on 127.0.0.1:53 for `.test` and one Name Resolution Policy rule, checked with `Resolve-DnsName`, getaddrinfo and curl, then removed. |
| 2026-11-14 | **P4C-14 spike passed** ([ADR 0078](adr/0078-names-without-the-hosts-file.md), proposed): on a throwaway runner, a resolver on 127.0.0.1:53 and one NRPT rule for `.test` made `Resolve-DnsName`, getaddrinfo and curl reach any `.test` name, other names still used the usual DNS, and removing the rule undid it. Building it into Kiln (kilnd answering `.test`, the rule through the helper, journaled) waits for the user's approval. |
| 2026-11-14 | **P4C-15 built** ([ADR 0079](adr/0079-snapshots-and-tinker.md)): `kiln db snapshot` keeps a dump in the instance's `snapshots` folder, `kiln db snapshots` lists them (`services.snapshots`), `kiln db rollback` empties the database and loads one after asking, keeping the state before as a snapshot too, and takes only a name from the list. `kiln tinker <site> <code>` runs `php artisan tinker --execute` in a Laravel site with its PHP. The app has a camera button and a Snapshots list on a service's Databases tab, and a Tinker tab on Laravel sites. |
| 2026-11-15 | **The user's second run, and Phase 4d.** Found and fixed: pgAdmin crash-looped without `libpq` ([I-99](issues.md#i-99); CI's system PostgreSQL hid it), and had no page after its failed first start; progress toasts showed under a dialog's backdrop (dialogs are the browser's top layer: toasts now join it while a dialog is open); select labels sat beside their fields; the new-site dialog listed starter kits as frameworks; snapshots had a camera button on each row; Git's "dubious ownership" showed raw (now explained, with `kiln git trust`, asked first); a WordPress site got Laravel's `key:generate` advice. Built: framework icons (Simple Icons, CC0); RustFS's console as `rustfs.test`; WordPress from wordpress.org with its database and `wp-config.php` (ADR 0070 amended); "Use a service…" on a site's page. The user approved ADR 0078 (names without the hosts file) and shared Lerd's source (MIT) for ideas. |
| 2026-11-15 | **Phase 4d finished, Phase 4e begun.** Names without the hosts file built (ADR 0078 accepted): `kiln dns on|off|status`, Settings → Site names, the setting following the rule on undo and uninstall. CI found RustFS's console redirecting to its bare port ([I-100](issues.md#i-100): proxy sites now make such redirects relative) and History naming the rule by its kind ([I-101](issues.md#i-101)). Lerd's source read for ideas; Phase 4e planned (12 tasks). P4E-01 built: `kiln init` (ADR 0080). |
| 2026-11-15 | **P4E-02 built** ([ADR 0081](adr/0081-site-doctor.md)): `kiln doctor <site or folder>` checks one project: PHP against `composer.json` (a small reader for Composer's constraints) and its `ext-*`, `.env` against `.env.example`, keys set twice, `APP_KEY`, `APP_URL`, `vendor/` and `node_modules/` (and lock files newer than them), the storage link, the database on Kiln's instance (made? running?), Redis and mail, and one `GET /` (HTTPS against Kiln's root only), with the last `laravel.log` error on a 5xx. Never a key's value. Fixes Kiln can run carry their arguments: the site page's **Check** tab runs `init` and `env use` through their preview, the rest after asking. `site.doctor` in the API. Laravel reads the last of a repeated key, Kiln's `.env` reader the first ([I-102](issues.md#i-102)). The Scenario runs it on the clone before `kiln init` (exit 1, pointing at init) and after (exit 0, answers 200). |
| 2026-11-15 | **P4E-02 on CI** (Scenario green in both jobs), with a follow-up: keys only in `.env` noted, static sites need no PHP, another package manager named, `env use` prefers a running instance, mailpit.test asked over HTTPS. **P4E-03 built** ([ADR 0082](adr/0082-wordpress-config.md)): `kiln env use` on a WordPress site sets `DB_NAME`, `DB_USER`, `DB_PASSWORD` and `DB_HOST` (with the port) in `wp-config.php`, or `WP_REDIS_HOST`/`WP_REDIS_PORT` for Redis, through a new journaled operation (`project.php.defines`): the first `define` edited in place, commented lines left alone, a missing one above "stop editing", undo byte for byte (`--force` only where Kiln's value remains). Bedrock's `.env` gets WordPress's names. The app's wiring dialog says which file changes and drops Laravel's Redis switches for WordPress. The Scenario moves the WordPress site to a second database and undoes it. |
| 2026-11-15 | **P4E-03 on CI** (green, both jobs; a review first made an expression in `wp-config.php` stop the preview, and strings and comments are told apart). **P4E-04 built** ([ADR 0083](adr/0083-extra-site-names.md)): `kiln domain add/remove/list` gives a site other names, kept in Kiln's state (`sites.domains`), never in the project, and served exactly as `kiln.toml` aliases (same folder, PHP, HTTPS; a name already a site is refused, or skipped with a warning if it became one). The sites JSON marks them (`domain`) and lists each main site's names with where they're kept. `kiln secure` and `unsecure` swap `APP_URL`'s scheme and port when it names the site itself (a journaled `.env` change, its undo number printed); another address is left alone. The site page has **Other names** with Add (then the hosts-file offer) and Remove. The Scenario serves a page under an added name, and checks `APP_URL` both ways and left alone on another address. |
| 2026-11-15 | **P4E-04 follow-up** (from a review): `unlink` forgets the site's names, the doctor checks an extra name's `APP_URL` against its main site, the app's HTTPS switch says `APP_URL` follows. **P4E-05 built** ([ADR 0084](adr/0084-site-commands.md)): `kiln run <site> <command>` runs `artisan`, Kiln's Composer or a `vendor/bin` tool with the site's PHP in its folder, nothing else. On a terminal it has the console; with `--json` its lines stream as notes, `--no-interaction` is added, and a non-zero exit fails it. What it starts is in a kill-on-close job, so the new `jobs.stop` (only for `kiln run` jobs: others could stop half-way through a change) ends the whole tree. `kiln run --list` and `site.commands` give the scripts, tools and suggested buttons (tests, Pint, PHPStan, migrations, routes). The site page has a **Commands** tab with those buttons, a command field, streaming output and Stop. The Scenario runs `artisan about`, refuses `php`, fails a failing command, and stops a 300-second tinker job through the API with its php gone. |
| 2026-11-15 | **P4E-05 follow-up** (from a review): `kiln run` takes no lock and runs only PHP tools from `vendor/bin`, lines are read even when not UTF-8, a tool's own `--json` passes the allow-list, the tests button warns when `phpunit.xml` names no test database, the Commands tab survives tab switches and follows a run still going. **P4E-06 built** ([ADR 0085](adr/0085-open-in-editor.md)): Kiln finds VS Code, Cursor, PhpStorm (newest JetBrains folder first), Zed and Sublime Text in their usual places or on `PATH` (a `.cmd` shim only leads to the `.exe` beside it; no shell runs). `kiln editor` lists them, `kiln editor use <id|auto>` chooses; `kiln code [<site>] [--goto file:line]` opens the site or a file inside its folder (resolved, so `..` can't leave it). The site page has "Open in <editor>", Settings has the choice (`editor.get`), and `file.php:42` or `file.php(42)` in a site's logs opens there. The Scenario uses a stand-in `zed.exe` on `PATH`. |
| 2026-11-15 | **P4E-07 built** ([ADR 0086](adr/0086-automatic-snapshots.md)): Kiln snapshots a site's database (on one of its running instances, found by `DB_PORT`) before `kiln git switch`, before `kiln run … artisan migrate*` (not `migrate:status`), `db:wipe` or `db:seed`, before `kiln db drop` (nothing dropped if it fails) and before a rollback; `snapshots.auto` turns the first three off. Automatic snapshots are named with their reason (`--before-migrate`, `--daily`…), only they are pruned to `snapshots.keep` per database (10), and `kiln db keep` keeps one past it. With `snapshots.daily` on, kilnd runs `kiln db snapshot-due` hourly on its own thread: a daily snapshot of each database a site uses whose newest is a day old. `kiln db snapshot-settings` (the read `snapshots.settings`); the service page shows each snapshot's kind with Keep, Settings → Snapshots has the three settings. The Scenario checks migrations, the limit, keep, a drop and off. |
| 2026-11-15 | **P4E-08 built** ([ADR 0087](adr/0087-notifications.md)): kilnd collects notifications on a 4-second loop of its own: a running Mailpit's count going up (its API on loopback; the first look sets the count), a program the services supervisor logs as failed or unable to start (once per program in ten minutes), and an API job of 20 s or more when it ends. It keeps the newest 50 in `notifications.json`, publishes each as `notification`, and answers `notifications.list` and `notifications.clear`. The app's Rust side shows each as a Windows toast under the app's identifier (the `windows` crate Tauri already links, COM joined through a new safe `kiln-sys` wrapper; XML escaped), which Windows shows for an installed Kiln; Settings → Notifications turns toasts off. A Notifications page lists them with an unread count in the sidebar. The Scenario sends a mail, runs a 21-second job, and clears the list. |
| 2026-11-15 | **P4E-09 built** ([ADR 0088](adr/0088-xdebug-modes.md)): `kiln php xdebug mode debug,profile,trace` chooses what the debug worker runs on a trigger (`xdebug.modes`, applied by rewriting its `php.ini` and reloading); profiles and traces go to Kiln's `xdebug\output` (`cachegrind.out.%t.%R`, `trace.%t.%R`). `kiln php xdebug status` (the read `xdebug.status`) and `clear`. `kiln run` loads the pinned Xdebug with `xdebug.mode=coverage` for a run with a `--coverage…` option only, fetching it first if needed. The PHP page's Debugging section has the three modes and the files. kilnd's plain reads moved into a table (`plain_read`). The Scenario profiles a triggered request, clears it, and runs `phpunit --coverage-text` through `kiln run`. |
| 2026-11-15 | **P4E-10 built** ([ADR 0089](adr/0089-editing-config-files.md)): `kiln config show|save|backups|restore` on `php:<version>` (its `php.ini`), `env:<site>` (its `.env`) and `service:<instance>` (a new `custom.cnf` that MySQL and MariaDB read before Kiln's settings, so Kiln's port and folders win; `initdb`'s `postgresql.conf` for PostgreSQL). Each save shows up to 20 changed lines, is checked first (PHP starts cleanly with the new php.ini; every `.env` line is a comment or `KEY=value` with closed quotes; a service restarts and goes back to the last good file if its port doesn't answer within 30 s), keeps the old version as a backup (10 per target), then applies (PHP workers restart). The app stages the text with kilnd (`config.stage`, ≤ 1 MB, never on a command line) and runs the save through its preview; editors on the PHP page (Edit php.ini), the `.env` tab and MySQL/MariaDB/PostgreSQL pages, with Restore from backups. The Scenario saves and restores `.env` byte for byte, refuses a broken `.env` and php.ini, sets `max_connections` on MySQL and rolls back a bad option. |
| 2026-11-15 | **P4E-11 built** ([ADR 0090](adr/0090-service-updates.md)): an instance on an older patch than the one Kiln pins for its series has an update (never another series, never a downgrade; none for project processes). `kiln service updates` (the read `services.updates`) lists them; `kiln service update <name>… | --all` shows old → new, asks, installs the new patch's binaries (checked, proven to run), snapshots a running database's site databases (`before-update`), stops, switches the record's version, starts and waits up to 60 s for the port, going back to the old version if it doesn't come up; the previous version is remembered for `kiln service rollback`. The Services page shows a notice with Update all; a service's page has Update to / Back to. The Scenario checks the listing and that update and rollback do nothing when there's nothing to do (a real update needs a newer Kiln pin). |
| 2026-11-15 | **P4E-08 and P4E-09 on CI:** CI green; the Scenario failed two checks of its own making: PowerShell passed `debug,profile` as two arguments (the Scenario now quotes it, and `kiln php xdebug mode` takes the modes as one word or several), and the notifications check ran after the Scenario had stopped kilnd (it now starts kilnd, waits for the notifier's first look, and stops it after). **P4E-12 built** ([ADR 0091](adr/0091-database-servers-kiln-doesnt-run.md)): `kiln service attach <mysql|mariadb|postgres> --port … [--user --password --bin --name]` records a server Kiln doesn't run, after checking its port answers and its databases list with that login; it's kept in `services.external` and becomes a record with version `external` wherever Kiln looks a service up, so `env use` (its login in `DB_USERNAME`/`DB_PASSWORD`), `db list/create/dump/restore/drop` and snapshots work on it. `InstanceDirs` gained an optional login: MySQL and PostgreSQL tools log in as that user with the password in `MYSQL_PWD`/`PGPASSWORD`, never on a command line (the app stages it like config text, `--password-staged`). start/stop/restart/port/remove refuse it; the supervisor, automatic and daily snapshots never see it; `service list` shows it as external; `detach` forgets it. The Services page lists it without start/stop, with Attach a server… and Detach. The Scenario hand-starts a MariaDB on 3399 from Kiln's binaries, attaches it, makes, lists, dumps and snapshots a database, sees stop refused and a wrong login refused, and detaches. **Phase 4e built.** |
| 2026-11-15 | **Fixes from CI and a review of P4E-08 to P4E-12:**<br>• Every `kiln` command overflowed its debug build's 1 MB main-thread stack ([I-103](issues.md#i-103)); `main` now runs Kiln on a 16 MB thread.<br>• The web server routes `XDEBUG_TRIGGER`, `XDEBUG_PROFILE` and `XDEBUG_TRACE` to the debug worker, since `XDEBUG_SESSION` starts debugging only.<br>• The API refuses `config save --from` and `service attach --password/--bin`.<br>• An attached server can't be edited by `kiln config`, and the service page hides Start, Stop and Edit settings for it.<br>• The MySQL rollback waits for the port before reporting.<br>• A stopped run is notified as "Stopped".<br>• `config show/backups`, `service updates` and `php xdebug status` take no change lock.<br>• An unsaved config edit survives a refused save.<br>• The Scenario uses the installed PHP's version, saves and restores a good php.ini, and cleans up the attached server's folder ([I-104](issues.md#i-104)). |
| 2026-11-15 | **Phase 4e green on CI** (f824e26, CI and both Scenario jobs), after three last fixes: `kiln php xdebug mode` restarts the debug workers (their php.ini path is unchanged, so the pool looked the same), MySQL's database count is read past a client warning (MariaDB 11's TLS notice against the attached server), and a MySQL settings save is checked with `mysqld --validate-config`, every service having to stay up a few seconds after its restart. Next: the user builds and tests Phase 4e. |
| 2026-12-07 | **Phase 4f started** from the user's third run (18 points, [handoff](handoff-2026-12-07.md)). P4F-01: the dev harness, the app's real pages against a fake kilnd (`11e52da`). P4F-02: site names automatic, no hosts question that changes nothing (`5b8200e`). P4F-03/04: progress in one place, no toasts over dialogs, list previews, layout fixes, processes that really run (`3c0772a`). Lockfiles for RUSTSEC-2026-0592, -0594, -0649, -0650 (`a715c77`, `9e73327`). |
| 2026-12-07 | [ADR 0092](adr/0092-process-logs-and-folders.md): process logs bounded, dev processes apart from services, a data folder for services. §1 built: the services supervisor reads each program's output from pipes into a log rotated at 10 MB (two older files kept), the stop command's too, and waits up to 2 s for a stopped program's last lines; its own logs rotate when it starts. (`e339775`) |
| 2026-12-07 | ADR 0092 §2–4: the log viewer drops a column nothing fills (a queue worker's lines have no level), opens the log's folder (`open_log_folder`, the path looked up through kilnd) and names `<log>.1` when there is one; dev processes in `%LOCALAPPDATA%\Kiln\processes\<name>\`, an existing one moved there while it isn't running; the Services page lists services only, the Logs page groups "Dev processes". (`a9a38ec`) |
| 2026-12-07 | ADR 0092 §5: `kiln service data-folder [<folder>|--default]` (a full local path Kiln can write to, checked when set) and Settings → Services; a new service is made in `<folder>/<name>` and its record keeps the folder (state schema v9, `data_root`), so updates, rollbacks, remove and uninstall find it there; existing ones stay put. §6, moving an existing instance, waits for the user. (`2a903d1`) |
| 2026-12-07 | ADR 0092 after review: a status left by a supervisor that died (a reboot, a kill) no longer counts its programs as running, so a process on no port isn't shown running then, and existing dev processes do move to `processes`; a service whose folder can't be written is skipped, not fatal to the others; Home and the tray count services only. (`bab8bf4`) |
| 2026-12-07 | Add a service says where the new one goes, with Change… for that one service (`kiln service add … --data-folder`), as the user asked. |
| 2026-12-21 | **Nightly CI green again** ([I-105](issues.md#i-105)): serde 1.0.229 was yanked, so both lockfiles move to 1.0.230; the Scenario's Redis client no longer races `Start-Process -Wait`. Next: a stability push before more features. |
| 2026-12-21 | **The user's fourth run** (Phase 4f confirmed) and **Phase 4g** ([plan](plan.md#phase-4g-from-the-users-fourth-run-windows-stability-first)): new sites on HTTPS once Kiln's CA is trusted (a typed alias "refused to connect" on a plain-HTTP site); `env use` never makes a database in a preview, and the app shows no dialog for a change of nothing; `REDIS_CLIENT=phpredis` when the site's PHP loads it; the doctor knows Kiln answers names; `kiln service add --stopped`, so a stopped queue's new worker stays stopped; RustFS's console sign-in on its page; a Clear button and "Failed (exit code 1)." in Commands; a failed dialog stays open, long toasts wrap; onboarding's HTTPS button says "Working…"; the version select keeps its width. |
| 2026-12-21 | **The user's fifth run** (Phase 4g confirmed) and **Phase 4h** ([plan](plan.md#phase-4h-from-the-users-fifth-run-windows)): opening the app starts a stopped web server, and Home and Sites say when it's stopped, with Start; the Doctor runs its Kiln fixes (Fix), and another PHP or Node first on PATH is a note; `.env` previews list only keys that change; RustFS's console signs in at rustfs.test (its proxy keeps the name as `Host`, [I-107](issues.md#i-107)); one toast for starting a queue's workers. The Scenario's Laravel SCAN check works under phpredis ([I-106](issues.md#i-106)). |
| 2026-12-22 | **The last open bugs before the release build.** [I-102](issues.md#i-102): a key set twice in `.env` is read and set at its last line, as Laravel reads it. [I-94](issues.md#i-94): a process that keeps crashing says so (`kiln service list`, and the app's 'Keeps crashing' or '1 of 2 keep crashing') and points at its log. Left open: I-96 (seen once, waits for its diagnostics) and I-75 (upstream Garnet). Next: the release build and installer, then the Phase 4 exit run (P4-14). |
| 2026-12-22 | **A Windows installer** ([ADR 0093](adr/0093-windows-release-and-installer.md)), version 0.1.0: a per-user Setup.exe from `scripts/release.ps1`; `kiln shutdown`, which also stops another copy of Kiln, so an install takes over from a debug build; upgrades stop Kiln and bring its services back; the uninstaller asks: programs only, or everything (with a copy of the data); `kiln path on`, run on a fresh install, puts `kiln` in every terminal. CI installs, upgrades and uninstalls it on a clean runner, and a tag makes a draft release. The README no longer says Phase 0. Next: the user installs it, then the Phase 4 exit run (P4-14). |
| 2026-12-22 | **Stripe webhooks start** ([I-108](issues.md#i-108)): `stripe listen` gets `--all-snapshot`, which the pinned CLI requires; it had ended at once for everyone, and its check passed or failed by luck. |
| 2026-12-22 | **The exit run (P4-14), first part**, on the installed 0.1.0: the restart, Quit, a reinstall over a running Kiln, the uninstaller's question and Windows' appearance settings pass. Found and fixed for 0.1.1: the tray stayed on "not running" after a restart ([I-109](issues.md#i-109)); a site without CSS after `composer dev` ended ([I-110](issues.md#i-110)); a snapshot rolled back on MySQL 9.7 left the database empty ([I-112](issues.md#i-112)). Open: Windows ends the services at shutdown ([I-111](issues.md#i-111)). `tests/manual/exit-check.ps1` makes a project for the rest. |
| 2026-12-22 | **The exit run, second part**, on 0.1.1: the upgrade over 0.1.0 asks nothing, the tray is right after a restart, the test project's page, Dumps and Logs work, and Stripe stays running with a real test key. **0.1.2:** services close by themselves when Windows shuts down, and no more php-cgi error boxes ([ADR 0094](adr/0094-when-windows-shuts-down.md), [I-111](issues.md#i-111)). Confirmed at a real restart of the user's PC: MySQL "Shutdown complete" and no recovery at the next start, Redis saved and loaded all 84 keys, 2.9 s in all, no error box, everything back. **P4-14 is done.** |
| 2026-12-22 | **Getting 0.1.2 ready to publish.** The README is a user guide now (install, first run, everyday tasks, commands, troubleshooting, uninstall), with pictures of the app from sample projects (`npm run screenshots`). The libraries of Dependabot's #15 and #4 are in. Taking the pictures showed two layout faults, both fixed: bars with a time label sat higher than their neighbours in "Requests by hour", and History's rows were twice as tall as their text because Undo took a line of its own. |
| 2026-12-24 | **Kiln 0.1.2 is public**, and its winget package is ready ([ADR 0095](adr/0095-winget.md)): `scripts/winget.ps1` writes it from the release, `winget.yml` installs it on a clean runner. Sending it to Microsoft waits for the user. |
| 2026-12-24 | **In-app updates** ([ADR 0096](adr/0096-in-app-updates.md)): Settings → Updates and `kiln updates install` download the newest release, check it with Kiln's own key and hand over to its setup. The setup now copes with Kiln programs in use and renews the shims. Works from 0.1.3 on. |
| 2026-12-24 | **MySQL's binary log is off by default** ([I-114](issues.md#i-114)), in 0.1.3: it kept a copy of every write for 30 days. A service's own settings turn it on. |
| 2026-12-24 | phpMyAdmin and Adminer are listed under "Proxies and tools" in the app, not as linked projects (the user's report); pgAdmin, a service behind a proxy, already was. In 0.1.3. |
| 2026-12-24 | **Seven ways to lose data closed** ([I-115](issues.md#i-115) to [I-121](issues.md#i-121)), found by reviewing the code before building on it: a restore over a live database asks and keeps a snapshot; uninstall stops when it can't read its own record, and counts snapshots as data; database changes hold the change lock; a service never takes over a folder that isn't one; an update snapshots every database. `tests/databases.rs` checks restores on a real, throwaway MySQL. |
| 2026-12-24 | **`kiln migrate`** ([ADR 0097](adr/0097-copying-databases.md)): `scan` lists other tools' database servers, DBngin's stopped ones too; `databases` copies them into Kiln's and compares every row. A new crate, `kiln-migrate`, holds what needs no server. Checked on real MySQL 9.7 servers by `tests/databases.rs`; MariaDB and PostgreSQL by the Scenario. A guide: [moving-databases.md](guides/moving-databases.md). The app's pages for it are next. |
| 2026-12-24 | **A worktree no longer takes its project's other names** ([I-122](issues.md#i-122)): `admin.test` stays with `shop.test`. |
| 2026-12-25 | **0.1.4**: the data-loss fixes and `kiln migrate`. Copies from DBngin's own MySQL 8.4.2 to Kiln's 9.7 tried: `tests/databases.rs` takes another tool's programs for the source. The name stays Kiln. |
| 2026-12-25 | **Moving databases in the app** ([ADR 0099](adr/0099-moving-databases-in-the-app.md)): Services → "Move databases in…" finds other tools' servers, copies the databases chosen, shows how each ended, and points the sites at the copies. The copy is one job kilnd keeps, so leaving the page or closing the window doesn't stop it. `--as shop=shop_2` can be given for each database. A dialog whose command failed now stays open with what was typed. Tested on real MySQL servers, in app tests, and through kilnd's API in the Scenario; the screens were looked at with a fake daemon, not yet in the installed app. |
| 2026-12-25 | **"Go to…" works** (Ctrl+K): it finds pages, sites and services, opens a site in the browser, and starts, stops and restarts services. It was drawn in the title bar from the start and did nothing. "Attach" is "Connect" in the app, as on the Migrate page. |
| 2026-12-25 | **Worktrees ready to use** ([ADR 0098](adr/0098-worktrees-ready-to-use.md)): `kiln git worktree add` copies the `.env` with the new address, inherits PHP and HTTPS, installs the packages, and with `--db empty` or `--db copy` makes a database of its own; the app itself is asked that it uses it. A failed one is undone. `remove` keeps the database unless told. None of it holds the change lock while Composer runs. Checked with real Git, SQLite and MySQL 9.7 (`tests/worktrees.rs`, `tests/databases.rs`) and with Laravel in the Scenario. Found and fixed on the way: [I-124](issues.md#i-124), [I-125](issues.md#i-125). A guide: [parallel-work.md](guides/parallel-work.md). |
| 2026-12-25 | **What AI assistants may do** ([ADR 0100](adr/0100-what-assistants-may-do.md)): `kiln mcp access read\|isolate\|change`. On `isolate` an assistant makes worktrees and databases of its own, runs tests and removes what it made; the user's need `change`. `allow-changes on` still means its four tools. `kiln test` asks the app which database its tests would use and refuses one a site uses. Every change and refusal is a line in `assistants.log`, on the Logs page. Tested with a real session (`tests/mcp.rs`), by hand on a Laravel app, and in the Scenario. A guide: [ai-assistants.md](guides/ai-assistants.md). |
| 2026-12-25 | **0.1.5**: moving databases in the app, worktrees with their own database, levels for AI assistants, Ctrl+K. A safety review of the worktrees found eight ways to go wrong, all closed before a release; two more from its last pass are fixed here: `DB_HOST=::1` was read as port 1, so `kiln test` could miss the site using a database, and after a removal that was cut off every message says where the folder is. |
| 2026-12-26 | **Smaller gaps closed:** a project's `.php-version` and `composer.json` choose its PHP ([ADR 0106](adr/0106-php-version-files.md)); `kiln completion` for PowerShell, bash, zsh, fish and elvish; Composer and npm under `kiln new` and `kiln init` no longer hold up other changes ([I-151](issues.md#i-151)). |
| 2026-12-26 | **The app's design, finished** ([ADR 0103](adr/0103-the-app-finished.md), #38, #40, #42, #44): a site's page starts with how it runs, Settings has tabs, the set-up five steps, Home one sentence. Loading, errors, focus and the keyboard are the same everywhere, and axe checks the real pages. Found on the way: three sentences that weren't true ([I-140](issues.md#i-140) to [I-142](issues.md#i-142)). |
| 2026-12-26 | **A documentation site** ([ADR 0104](adr/0104-documentation-site.md)), made from `docs/guides` and not online yet: 19 more guides, the command reference written from `kiln --help` and checked on CI, search, light and dark, nothing from another host. The README is shorter and points to the guides. The commands were run in a sandbox (sites, HTTPS, PHP, Xdebug, MySQL, Mailpit, snapshots, a new Laravel project, undo, uninstall); what needs Windows' prompts, the network or the installer was read in the code. Found on the way, not fixed: a project from `kiln new` keeps `APP_URL=http://localhost:8000`, and `kiln tinker`'s example prints nothing without `echo`. The README said a project added to a parked folder is served by itself; it needs `kiln web reload`, and the guides say so. |
| 2026-12-26 | **Go, Rust, Python and Node apps are sites** ([ADR 0102](adr/0102-sites-that-serve-themselves.md)): `kiln app start <site>` shows a project's command, runs it once agreed to, keeps it up and forwards `https://<name>.test` to it. The command is `[app]` in `kiln.toml`, or what the project plainly is. It is asked about again when it changes. While the app isn't there, a page of Kiln's says so and how to start it. The site's page has it with Start, Stop and its log; `kiln doctor <site>` checks its toolchain and port. Tested with real Go and Node apps (`tests/apps.rs`) and, over HTTPS by name, with Go and Python in the Scenario. A guide: [other-languages.md](guides/other-languages.md). |
| 2026-12-26 | **A service of your own** ([ADR 0110](adr/0110-a-service-of-your-own.md)): `kiln service define nats.toml` makes any Windows program a service Kiln runs, with its port, log and `.env` keys. Tried with NATS from its own download. One service that can't start no longer passes for running, or stops the others. |
| 2026-12-26 | **Kept data runs again** ([ADR 0111](adr/0111-kept-data-runs-again.md)): `kiln service add mysql --from-data <folder>` begins with a copy of what `uninstall --keep-data` or `service remove` left. |
| 2026-12-26 | **Databases in containers** ([ADR 0108](adr/0108-databases-in-containers.md)): `kiln migrate scan` and the Migrate page name the databases in Docker and Podman, on any port, and say what to do about a stopped one. |
| 2026-12-26 | **A copy can be stopped** ([ADR 0109](adr/0109-stopping-a-copy.md)), from the Migrate page: what is copied stays, and the database being filled is taken away. Tried on real MySQL at each step. |
| 2026-12-26 | **A site's queue** ([ADR 0107](adr/0107-the-queue.md)): `kiln queue show`, `retry` and `forget`, and a Queue tab: what waits, whether Kiln runs a worker for it, and the jobs that failed. Tinker is under Commands now. |
| 2026-12-26 | **0.1.5 published.** |
| 2026-12-26 | **Queries per request** ([ADR 0105](adr/0105-queries-per-request.md)): `kiln record`, `kiln queries` and a site's Queries tab show what a Laravel page asks the database, the line it comes from, loops and slow ones. Checked on Laravel 13: the same pages with it as without. [Guide](guides/queries.md) |
| 2026-12-26 | **Herd's sites into Kiln** ([ADR 0101](adr/0101-moving-sites-from-herd.md)): `kiln migrate sites`, and in the app Sites → "Move sites in from Herd…" and onboarding. It reads Herd's own files, shows what each parked folder, link, secured site, PHP version and proxy becomes and what can't come over, and asks. Other names of a project become names of its one site. Nothing in Herd, in a project or already in Kiln is changed, a second run does only what is missing, and `--undo` takes it back. Checked on a made-up Herd (`tests/herd.rs`, and served over HTTPS in the Scenario) and on one real Herd 2.4 into a throwaway Kiln: its files were the same before and after. No site there had a PHP version of its own, so that part is untried. The screens were looked at with a fake daemon. A guide: [moving-from-herd.md](guides/moving-from-herd.md). |
| 2026-12-26 | **0.1.6**: sites from Herd, apps in Go, Rust, Python and Node, queries and the queue of a Laravel site, services of your own, kept data that runs again, the finished app, and guides for all of it. Two reviews of the night's work found four ways to go wrong that its tests had missed, and more than a dozen smaller ones, all closed before a release ([I-152](issues.md#i-152)). |
| 2026-12-26 | **The last of the app's design** ([ADR 0103](adr/0103-the-app-finished.md)): the pages for moving databases and Herd's sites say that they read, or why they couldn't, as the others do, and axe checks both from the first step to the result. At the smallest window two steps ran out of the page: fixed. A change no longer waits for ever when Kiln's daemon is started again under it. The gallery's drawings of November are gone; it shows the app's components. |
| 2026-12-26 | **A service of your own, defined in the app** ([ADR 0115](adr/0115-defining-a-service-in-the-app.md)): a form for its program, arguments, ports and `.env` keys, or a file picked in Windows' dialog; the same preview and question as the command, and nothing is kept but what they showed. Changing and forgetting one too. The question itself was made exact ([I-156](issues.md#i-156)). |
| 2026-12-26 | **More ways in for databases**: the app copies between two of Kiln's own servers, such as MySQL 8.4 to 9.7. Copies out of real MySQL, MariaDB and PostgreSQL containers run on CI, and one from a server of DBngin's own PostgreSQL was tried. A MySQL 5.7 is attached with the tools that can log in to it. |
| 2026-12-26 | **PHP on Windows: faster, and beside Herd's** ([I-157](issues.md#i-157), [I-158](issues.md#i-158)): OPcache is on in PHP 8.4 and older too, about four times faster for a Laravel page; an edit shows at once; Kiln's PHP starts while another copy of the same version runs. Found by going through every page of the built app on a real Kiln, which also showed smaller faults ([I-159](issues.md#i-159)). The documentation is online: <https://sameedkun.github.io/kiln/>. |
| 2026-12-26 | **App sites, tried with real projects**: Django, FastAPI, Flask, Next, Nuxt, Nest, Express, plain Node, axum and actix, each as its own starter makes it. What failed is fixed: edits in FastAPI, a stranger's port, projects made by tutorials, colour codes in logs ([I-170](issues.md#i-170) to I-173). |
| 2026-12-26 | **A service of your own, reviewed again** ([I-160](issues.md#i-160), [I-161](issues.md#i-161)): its page takes no site's name and goes when it should, a stop command has to be one that is found, and the form's last part stays open while typing. |
| 2026-12-26 | **Several apps in one repository** ([ADR 0112](adr/0112-several-apps-in-one-repository.md)): `kiln link --apps`, `kiln init` in the root and the app's **Add a site** find them and link each as `<app>.<repository>.test`. Tried with Laravel, Next and Vite under pnpm, an npm and a Cargo workspace. On the way: `.env` and `.git` are never served as files ([I-174](issues.md#i-174)). |
| 2026-12-26 | **Copies that say what is true** ([I-180](issues.md#i-180) to [I-186](issues.md#i-186)), from an independent review of what 0.1.6 does: rounded `FLOAT` values are named and never called verified; a server is known by who it is, not by its port; an unfinished copy's note names the one database it is about. Each has a test on real MySQL that fails without the fix. |
| 2026-12-26 | **0.1.7**: OPcache, and PHP beside Herd's; several apps in one repository; a service of your own from the app; copies that say what they couldn't keep. Every page, tab and dialog of the built app was gone through on a real Kiln, and each larger piece was read by a reviewer who hadn't written it: they found six faults that would have been serious, all closed before the release. Redis and MongoDB wait for 0.1.8. |
| 2026-12-26 | **Redis and MongoDB move in too** ([ADR 0113](adr/0113-redis-mongodb-and-sqlite.md)): `kiln migrate databases` and the Migrate page copy Redis key by key and MongoDB with its own tools, compare both, and never touch what is there. Tried between real servers, out of containers, and from DBngin's own Redis. `kiln doctor` finds a moved project whose `.env` names its old SQLite file. |
| 2026-12-26 | **0.1.8**: Redis and MongoDB move in too ([ADR 0113](adr/0113-redis-mongodb-and-sqlite.md)), and a moved project finds its SQLite file. Read twice by a reviewer who hadn't written it. The first time it could lose queue jobs of a Redis in use and call the copy verified; the second time its fix for that kept the original's apps waiting. Both are closed. Trying it in the built app showed that moving databases in from an attached server had never worked there, since 0.1.5 ([I-192](issues.md#i-192)). |
| 2026-12-26 | **A Herd site with a PHP version of its own** was brought into Kiln, by the command and in the app: installed, pinned and over HTTPS ([ADR 0101](adr/0101-moving-sites-from-herd.md)). Nothing had to be fixed. |
| 2026-12-26 | **What the tests didn't cover**, first part: data written by every older format and by the first public Kiln opens in this one, and that Kiln goes back over it; Redis, MySQL, MariaDB and PostgreSQL go to a newer patch and back with their data, for the first time for real. Nothing had to be fixed. The design of a copy of the state database before its format changes is written and waits for a yes ([ADR 0114](adr/0114-a-copy-before-the-format-changes.md)). The documents that were out of date are corrected. |
| 2026-12-26 | **What the tests didn't cover**, the rest: two changes to one database at once, one that is cut off, and 3 GB. Three faults, all of the kind that keeps a part of a database and says nothing ([I-194](issues.md#i-194) to [I-196](issues.md#i-196)), are fixed: a database is filled or read by one at a time, and a filling that was cut off is said and can be put right ([ADR 0116](adr/0116-one-use-of-a-database-at-a-time.md)). |
| 2026-12-28 | **0.1.9**: only fixes, all for databases ([I-194](issues.md#i-194) to [I-197](issues.md#i-197)). A snapshot is whole or says that it isn't; a load that was cut off is said, with the way back; Kiln waits for a load before it stops; a dump of a whole PostgreSQL loads again. |
| 2026-12-28 | **A way back from a newer Kiln** ([ADR 0114](adr/0114-a-copy-before-the-format-changes.md)): before the format of its state changes, Kiln keeps a checked copy, and says so once. `php`, `composer` and `node` never change it. No format has changed; it was tried with a made-up one, on the real setups. A reviewer read it three times: the guide's step could have destroyed the newer records, and shims could have stayed broken. |
| 2026-12-28 | **The Scenario in three groups at once**, for pull requests in under 20 minutes instead of 34 to 56. Each of its 176 checks runs in exactly one group, which its last job proves. Programs are built once; downloads are kept for pull requests and fresh at night; `main` doesn't repeat what a pull request tested. Most of the time was one new test of two changes to one database: 985 seconds, now 74, with the same cases. |
| 2027-01-02 | **`kiln footprint` counts the app's window** ([ADR 0063](adr/0063-footprint.md)): its WebView2 processes, and every process' own memory beside what it shares, as Task Manager shows it. Checked against Windows' own counters in a sandbox: the same seven processes and the same figure. |
| 2027-01-02 | **Stopped means stopped** ([ADR 0117](adr/0117-stopped-means-stopped.md), [I-198](issues.md#i-198)): while `kiln shutdown`, an uninstall or a setup works, nothing starts Kiln, and "stopped" is said only once nothing of it runs. PHP's error log is bounded while PHP runs ([I-199](issues.md#i-199)). |

## How to update this file

At the end of each working session: update the task table statuses, add a log row with the
commit hash, and move anything new and unexpected into [issues.md](issues.md).
