# 0092. Process logs bounded, dev processes apart from services, a data folder for services

- **Status:** accepted for §1–§5 (built in P4F-05 and P4F-06); §6, moving an existing
  instance's data, is proposed and waits for the user's approval
- **Date:** 2026-12-07
- **Task:** P4F-05, P4F-06 (the user's third run, points 16 and 18) · Builds on
  [ADR 0036](0036-service-framework.md), [0049](0049-data-safety.md),
  [0060](0060-dev-processes.md), [0069](0069-a-sites-processes.md)

## Context

On their third run the user made a site with two queue workers and a scheduler, and found:

- **Process logs grow without limit.** Each program's output goes to
  `%LOCALAPPDATA%\Kiln\services\<name>\<name>.log`, which Kiln never trims. A queue worker
  prints a line or two per job, so the file grows for as long as the project is worked on,
  in the user's profile (point 16).
- **The log viewer reads badly.** A queue worker's lines show under an empty level column,
  and the viewer doesn't say where the file is (point 16).
- **Dev processes sit with services.** `mysql-9.7`, `queue-shopchan` and
  `scheduler-shopchan` live side by side in `services\`, and the Services page lists them
  together (point 18).
- **Service data can only go in the profile.** The user wants to choose where services keep
  their data, MySQL's above all (point 18).

Why the logs can't simply be trimmed: the supervisor opens the log and hands it to the
program as its stdout and stderr. While the program runs, the file can't be shortened under
it: the program keeps writing at its own position, and Windows then fills the gap with zeros.
And since Redis (an MSYS2 program) can't write through an append-mode handle (ADR 0041), the
handle can't be switched to append mode either.

## Decision

1. **The supervisor writes a program's output itself, and rotates it.**
   - A program's stdout and stderr become pipes. The supervisor reads them on a thread per
     program and appends whole lines to its log.
   - At 10 MB the log becomes `<name>.log.1`, the older `.1` becomes `.2`, and the oldest
     `.2` goes: at most 30 MB per program.
   - A stop command's output (MySQL's shutdown) goes the same way.
   - The supervisor's own `supervisor.log` and `php-errors.log` are rotated the same way
     when it starts.
   - Pipes also suit MSYS2 programs, which write to them normally.
2. **The viewer shows a process's own lines.**
   - When no line has a level (a queue worker's, the scheduler's), the level column goes.
   - The log's folder is a link that opens Explorer there.
   - Lines older than the current file are in `<name>.log.1`, and the viewer says so.
3. **Dev processes live in `%LOCALAPPDATA%\Kiln\processes\<name>\`.** A process that runs
   in a project (queue, scheduler, Vite, dumps, Stripe, a tunnel, Reverb) keeps its log there,
   and the little config Stripe's CLI and a tunnel need. Nothing of the user's is there.
   - An existing one's folder moves there the next time the supervisor's processes are
     written, by a rename on the same volume, while that process isn't running: a running
     one's log is open, and a changed log path would restart it. Until it moves, Kiln uses
     it where it is.
   - Services keep `services\<name>\` (data and log), and the binaries stay in
     `services\bin\`.
4. **In the app, dev processes belong to their site.**
   - The Services page lists services only: its count, its sidebar flag and Add a service
     leave dev processes out.
   - Dev processes show on their site's page, as today (the tunnel under Sharing).
   - Reverb runs in its project, so its log is with the processes, but it stays on the
     Services page: sites connect to it as to any server.
   - The Logs page groups the logs of every process that runs in a project under "Dev
     processes".
   - `services.list` still lists both; the app tells them apart by kind.
5. **A data folder for new services: `kiln service data-folder [<folder>|--default]`.**
   - A new instance is made in `<folder>\<name>\`: its data and its log.
   - The instance's record keeps that folder (state schema v9, `data_root`), so changing
     the setting later never moves or loses an existing instance. Existing ones stay where
     they are.
   - The folder must be a local, absolute path that Kiln can write to. It is checked when
     set.
   - Settings → Services shows the folder, with a button to choose it and one to go back to
     Kiln's.
   - Add a service says where the new one goes, with "Change…" for that one service only
     (`kiln service add … --data-folder <folder>`, checked the same way). It doesn't ask
     every time: most people never change it.
   - `service remove --delete-data` and `uninstall --keep-data`/`--delete-data` act on each
     instance's own folder, wherever it is. Kiln never deletes the chosen folder itself,
     only `<folder>\<name>`.
   - An update or a rollback keeps the instance in its own folder: every instance folder is
     decided in one place (`dirs_at` in `kiln-cli`), from the record.
   - A removed instance whose data was kept in a chosen folder is no longer known to Kiln, so
     uninstall doesn't list it; its folder stays the user's.
6. **Proposed, not built: moving an existing instance's data**
   (`kiln service move <name> <folder>`).
   - The instance is stopped, its data copied, and the copy checked file by file.
   - Then the record is switched, and the instance started and checked.
   - The old folder is kept until the user deletes it, from History or by hand.
   - For a database, a snapshot is taken first (ADR 0086).
   - This waits for the user's approval of the steps above.

## Considered and left out

- **A setting for where logs go** (the handoff's first idea). With every log bounded, the
  profile no longer fills, and one more folder to choose isn't worth it. Logs go with their
  instance: a service's beside its data (in the chosen folder, if one is set), a process's in
  `processes\`.
- **Rotating by restarting the program.** It would cut a queue worker off in the middle of
  a job, and a database server's restart is not Kiln's to choose.
- **Copy-and-truncate.** That is the zero-filled file again.

## Consequences

- The supervisor has one more thread per program, while the program runs. It is idle on a
  blocking read most of the time.
- A program that writes faster than the supervisor reads stalls on a full pipe. The thread
  only appends to a file, so this can't happen at a dev machine's rates.
- If the supervisor dies, its programs go with it (the kill-on-close job, ADR 0036), so
  nothing is left writing to a pipe that nobody reads.
- `uninstall` and `service remove` look in two folders for a process's log, and in each
  instance's `data_root`.
