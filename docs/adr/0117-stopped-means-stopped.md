# 0117. Stopped means stopped

- **Status:** accepted
- **Date:** 2027-01-02
- **Task:** [I-198](../issues.md#i-198) · Builds on [ADR 0026](0026-kilnd-daemon-and-local-api.md),
  [0054](0054-desktop-app-shell.md), [0093](0093-windows-installer.md) and
  [0116](0116-one-use-of-a-database-at-a-time.md)

## Context

`kiln shutdown` stops everything, and the setup and the uninstaller run it before they touch Kiln's files. Right after
the app was opened it said "stopped" while Kiln was still coming up. In 22 of 60 tries something still ran:

- **`kilnd`, four times.** It had been started but didn't answer yet, and "doesn't answer" was taken for "doesn't run".
- **`kiln web start`, eighteen times.** The app asks for it when it opens. Nobody waited for it, and it went on to start
  the web server.

Nothing checked at the end what was left. A setup then meets files in use, and `uninstall --keep-data` could copy a
database's folder while the server came up on it: a copy of two moments, called good.

## Decision

1. **What is under way ends first.** The daemon's jobs are waited for, and the shutdown takes the change lock: a service
   between two versions, cut off there, would have no way back. After a minute it gives up, names the command, and has
   stopped nothing. A change that waited for its turn meanwhile is refused before it begins. Commands of a project that
   the app runs (`kiln run`) are stopped. Reads and previews end with the daemon.
2. **Starting and stopping have a lock each**, in `%APPDATA%\Kiln\locks`.
   - Whoever starts something in the background has a share of the first until it can be found: its PID is written, or it
     listens. That is in `SupervisorHandle::start` and `update`, `WebServer::start` and `restart`, `kiln daemon start`,
     `kilnd` itself and the app, so the login item, a repair by `kilnd`, a job and a terminal all pass it.
   - A shutdown takes the second lock, which turns newcomers away, and then the first one alone. Now nobody is starting
     anything. It keeps both until it ends, and an uninstall until the folders are gone.
3. **A command that began before a shutdown starts nothing after it.** Each shutdown that stopped Kiln is counted. A program
   notes the count as it begins, and is refused when it is another one by the time it wants to start something. A shutdown
   that gave up cancels nothing. A count and no time of day: a clock that is set back would lock Kiln out.
4. **While a setup replaces files, nothing starts either.** The setup gives `kiln shutdown` its process number in
   `KILN_SETUP_PID`, which an older Kiln doesn't look at. The note is over when the setup deletes it, when that process has
   ended, or after half an hour.
5. **"Stopped" is checked.** What runs is noted first, from Kiln's own records: the supervisors, every program they run, the
   web server. After stopping, all of it has to be gone, and nothing that serves may run from Kiln's folder: PHP workers,
   the web server, services. `kilnd` is known by its lock, which it holds from its first moment to its last. What is still
   there after 15 seconds is named, and the exit code is 1. So is a web server that was started in an administrator's
   terminal: an ordinary `kiln shutdown` can't end it, and used to overlook it.

## Nobody is locked out

- The system lets go of a process' locks however it ends. A shutdown that is killed blocks nothing.
- A setup that is killed, hangs or never cleans up blocks for as long as its process lives, and never for longer than half
  an hour. Another program with its number isn't taken for it, as the time it began is noted too.
- The count is swapped in whole. Whatever it is, a program that begins after the shutdown sees the same one again.

## What isn't stopped

What the user or an editor runs themselves: `kiln mcp`, a database's client, `php artisan` in a terminal. The setup
moves such a `kiln.exe` aside (ADR 0096 §5), and it carries on.

## Alternatives

- **Only the change lock (`kiln.lock`).** `kilnd`, the app and `kiln app start` don't take it, and it is let go while Composer
  runs in a new project.
- **Ending whatever is found.** A database that is ended hard has to recover, and a change that is cut off is half made.

## Not covered

- After `kiln uninstall` has deleted Kiln's folders, its programs are there for a moment longer, until the uninstaller deletes
  them too. Nothing blocks a start in that moment: where that would be written is gone.
- The first update from 0.1.9 or older runs that Kiln's `shutdown`.

## Consequences

- A command that is refused says why, with what to do.
- A setup that meets a Kiln that can't be stopped changes nothing and says so, as before. It used to miss this case.
- Each shutdown is in `%LOCALAPPDATA%\Kiln\logs\shutdown.log`, with the setup's own line: a silent setup shows its steps to
  nobody.
