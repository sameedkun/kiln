# 0094. Services close by themselves when Windows shuts down

- **Status:** accepted
- **Date:** 2026-12-22
- **Task:** [I-111](../issues.md#i-111), from the exit run (P4-14); the user asked for it before a
  stable version · Builds on [ADR 0014](0014-php-cgi-supervisor.md),
  [0036](0036-service-framework.md), [0048](0048-kilnd-and-services.md)

## Context

At every shutdown, restart and sign-out, Windows ended Kiln's programs one by one while the
supervisors still ran:

- **Databases were killed.** MySQL recovered at the next start. Redis came back with its last
  save, without the queued jobs and sessions since.
- **An error box appeared:** "php-cgi.exe - Application Error (0xc0000142)", four times, once
  per PHP worker. The supervisor took the workers Windows had ended for crashed ones and
  started them again at once, and Windows refuses new programs in a session that is ending.

Two facts shape the answer:

- A program with no window isn't told of a shutdown: Microsoft documents that a console
  handler gets no shutdown event once `user32.dll` is loaded, which Kiln's own calls need.
- Since no program can be started any more, `mysqladmin shutdown`, `redis-cli shutdown` and
  `pg_ctl stop`, which Kiln uses otherwise, can't be relied on then.

## Decision

1. **A window that is never shown** (`kiln_sys::session`) in `kilnd` and both supervisors hears
   `WM_QUERYENDSESSION` (always answered yes) and `WM_ENDSESSION`. Windows waits while it
   answers. If this takes more than a few seconds, Windows' own screen says "Kiln is closing
   your databases" and offers to go on.
2. **The order is set** (`SetProcessShutdownParameters`): `kilnd` first, then the supervisors,
   then everything they run, which keeps Windows' default. So a database is still up when its
   supervisor hears.
3. **Services are asked without starting anything** (a `stop_signal` beside the
   `stop_command`), all at once, and then waited for:
   - MySQL and MariaDB: the named event their server waits on, `MYSQLShutdown<pid>`;
   - Redis: `SHUTDOWN` on its own port, which saves first;
   - PostgreSQL: its signal pipe, a fast shutdown as `pg_ctl` asks for.

   MongoDB keeps its stop command, tried for a few seconds, and then relies on its journal.
   Everything else (Mailpit, RustFS, dev processes, PHP) is ended, as it always is.
4. **Nothing is started or repaired while the session ends**: not a worker by a supervisor, not
   the web server or services by `kilnd`, not `kilnd` by the app. No failure is notified.
5. **It isn't a stop by the user.** `pools.json`, the PID file and what should run stay, so at
   the next sign-in `kilnd` finds the supervisors gone and starts everything again. If a
   program calls the shutdown off after all, the same watchdog does it within a minute.
6. **No error boxes** from Kiln's background programs or what they start
   (`SEM_FAILCRITICALERRORS`): nobody is looking at them, and the failure is in Kiln's logs.

## Consequences

- The supervisor's log says when the session ended, which services were asked and how long
  they took.
- **Checked:** a unit test sends the window Windows' messages; the Scenario sends them to the
  services supervisor and looks for each database's own words for a clean stop. A runner has no
  desktop session to end, so the order and the missing error box were checked by hand at a
  real restart (2026-12-22): `kilnd` and the supervisors heard first, MySQL and Redis closed
  cleanly within 2.9 s, and Windows logged no error box.
- Linux is unchanged: a supervisor there gets a signal, as before.
