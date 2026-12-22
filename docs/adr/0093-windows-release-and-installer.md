# 0093. A Windows release: a per-user installer on GitHub Releases

- **Status:** accepted. The user chose a per-user Setup.exe, GitHub Releases, and an uninstaller
  that asks (2026-12-22); the user hasn't seen §5's page yet.
- **Date:** 2026-12-22
- **Task:** the release build before the Phase 4 exit run (P4-14) · Builds on
  [ADR 0018](0018-history-undo-uninstall.md), [0050](0050-desktop-app.md),
  [0054](0054-desktop-app-shell.md), [0064](0064-updates.md) · Comes before Phase 5's
  MSIX/winget and signed updates, which it doesn't replace

## Context

Until now Kiln has been run from a debug build in `target\debug`. That build has a console
window that ends Kiln when it's closed. It starts slowly. And a rebuild has to stop
everything first, because the daemon and both supervisors run from the files being replaced.
The user wants a stable version for daily use, so it has to be installed like any other app.

Kiln is six programs that find each other by sitting in one folder (`with_file_name`):
`kiln-desktop.exe` (the app), `kiln.exe`, `kilnd.exe`, `kiln-supervisor.exe`,
`kiln-helper.exe` and `kiln-shim.exe`. The daemon and two supervisors (PHP's, the
services') run from that folder for as long as Kiln is in use.

Tauri builds an NSIS installer. Three things it does by default don't fit Kiln:

- **Its per-user mode installs into `%LOCALAPPDATA%\<productName>`**, which is
  `%LOCALAPPDATA%\Kiln`: Kiln's own data folder, which `kiln uninstall` deletes.
- **Its uninstaller offers "Delete app data"**, meaning Tauri's identifier folders. Kiln
  keeps nothing there. Its data, its system changes and the user's databases are elsewhere.
- **An upgrade offers "uninstall before installing" first**, as its default choice: with an
  uninstaller that asks what to remove, an ordinary upgrade would be one click from
  deleting everything. And it knows only about the app's own process, not the daemon or the
  supervisors still running from the folder.
- **Its uninstaller deletes the login item named after the product.** Kiln's is called
  `Kiln` too, and is one of the changes Kiln journals.

## Decision

1. **Kiln's own copy of Tauri's NSIS template** (`apps/desktop/src-tauri/installer.nsi`,
   from Tauri CLI 2.12.4, which the lockfile pins). It changes only the points above: the
   per-user folder (and a folder page that refuses Kiln's data folders), upgrades that
   install over the old version, the uninstall question (§5), and the login item left alone.
   Each change is marked `Kiln:`. What runs around the file changes (§4) is in Tauri's
   hooks file, `installer-hooks.nsh`. Updating the Tauri CLI means comparing the template
   again; a comment at its top says so. Installing an older version over a newer one is
   refused: its state could be one the older Kiln can't read.
2. **Per user, no administrator prompt.** The installer puts Kiln in
   `%LOCALAPPDATA%\Programs\Kiln`, where Windows keeps per-user apps. It adds a Start menu
   entry and an Apps & features entry with an uninstaller, and installs WebView2 if it's
   missing. The other five programs are Tauri's `externalBin` and sit beside the app.
   The installer is unsigned for now, so SmartScreen says "unknown publisher" once.
   Signing is Phase 5's.
3. **One version, from Git tags.** The workspace's `Cargo.toml` holds it (`0.1.0` first),
   and `tauri.conf.json`, the app's `Cargo.toml` and `package.json` carry the same number.
   `scripts/release.ps1` stops if they differ, or if a tag `v<x.y.z>` does. On a tag, the release workflow
   builds the installer and its SHA-256 on the Windows runner. It attaches both to a GitHub
   release created as a **draft**, which the user publishes. ADR 0064's "check for a new
   Kiln" (off by default) reads `releases/latest`, which skips drafts, so nobody is told
   about a release before it's published.
4. **Stopping and starting around file changes.** A new `kiln shutdown` stops everything that
   runs from Kiln's folder: the app, the daemon, the web server with PHP, and the services
   supervisor. It doesn't change what should run, so no service is marked stopped. The
   installer runs it before copying files (an upgrade, or a reinstall over a running Kiln),
   and so does the uninstaller before deleting them.

   It also stops **another copy of Kiln**. Kiln knows its processes by their full path, so an
   installed Kiln took a supervisor from `target\debug` for one that had exited, and would
   have started a second one on the same ports. For stopping only, a PID file that names the
   same program in another folder counts; the process is still checked to run that file. The
   installer therefore runs `kiln shutdown` once more after copying, on a PC that already
   uses Kiln, and then `kiln services resume`, so services come back without the app. The
   web server comes back when the app opens (P4H-01). The finish page's "Run Kiln" is ticked.
5. **The uninstaller asks what to remove.** This replaces Tauri's "Delete app data" box.
   Uninstalling with the Windows uninstaller asks:

   > **What should be removed?**
   > (•) **Kiln's programs only.** Your sites, services, databases and settings stay, and so
   >     do the changes Kiln made to this PC. Installing Kiln again carries on where you left
   >     off.
   > ( ) **Everything Kiln set up.** Undoes Kiln's changes to this PC (hosts file entries,
   >     its certificate, the .test name rule, PATH) and deletes its settings, services and
   >     downloads. Windows may ask you to approve. Your projects' files are never touched.
   >     [x] Keep a copy of my databases and caught mail, in a "Kiln data" folder in my home
   >         folder

   Clearing the box asks once more before anything is deleted. A silent run answers with
   `/EVERYTHING` and `/DELETEDATA`.

   "Programs only" is the default and the only thing an upgrade or a silent uninstall does.
   "Everything" runs `kiln uninstall --yes --keep-data` (or `--delete-data` when the box is
   cleared) before the files go, with its output in the uninstaller's details list. Windows asks
   for administrator rights for the changes that need them, as `kiln uninstall` does today.
   If it fails, the uninstaller stops before deleting the programs, so `kiln uninstall` can
   be run again.
6. **Moving from a debug build.** Both builds use the same state, so the installed Kiln sees
   the same sites and services, and the installer stops the debug build's processes (§4).
   Two things still come from `target\debug` until they are set again from the installed
   Kiln: the login item (Settings, "Start Kiln when you sign in") and the shims
   (`kiln shims install`).
7. **Checked on CI** (`installer.yml`, `tests/ci/windows-installer.ps1`), on a clean Windows
   runner: on every tag, nightly, and on every pull request that touches the installer, as
   part of the required check "scenario passed". A build in another folder runs a service
   and the daemon; then:
   - A silent install puts the programs in place and takes over: nothing runs from the other
     folder, and the service runs from the installed one with its data.
   - The same setup over a running Kiln (app, daemon, service) stops it, and the service
     comes back.
   - "Programs only" leaves Kiln's state and its change to PATH, and installing again
     carries on.
   - "Everything" leaves no folder, PATH entry or Apps & features entry, and a copy of the
     data in the home folder.

   The uninstaller's page itself, SmartScreen's warning and the administrator prompts need a
   desktop session, and are checked by hand.

8. **`kiln` in every terminal.** Kiln's messages say what to run (`kiln web start`), so the
   command has to work after an install. The user chose this on 2026-12-22. `kiln path on`
   puts this Kiln's folder on the user PATH, with the same journaled operation as the shims,
   so it shows in History and `kiln path off` or `kiln undo` reverses it. The installer runs
   it on a fresh install only: an upgrade doesn't put back what the user took off. The entry
   goes with the programs, also for "programs only". `kiln setup` told whether the shims are
   on PATH from the kind of change alone; it now looks at the folder.

## Consequences

- Daily use runs a release build from `%LOCALAPPDATA%\Programs\Kiln`: no console window,
  and nothing to stop before working on Kiln's code. A debug build is for development only.
- The template is Kiln's to keep in step with Tauri. Pinning the CLI makes that a choice
  made when updating, not a surprise.
- Unsigned builds warn once in SmartScreen. Phase 5's signing, MSIX and winget still apply.
- Releases are public on the public repository, but they are drafts until the user
  publishes each one.
