# 0113. Copying Redis key by key and MongoDB with its own tools; SQLite stays with its project

- **Status:** accepted
- **Date:** 2026-12-26
- **Task:** milestone 2 of the [roadmap](../internal/ROADMAP.md) · Adds to
  [ADR 0097](0097-copying-databases.md), [0099](0099-moving-databases-in-the-app.md) and
  [0108](0108-databases-in-containers.md)

## Context

`kiln migrate databases` copied MySQL, MariaDB and PostgreSQL. DBngin runs Redis and MongoDB too, and projects
with Docker nearly always have a Redis. What each needs is unlike SQL:

- **Redis** has sixteen numbered databases, no names. Number 0 is what every app uses, so on both sides it
  likely holds something: sessions, a cache, jobs that wait. Keys end by themselves. Its values have no text form
  that keeps every byte, and `redis-cli` prints them with a line break added.
- **MongoDB** has names and no SQL. Kiln has its shell, `mongosh`, for a clean shutdown. In the shell, the whole
  numbers 5, `Long(5)` and 5.0 can become the same number, so a copy made there could change types without a word.
- **SQLite** is a file, usually inside the project.

## Decision

### Redis

1. **Kiln speaks Redis's protocol itself** (`kiln-services`, `resp.rs`): one connection to each server, nothing
   written to the disk, no password on a command line.
2. **A database is a number.** `kiln migrate databases old redis-8.10` copies each number that has keys into the
   same number; `--as 0=5` puts one into another.
3. **Each key as it was at one moment,** not the whole database at one. Under `WATCH`, Kiln reads its time and its value through the commands an
   app uses, then its serialised form (`DUMP`). If the key changed in between, it is read again. The serialised
   form goes to the destination with `RESTORE`.
   **Then the source is looked at again,** every key, while other connections watch them all. A job that
   moved from one list to another meanwhile can be in the copy twice or not at all, with each key as it was
   read. Only if the source is the same as the copy at one moment is it called verified. Otherwise Kiln says what
   changed, and to stop what writes to it.
   **The source must go on serving its apps meanwhile.** Redis goes through all a connection watches for each key it
   is to watch as well, and serves nobody until then: 40,000 keys on one connection kept others waiting for 5.5
   seconds. So each connection watches about 1,000, a hundred with one command, and Kiln uses at most a quarter of
   the connections the server has left. A database with too many keys for that is copied and not called verified.
   **A key's end counts as a change** to who watches it. Those that end soon are compared, but not watched. If one
   ended during a look all the same, the next look leaves out more of them.
4. **Verified means compared by value.** The copy is read back through the same commands. Serialised forms can't
   be compared: two versions of Redis write the same value differently. A kind of value Kiln can't read that way
   (vector sets, arrays, those of modules) is refused before anything is copied. A hash whose field ended by
   itself is the same only if all its other fields are.
5. **Times are kept.** A key's time is worked out from what is left of it, so a container's clock doesn't matter.
   One that is about to end counts as ended: `RESTORE` takes 0 for "never". The times of a hash's fields (Redis
   7.4) are inside the serialised form, by the source's clock: if that is more than two seconds apart from this
   PC's, such a copy isn't called verified.
6. **Whether the destination reads the source's form is asked of it,** with one of the source's values and a time
   that is already up, which makes no key. An older Redis refuses what a newer one writes.
7. **Nothing in the destination is ever replaced or emptied.** A number with keys in it is refused. `RESTORE` is
   sent without `REPLACE`. When a copy fails or is stopped, Kiln deletes only keys it made that still have the
   value and the time it gave them, checked under `WATCH` again. `FLUSHDB` and `MIGRATE` are never sent.
8. **A copy that was cut off is gone on with, not made again,** unlike a SQL one: Kiln can't snapshot a Redis
   database first. Every key that is there has to be the source's, with its value. Otherwise something else may
   use the number, and it is refused.
