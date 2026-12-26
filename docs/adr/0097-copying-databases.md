# 0097. Copying databases into Kiln, checked row by row, the source only read

- **Status:** accepted
- **Date:** 2026-12-24
- **Task:** the user asked for moving from Herd, DBngin and others, databases first · Builds on
  [ADR 0037](0037-service-ports-and-coexistence.md), [0049](0049-data-safety.md),
  [0086](0086-automatic-snapshots.md), [0091](0091-database-servers-kiln-doesnt-run.md)

## Context

A developer who moves to Kiln has databases somewhere else: in DBngin, Herd, XAMPP, a container
or a Windows service. Kiln can attach such a server (ADR 0091) and dump and load a database
(ADR 0049), one command at a time, with nothing to say whether the result is the same. What
goes wrong in practice:

- a collation or an extension the new server doesn't have;
- views and triggers owned by an account that isn't there: they load, and fail when used;
- MariaDB's dumps, whose first line MySQL's client refuses;
- a load that stops half way and leaves a database that looks whole;
- loading over a database that was in use.

## Decision

1. **`kiln migrate scan`** lists the MySQL, MariaDB and PostgreSQL servers on this PC that aren't
   Kiln's, and changes nothing.
   - Running ones are found by who listens, not by where a tool is thought to be installed. MySQL
     and MariaDB name their version to anyone who connects, before a login.
   - DBngin's stopped ones come from its own list, `Data\DBEngines.json`. DBngin documents
     neither the file nor its keys: what doesn't read is left out, its `Status` isn't believed,
     and a list Kiln can't read is said so.
   - Stopped Windows services are named. Other tools' stopped servers can't be seen, and Kiln
     says to start them.
2. **`kiln migrate databases <from> <to> [database…] [--as <name>]`** copies databases from an
   attached server, or one of Kiln's own, into one of Kiln's own. It shows what it will do and
   asks. Found out before anything is made:
   - whether the versions fit: PostgreSQL goes to the same major version or a newer one;
   - whether the destination has the collations, storage engines and extensions each database
     uses. The destination is asked, not a table of versions kept in Kiln, which the next
     release would make wrong;
   - whether the name is free, and whether two tables differ only in capitals.

   A database that can't be copied is listed with the reason, and the others go on.
3. **The way:** the source's own tool dumps to a file; the file is loaded into a database made
   for it. Five things are changed on the way, never inside a row:
   - MariaDB's first line, which MySQL's client doesn't know;
   - the accounts of views, triggers, routines and events, which become the one that loads them;
   - the collation those were made under, when the destination lacks it. MariaDB 11.5 and later
     writes its own on every one, so no database with a view would go to MySQL. They get the
     same character set's `unicode_ci`, and Kiln says so. A table's own collation is never
     changed: that could merge values that were different, so the database is refused;
   - the mode `NO_AUTO_CREATE_USER` before triggers and routines, which MySQL 8 no longer has
     ([I-154](../issues.md#i-154));
   - the database's own name, in the one place a dump has it ([I-123](../issues.md#i-123)).
4. **Verified means compared.** Kiln dumps the copy again, and compares each table's rows with
   the dump that was loaded: how many, and a hash of their values that doesn't depend on their
   order. Views, routines, triggers and the like are compared by name.
   - The dump is the reference, not the source, which may have changed since.
   - Both dumps are read by the same code, so what it missed in one it would miss in the other. The
     list of tables the source gives is a check on that.
   - A copy that isn't the same is kept, called *copied, not verified*, with the differences and
     its dump file. The user decides.
5. **What is never done:**
   - The source is never written to.
   - A database that is already there is never replaced: `--as`, or drop it yourself.
   - A copy that fails is taken away again, unless something else has made tables in it meanwhile.
   - One exception: before Kiln makes a database it writes a note, and deletes it when the
     database is whole. A note without a running `kiln` behind it means a copy that was cut off,
     and the next try replaces that one. It keeps a snapshot first, as someone may have used the
     database since, and `kiln db drop` deletes the note with the database.
6. **`kiln service attach` without `--bin`** uses the server's own tools, found from its running
   program. MySQL 9's client can't log in to an older server that uses `mysql_native_password`.
   The app's field for that folder is gone: kilnd never took it (ADR 0091 §3).
7. **The change lock** isn't held: a big database takes many minutes. The note is locked
   instead, so two copies never fill the same database.

## Consequences

- The same way serves every source, and an upgrade of Kiln's own, such as MySQL 8.4 to 9.7.
- New on disk: `%LOCALAPPDATA%\Kiln\migrations`, with dumps while they are used and notes of
  unfinished copies. Kiln's state database doesn't change.
- A copy needs room for the dump and the database, and takes two dumps and a load.
- Not copied: accounts and their rights, and server settings.
- The check doesn't compare the text of views and routines, which each server version writes
  its own way. MySQL to MariaDB, or back, may show a difference where a number is only written
  otherwise.
- Not yet: stopped Herd servers. The app's pages are [ADR 0099](0099-moving-databases-in-the-app.md),
  containers [0108](0108-databases-in-containers.md), Redis, MongoDB and SQLite
  [0113](0113-redis-mongodb-and-sqlite.md).

## Alternatives considered

- **Copying the data folder.** Rejected: only the same version opens it, only while the server is
  stopped, and it brings the whole server.
- **Counting rows on both servers.** Rejected as the check: a source in use changes meanwhile, and
  equal counts hide changed values.
- **Piping the dump straight into the client.** Rejected: a dump that fails half way would
  already have made half a database, and nothing would be left to compare with.

## Amended 2026-12-26: what a second review found

1. **Two dumps that round alike.** §4 compares a dump of the source with one of the copy. Both write a `FLOAT` with
   six digits, so a changed value looked the same (I-180). The source is asked which values its text doesn't
   hold. They are named in the plan, and the copy isn't called verified.
2. **Which server it is** (I-181). A name and a port aren't one. The program on the port of Kiln's instance has to
   be Kiln's; the one on an attached server's port must not be. The two servers of a copy are asked who they
   are, and Kiln stops when that is the same or can't be told. Attached servers' ports count as taken.
3. **The note of an unfinished copy** (§5) holds the database's mark, as worktrees' databases have (ADR 0098). Only
   the database with that mark is replaced (I-184). A note of 0.1.6 has none: Kiln can't tell, and refuses.
4. **`NO_AUTO_CREATE_USER`** is left out for MySQL 8 and later only (I-182).
5. Of several events every one is changed and compared, not only the first (I-187).
6. What a copy changed (accounts, collations, that mode) is in its report, so the app shows it (I-186).
