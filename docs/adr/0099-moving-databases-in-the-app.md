# 0099. Moving databases in the app: one job that kilnd keeps, found again by asking it

- **Status:** accepted
- **Date:** 2026-12-25
- **Task:** milestone 2 of the [roadmap](../internal/ROADMAP.md) · Builds on
  [ADR 0097](0097-copying-databases.md), [0091](0091-database-servers-kiln-doesnt-run.md) · Adds to
  [0053](0053-api-v2-and-json-output.md) §1 and §4

## Context

`kiln migrate` finds other tools' database servers and copies from them, in the terminal only. The
people it is for come from DBngin, Herd or XAMPP, and use an app. What the app needs and didn't have:

- **A copy takes minutes.** The user leaves the page or closes the window meanwhile. A page is gone when
  another one is opened, so nothing it holds or drives can be what keeps the copy going.
- **Several databases, some under another name.** `--as` named the copy of one database per command. The
  page would have had to run several commands, one after the other or at once.
- **States to show per database.** They were only in sentences meant for reading.
- **A failed copy ends the command in an error,** with the report of the others beside it.

## Decision

1. **The API:** `migrate.scan` reads `kiln migrate scan`, and `migrate databases` may run as a job that
   asks first. Attaching a server stays as in ADR 0091: its password is staged, never an argument.
2. **One command copies everything chosen.**
   - `--as` may be given once for each database: `--as shop=shop_2`. `--as shop_2` still names the
     copy of the one database given. Two copies that would get one name are refused before anything
     is made.
   - The preview's end carries the plan as data: for each database its size, its new name, whether it
     is `ready`, `replaces` an unfinished copy of Kiln's, or is `blocked`, and why.
   - A new kind of line in `--json`, `item`, says where one of several things is: a database is
     `waiting`, `reading`, `loading`, `checking`, then `verified`, `copied`, `failed` or `skipped`. The
     sentences stay for the terminal; the app never reads them.
3. **The job is what remembers.** kilnd already keeps each job with its lines (ADR 0053 §4). The page
   asks `jobs.list` for a copy when it opens, and follows it with `jobs.get` and the events after.
   Nothing new is stored, in the state database or elsewhere.
   - A job keeps 1,000 lines. A big copy says more, and the lines after that were lost to a page opened
     later. Now the oldest line that only told of progress makes room.
   - A copy may run for 24 hours, not a job's usual two.
   - If kilnd was started again meanwhile, the page says it doesn't know how the copy ended. It
     doesn't guess, and never shows such a database as verified.
4. **The page,** reached from Services, from onboarding's Projects step and from Settings. It isn't in
   the sidebar: most people need it once. Its steps are find, choose, preview, copy with one meter and a
   row for each database, and the result, which then offers each site its copy.
   - "Leave them there" is as prominent as copying: an attached server is a full answer.
   - A database whose name is taken isn't ticked. Ticking it asks for another name; there is no way to
     replace one.
   - Only a verified copy's sites are offered to move, one at a time, through the wiring dialog. A copy
     that isn't verified shows its differences and leaves its sites on the original.
   - The progress is on that page alone. While a copy runs, Services has the way back to it.
5. **A dialog stays open, with what was typed, until its command worked.** The dialogs of a single
   command closed on a failure too, except where one had been taught otherwise. `confirm()` now answers
   whether the change was made, so a dialog that leads to a question comes back when it is called off.

## Consequences

- Closing the window doesn't stop a copy. Shutting Kiln down does, as in the terminal, and the next try
  makes that database again.
- A finished copy's result is there until the user moves on, 20 more jobs have run, or kilnd stops.
- Whoever reads `--json` may see `item` lines and must pass over kinds it doesn't know.
- Copying between two of Kiln's own servers, such as MySQL 8.4 to 9.7, is on the same page since 2026-12-26:
  reached from the server's Databases tab, or from "Kiln's own" in the list, which is there once two of them
  could take each other's databases.
- A running copy can be stopped since [ADR 0109](0109-stopping-a-copy.md).

## Alternatives considered

- **One job for each database, queued by the page.** Leaving the page would have stopped the rest.
- **One job for each renamed database, all at once.** Several dumps would run side by side, and the
  preview, the meter and the result would each be put together from parts.
- **A table of migrations in the state database.** It would outlive a restart of kilnd, but the copy
  doesn't, and the format can't be changed back ([open decision](../internal/ENGINEERING_DECISIONS.md#open)).
- **Reading the states from the command's sentences.** A changed word would have broken the page, and
  "copied, but NOT verified" is the one that mustn't be misread.