9. **Refused:** a cluster's member, a sentinel, and Garnet, which answers that a list has no serialised form.
10. **The source and the destination must be two servers,** as for the SQL ones
    ([ADR 0097](0097-copying-databases.md), amended). Redis (`run_id`) and MongoDB (its process's own number) are
    asked, and no answer is a refusal.
11. **Each database is copied over connections of its own:** a server may close one that was idle, and one that broke
    is of no use to the next database. If another server answers by then, or it was started again, Kiln stops.
12. **The note of an unfinished copy holds no mark,** unlike a SQL one's. Neither a number of Redis nor a database
    of MongoDB has one that tells it from the next of its name. What is in it decides, as above.

### MongoDB

1. **`mongodump` and `mongorestore`** write and read documents as the server has them, byte for byte. They are
   MongoDB's Database Tools, Apache-2.0, and not in the server's archive. Kiln pins them and downloads them (46
   MB) for the first copy, after the question.
2. **The way is ADR 0097's:** dumped into a folder, loaded into a database that isn't there, dumped again and
   compared: the count and the hash of each collection's documents in any order, its options and its indexes. The
   note of an unfinished copy is the same too, but a name isn't an identity: an unfinished copy is only made
   anew if everything in it is in the original's dump. Otherwise something else may use it, and it stays.
3. **A copy that breaks off is looked through before it is dropped.** MongoDB makes a database when something is
   first written to it, so an app may have written there too. If anything in it isn't in the dump, or that can't be
   told, it stays, unfinished. After the drop Kiln looks again, as what an ended tool had sent can still arrive.
   The drop itself asks once more, in the same call: if a collection came or went since before that look, or one has
   another number of documents, nothing is dropped. **What that can't see,** in the seconds between: a document that
   was changed in place, or one removed for each one added; and whatever is written in the instant between the
   count and the drop.
   `admin`, `config` and `local` are never copied into, nor dropped.
4. **The password** goes to the tools on their standard input, and to the shell through the environment: it is
   on no command line and in no file. The tools end with `kiln`, and the next copy clears away what an ended one
   left on the disk.
5. **Whether the source rested can't be told.** `mongodump` reads one document after the other, and a server that
   runs alone, as a developer's does, has nothing like Redis's `WATCH`. "Verified" says that the copy is what was
   read. The plan says to stop what writes to the source, and the result that Kiln can't tell whether something did.
6. **Refused before anything is made:** a server older than 4.2, which the tools don't read; a sharded cluster; two
   collections that differ only in capitals, whose dumps would be one file on Windows.

### SQLite

1. **No copying.** A project's own file is in its folder and comes along with it. For a worktree Kiln copies it
   already ([ADR 0098](0098-worktrees-ready-to-use.md)).
2. **What did go wrong is the `.env`.** A project that was copied or moved can still name the old file by its full
   path. `kiln doctor` said that file doesn't exist and offered `kiln init`, which would have made an empty one
   there, as if the data were gone. Both now name the project's own file with data in it: the one of the same
   name first, then Laravel's usual one. If the old file is still there too, the doctor names both and tells
   nobody to switch.
3. **Not into MySQL or PostgreSQL.** SQLite's columns take any type, dates are text or numbers, and constraints
   are looser: such a copy needs decisions about the project's schema, and can't be verified by comparing it with
   the original. Laravel's migrations make the tables, and the project knows how to fill them.

## Consequences

- `--json` gets new fields and no changed ones: `keys`, `expired`, `collections` and `documents` beside `tables`
  and `rows`.
- `kiln service attach` takes `redis` and `mongodb`, and `kiln db list` lists both.
- Not copied: accounts, server settings and Redis's functions (Kiln says how many). Copied but not compared: of a
  stream's groups, who its consumers are and which entries wait for each; their numbers are.
- The original should rest meanwhile: neither tool copies a whole database at one moment.
- Kiln's first version of this was reviewed by someone who wasn't told what it should do. They found ways to
  lose data and a false "verified" that its tests had passed; each has a test now.
- A large MongoDB database shows no progress while it loads: the tool says little about it.
- A site moves to a copied Redis with every number it uses or not at all, as its `.env` has one address for them.

## Alternatives considered

- **Redis: a snapshot file** (`redis-cli --rdb`), loaded into a server of Kiln's. Rejected: the source has to
  write out its whole memory, older ones over their own file on the disk, and the file replaces every database of
  the server that loads it.
- **Redis: `MIGRATE` or replication.** Rejected: `MIGRATE` deletes at the source unless told otherwise, and a
  replica's own data is thrown away when it begins.
- **MongoDB: through `mongosh`.** Rejected for the types above.
- **MongoDB: `dbHash` on both servers.** Rejected as the check: it blocks writes on the source, and compares with
  the source as it is now, not with what was copied.
