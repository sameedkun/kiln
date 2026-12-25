# 0107. A site's queue: what waits, and what failed

- **Status:** accepted
- **Date:** 2026-12-26
- **Task:** milestone 5 of the [roadmap](../internal/ROADMAP.md), seeing what a site does ·
  Beside [ADR 0060](0060-dev-processes.md) (the queue worker) and
  [ADR 0105](0105-queries-per-request.md)

## Context

A queued job that fails leaves nothing on the page that made it, and one that waits because no worker
runs looks the same as one that was lost. Laravel keeps both in the app's own database, Redis or a file, and
shows them with `queue:failed` and `queue:monitor` in a terminal.

## Decision

1. **Ask the app.** One PHP run in the project, with its own PHP, starts Laravel and asks its queue and
   its list of failed jobs. Kiln doesn't read the tables: an app may keep them anywhere.
2. **`kiln queue show <site> [id]`**, and `queue.get` for the app: how many jobs are in the connection's
   own queue, in every queue of a database connection, and in those of jobs that failed; whether Kiln runs
   a worker for the site; the newest 50 failed jobs, each with the first line of its error, and one in full.
   - **Never what a job was given.** The payload has it; only the job's name is taken from it.
3. **`kiln queue retry <site> <id|all>`** is Laravel's own `queue:retry`. That command ends well for a job
   it can't find, so Kiln looks first, in the same run, and says so.
4. **`kiln queue forget <site> <id|all>`** deletes, and asks first: a deleted job can't be run again.
5. **A Queue tab** for Laravel sites. Tinker moves into Commands: both run code in the project, and the tabs
   fit the smallest window again.
6. **Nothing is kept or watched by Kiln.** It is read when it is looked at.

## Consequences

- Each look starts the app: some hundred milliseconds.
- Where the queue's server isn't running, that is said, after the four seconds the wait is limited to.
- Horizon's own queues are counted only if a job of them failed; Horizon has a page of its own.
- It says what Kiln's worker should be doing, not whether somebody runs another one in a terminal.
- Assistants don't get this yet: an error's text can have anyone's data in it.

## Alternatives considered

- **Reading `failed_jobs` with Kiln's own database client.** Rejected: wrong for every app that keeps them
  elsewhere, and its connection would have to be found out first.
- **Parsing `queue:failed`.** Rejected: it is a table for people, and changes between versions.
