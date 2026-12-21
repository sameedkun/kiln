# 0093. A Windows release: a per-user installer on GitHub Releases

- **Status:** proposed. The user chose a per-user Setup.exe, GitHub Releases, and an uninstaller
  that asks (2026-12-22). §5's wording waits for the user's yes.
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
- **An upgrade runs the old uninstaller (`/UPDATE`)** before copying the new files. It knows
  only about the app's own process, not the daemon or the supervisors still running from the
  folder.

## Decision

1. **Kiln's own copy of Tauri's NSIS template** (`apps/desktop/src-tauri/installer.nsi`,
   from Tauri CLI 2.12.4, which the lockfile pins). It changes three things and nothing
   else: the per-user folder, the uninstall question (§5) and the stop and start around file
   changes (§4). Updating the Tauri CLI means comparing the template again; a comment at its
   top says so.
2. **Per user, no administrator prompt.** The installer puts Kiln in
   `%LOCALAPPDATA%\Programs\Kiln`, where Windows keeps per-user apps. It adds a Start menu
   entry and an Apps & features entry with an uninstaller, and installs WebView2 if it's
   missing. The other five programs are Tauri's `externalBin` and sit beside the app.
   The installer is unsigned for now, so SmartScreen says "unknown publisher" once.
   Signing is Phase 5's.
3. **One version, from Git tags.** The workspace's `Cargo.toml` holds it (`0.1.0` first),
   and `tauri.conf.json`, the app's `Cargo.toml` and `package.json` carry the same number. A
   CI job fails a tag `v<x.y.z>` that differs from them. On a tag, the release workflow
   builds the installer and its SHA-256 on the Windows runner. It attaches both to a GitHub
   release created as a **draft**, which the user publishes. ADR 0064's "check for a new
   Kiln" (off by default) reads `releases/latest`, which skips drafts, so nobody is told
   about a release before it's published.
4. **Stopping and starting around file changes.** A new `kiln shutdown` stops everything that
   runs from Kiln's folder: the app, the daemon, the web server with PHP, and the services
   supervisor. It doesn't change what should run, so no service is marked stopped. The
   installer runs it before copying files (an upgrade, or a reinstall over a running Kiln),
   and so does the uninstaller before deleting them. After installing, the installer runs
   `kiln services resume` so services come back without the app. The web server comes back
   when the app opens (P4H-01). The finish page's "Run Kiln" is ticked.
5. **The uninstaller asks what to remove.** This replaces Tauri's "Delete app data" box.
   Uninstalling with the Windows uninstaller asks:

   > **What should be removed?**
   > (•) **Kiln's programs only.** Your sites, services, databases, settings and the changes
   >     Kiln made to this PC stay, so reinstalling carries on where you left off.
   > ( ) **Everything Kiln set up.** Undo Kiln's changes to this PC (hosts file entries,
   >     its certificate's trust, the `.test` name rule, PATH) and delete its folders. Your
   >     projects are never touched.
   >     [x] Keep a copy of databases and caught mail in "Kiln data (date)" in your home
   >         folder (otherwise they're deleted)

   "Programs only" is the default and the only thing an upgrade or a silent uninstall does.
   "Everything" runs `kiln uninstall --yes --keep-data` (or `--delete-data` when the box is
   cleared) before the files go, in a window that shows its plan and progress. Windows asks
   for administrator rights for the changes that need them, as `kiln uninstall` does today.
   If it fails, the uninstaller stops before deleting the programs, so `kiln uninstall` can
   be run again.
6. **Moving from a debug build.** Both builds use the same state, so the installed Kiln sees
   the same sites and services. Three things still point at `target\debug`, and the release
   notes say what to run once:
   - the login item: Settings → "Start Kiln when you sign in" again;
   - the shims: `kiln shims install` from the installed Kiln;
   - a daemon or supervisor still running from the debug build: `kiln shutdown` from
     the debug build first.
7. **Checked on CI**, on the Windows runner:
   - The installer is installed silently.
   - `kiln --version` and the app's first reads run from the installed folder.
   - A second install goes over a running Kiln, and its services are still running after.
   - "Programs only" leaves Kiln's state.
   - "Everything" leaves nothing of Kiln's on the PC.

## Consequences

- Daily use runs a release build from `%LOCALAPPDATA%\Programs\Kiln`: no console window,
  and nothing to stop before working on Kiln's code. A debug build is for development only.
- The template is Kiln's to keep in step with Tauri. Pinning the CLI makes that a choice
  made when updating, not a surprise.
- Unsigned builds warn once in SmartScreen. Phase 5's signing, MSIX and winget still apply.
- Releases are public on the public repository, but they are drafts until the user
  publishes each one.
