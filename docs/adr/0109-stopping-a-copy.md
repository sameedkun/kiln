# 0109. Stopping a copy of databases

- **Status:** accepted
- **Date:** 2026-12-26
- **Task:** milestone 2 of the [roadmap](../internal/ROADMAP.md) · Changes
  [ADR 0084](0084-site-commands.md) §4 and closes a gap of [ADR 0099](0099-moving-databases-in-the-app.md)

## Context

A copy of a large database takes an hour, and the app had no way to end it. kilnd stopped only `kiln run`
jobs, by ending their process: done to a copy, that leaves a database half full, and the dump on the disk.

## Decision

1. **A copy is asked, not ended.** kilnd starts it with a pipe as its standard input and says so
   (`KILN_STOP_ON_STDIN`); one byte is the request. The end of the pipe isn't: a copy goes on without kilnd,
   as before.
2. **It ends where nothing is half-made.** It looks between two steps, and while it reads and loads. The
   database being filled is taken away by the same steps as after a failure, with its dump. One that is loaded
   whole stays, and is called "copied, not verified" if the comparison was cut short. Those that wait aren't
   begun, and say so.
3. **`jobs.stop`** works on such a job, and `stoppable` says so. A preview has nothing to stop, and every other
   change still can't be stopped: they are short, and half of one is worse.
4. **The page asks first,** in words that say what stays and what goes.

## Consequences

- The server finishes the statement it is in, so a stop can take some seconds.
- In a terminal, Ctrl+C ends a copy at once, as before. The next one of that name replaces what is left.
- Checked on real MySQL while reading, loading and checking (`tests/databases.rs`). PostgreSQL's way is the
  same code with other programs, and wasn't tried.
