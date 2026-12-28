# 0114. A copy of the state before its format changes

- **Status:** accepted
- **Date:** 2026-12-26, built 2026-12-28
- **Task:** the owner's decision named in the [roadmap](../internal/ROADMAP.md) · Builds on
  [ADR 0093](0093-windows-release-and-installer.md) and
  [0096](0096-in-app-updates.md)

## Context

`%APPDATA%\Kiln\state.db` holds what Kiln knows: sites, services, settings, attached servers, and the journal of its
changes to the PC, which undo and uninstall need. It has a format number. A Kiln that finds an older number brings the
file up to its own the first time any of its programs opens it. A Kiln that finds a newer number refuses.

So the first start of a Kiln with a new format is a one-way door, and it is passed without a word. That hasn't
happened to anybody yet: every public Kiln, 0.1.2 to 0.1.8, writes format 9.

What was found while writing this:

- **The number says too little.** 0.1.6 began to keep apps and the user's own services in tables that didn't change.
  An older Kiln opens that file and then can't start any service.
- **The setup refuses to install an older Kiln over a newer one** (ADR 0093 §3). Uninstalling with "Kiln's programs
  only" keeps the state and all data, and then an older setup installs.
- **That uninstaller runs programs of the newer Kiln,** and `kiln path off` opens the state. A file put back before that
  would be brought to the new format again.

## Decision

1. **When, and who.** The first `kiln` command or `kilnd` of a new Kiln that opens a file with an older number, and
   before it changes anything. A new, empty state needs no copy.
   - **A shim (`php`, `composer`, `node`, …) never does it.** Scripts run many at once, and nobody reads what one of
     them says. It opens the state to read only, and in an older format ends with an error that says what to do. That is
     rare: the installer runs the new `kiln` before it puts new shims in place.
   - **The upgrade brings the shims in place up to date,** whichever program makes it, and `kilnd` tries again as long as
     one is an older Kiln's. An older shim can't read the new format, and the installer may have failed to replace it.
   - `kiln state info` only looks. `kiln shutdown` doesn't open the state, so the uninstaller works when the state
     can't be brought up to date.
2. **How.** One write lock is held from before the copy until the new format is complete:
   - SQLite makes the copy itself (`VACUUM INTO`), over a second connection that only reads. It is one whole file,
     with what was still in the write-ahead log.
   - It is written under another name, opened, checked (`integrity_check`, the old number, as many rows in each table as the
     original) and only then given its name.
   - All steps to the new format are one transaction. Each was its own before: ended half-way, they would have left
     a number between the two.
   - Other `kiln` programs that start meanwhile wait for the lock, as now, and find the work done.
3. **No copy, no change.** If the copy can't be made or doesn't check, Kiln says why (a full disk, usually) and leaves
   the file as it was. That Kiln can't be used until it is solved. The older one still could.
   - A program that runs on, as `kilnd`, doesn't try again for a minute: each try writes a copy.
   - It is looked at in one place, before a command begins, and by `kilnd` every few seconds. Further in, much code takes a
     state it can't open for one with nothing in it.
4. **Where.** `%APPDATA%\Kiln\before\state-9--20261226-160501.db`: the format in it, and when. The newest three are
   kept; one is about 0.1 MB. It holds what `state.db` holds, attached servers' passwords included, in the same
   folder, which only the user can read. `kiln uninstall` deletes them with the rest.
5. **It is said once.** What was done waits in the state itself, written with the change, until somebody was told:
   - a command at a terminal says it on standard error, never on standard output;
   - with `--json`, in a pipe, from an assistant, from the installer or in `kilnd` there is nobody to read it. The app says it
     then, as a notification, once it is open: `kilnd` waits until somebody listens.
   - `kiln state info` lists the copies, and the release notes of every Kiln that changes the format say it.
6. **What counts as a new format** from now on: also a value an older Kiln can't cope with, when no table changes.
   Such a change gets a number of its own. An older Kiln then says "written by a newer Kiln", instead of starting
   and failing on services.

### Going back to an older Kiln

Without a new command: it is rare, there is nothing to choose, and it has to work when the newer Kiln doesn't start.

1. **In the newer Kiln, if it runs:** look at History. Undo the changes to the PC made since the update that shouldn't
   stay, as the older Kiln won't know of them. For a service that was updated since, `kiln service rollback <name>`.
2. **Windows Settings → Apps → Kiln → Uninstall → "Kiln's programs only".** Before the next step, for the reason above.
3. **Put the copy in place.** What is there now is set aside, not deleted, so going forward again is possible:

   ```powershell
   cd "$env:APPDATA\Kiln"
   $copy = (Get-ChildItem before\state-9--*.db -ErrorAction Ignore | Sort-Object Name | Select-Object -Last 1).FullName
   if ($copy) {
       $aside = (mkdir "set-aside-$(Get-Date -Format yyyyMMdd-HHmmss)" -ErrorAction Stop).FullName
       move state.db* $aside -ErrorAction Stop
       copy $copy state.db -ErrorAction Stop
       "Done. Your newer records are in $aside"
   } else {
       "There is no copy, so nothing was changed."
   }
   ```

   All of `state.db*`, never `state.db` alone: a `state.db-wal` left from the newer file would be read into the copy
   and ruin it.
   Each step stops the rest when it fails. If a program still has `state.db` open, it can't be moved, and without that
   a copy over it would destroy the newer records.
4. **Install the older setup** from its release page. If `php` or `node` then says that the records are in an older
   format, `kiln shims install` puts that Kiln's own shims back: 0.1.2's setup doesn't.

**What the older Kiln then knows** is the day of the update. Sites linked, services added and settings made since are
gone from its lists. **What isn't touched:** projects, and every service's data. The data of a service added since is
in its folder; `kiln service add <kind> --from-data` runs a copy of it. For a while two things don't match: entries
Kiln wrote to the hosts file or PATH since stay, as step 1 says.

## How it is tested

- Each format from 1 to 9, with data in every table, opened by this Kiln: all of it is there.
- A made-up format 10: the copy is made and is format 9; two programs at once make one; a copy that can't be written,
  or doesn't check, leaves the file byte for byte as it was; a program ended between two steps changes nothing.
- In the installer's job, on the real setups: 0.1.2 with sites and a service, then this Kiln over it: all there. Then a
  Kiln with a made-up newer format (`--features kiln-state/next-format`), and the steps back, as written in the guide, in
  Windows PowerShell 5.1 and PowerShell 7.
- With the real programs: `--json`, a pipe, `kiln mcp`, `php`, `composer` and `node` have no word of it on standard output,
  and with a copy that can't be made each says so and none goes on.

## Consequences

- Nobody sees any of this until a format changes. None is planned before 1.0.
- An update can fail for want of 0.1 MB. It says so.
- Between two Kilns of the same format, going back needs steps 2 and 4 only. That is so today for 0.1.2 to 0.1.8, except
  that one older than 0.1.6 can't start services while an app or a service of the user's own is there.

## Alternatives considered

- **`kiln state back`, or a button.** More to build and test than the case is worth now, and of no use when the newer
  Kiln doesn't start. The steps above are what it would do.
- **Letting an older Kiln read a newer file** when only tables or columns were added. Only Kilns that know the rule
  could, so not the ones people have, and each change would have to be judged right for ever.
- **Copying with the file system.** A copy of `state.db` without its log misses the last changes.
- **A copy at every update.** The format is what can't be undone; an update alone changes nothing.
