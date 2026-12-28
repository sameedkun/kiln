# 0116. One use of a database at a time

- **Status:** accepted
- **Date:** 2026-12-26
- **Task:** [I-194](../issues.md#i-194), [I-195](../issues.md#i-195), [I-196](../issues.md#i-196) · Builds on
  [ADR 0079](0079-snapshots-and-tinker.md), [0086](0086-automatic-snapshots.md) and
  [0097](0097-copying-databases.md)

## Context

Dumps and snapshots don't take the change lock: a big database takes minutes, and nothing of Kiln's changes. So one
could be made while a rollback, a restore or a copy was filling the same database. It then had the tables that were
there at that moment, and Kiln called it a snapshot. In the test 80,000 of 400,000 rows were kept that way.

And a filling can be cut off: `kiln shutdown`, which every update of Kiln runs, stopped the server under it; a PC goes
off; a terminal is closed. What was left looked like a database.

## Decision

1. **A lock for each database**, held while Kiln fills or reads it, and let go however the program ends. Readers share
   it. A filling has it alone.
   - What reads waits for the filling: `dump`, `snapshot`, copying from it, a snapshot before a step. The daily one comes
     an hour later instead.
   - What fills waits for readers at most half a minute, then says so and hasn't begun. It holds the change
     lock, and a dump of many gigabytes mustn't hold up everything else.
   - A server has two locks more. A load of the whole server has both alone. Every other use of it has a share of the
     first; every load of one database has a share of the second, and a dump of the whole server has that one alone. So
     such a dump waits for loads and is in no other reader's way.
   - Copies, to a worktree or from another server, hold no change lock and wait as long as it takes.
   - Locks are files in `%APPDATA%\Kiln\locks`. They say nothing and are never deleted: a deleted one that somebody still
     holds would be no lock.
2. **A note for each filling**: `%LOCALAPPDATA%\Kiln\loading\<service>--<database>.json`, with what fills it and the
   snapshot of what was there before. It is on the disk before anything is dropped, and deleted when the database is
   whole. A note whose lock nobody holds is of a filling that was cut off. A load of a whole server has one too.
   - `kiln db list`, `kiln doctor` and the service's page say so, and how to put it right.
   - **Several in a row are all kept, oldest first.** Only before the first was the database surely whole. What a later
     one found may have been a part, or weeks of work on a database that was fine. Kiln can't tell, so it names both
     snapshots and says which is which. The limit on automatic snapshots deletes none of them.
   - **What ends it:** a rollback to a snapshot from before the first, `kiln db drop`, a copy from another server, and
     `kiln db accept <service> <database>`: "it's right as it is". That one keeps the snapshots for good.
   - **What doesn't:** a load that fails and is put back; a file loaded over the database, as it may have only some of the
     tables; a rollback to a snapshot that was taken since.
   - Such a database isn't copied, neither to a worktree nor to another server. A snapshot or dump of it is made,
     with a warning: refusing would leave it without daily ones.
   - It goes with the service. If that is removed and its data kept, Kiln says it then.
3. **`kiln shutdown` and `kiln uninstall` wait** until nothing is being filled, at most about ten minutes, and say for what. An
   installer mustn't hang for ever on a database that hangs, and what is cut off can be put right.
4. **A dump gets its name when it is whole and on the disk**, as a database is dropped on the strength of it. Until then
   it is `<name>.<number>.part`. A rollback first looks whether the snapshot ends as a whole one does: an older Kiln could
   leave half of one. In the snapshots folder, parts a
   day old are deleted.
5. **A rollback makes a database that is gone.** It used to fail, as there was nothing to take a snapshot of first; that
   is what a rollback cut off at the wrong moment leaves.

An older Kiln knows neither locks nor notes and isn't disturbed by them.

## Consequences

- What other programs do to a database isn't seen: an app, or a client of the user's own.
- Copying databases from another tool's server keeps its own note (ADR 0097 §5), which means something else: the next copy
  replaces that database. It takes the locks of this one.
- Redis and MongoDB have no snapshots, and their copies keep their own rules (ADR 0113).
- An attached server that tells `Shop` from `shop`, as MySQL in a Linux container does, has one note for both.
- When Windows shuts down it doesn't wait. The note says it afterwards.

## Alternatives considered

- **The change lock for dumps and snapshots.** A daily snapshot of a big database would hold up every other change for
  minutes.
- **Loading into a new name, then renaming.** It would never leave half a database. MySQL and MariaDB have no rename for
  a database, only for each table, without its triggers and views.
- **Refusing a snapshot instead of waiting.** The daily one and those before a step would fail for a reason that is gone
  a moment later.
