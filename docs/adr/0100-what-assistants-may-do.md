# 0100. What AI assistants may do, and a record of it

- **Status:** accepted
- **Date:** 2026-12-25
- **Task:** roadmap milestone 3, parallel work · Builds on [ADR 0066](0066-mcp-server.md),
  [0098](0098-worktrees-ready-to-use.md), [0084](0084-site-commands.md), [0079](0079-snapshots-and-tinker.md)

## Context

`kiln mcp` (ADR 0066) lets an assistant read, and with one switch start and stop services and undo
changes. An assistant that writes code needs something else: a checkout, a site and a database of its
own, to try things without disturbing the developer's. One switch for "changes" can't tell that from
rolling back the developer's database, and nothing said which assistant had changed what.

Running tests is the other trap. A `phpunit.xml` without a test database runs `RefreshDatabase` on the
one `.env` names, and empties it.

## Decision

1. **Three levels**, `kiln mcp access read|isolate|change` (the setting `mcp.access`), each with the
   one before. Reading is the default.

   | Level | What it adds |
   |---|---|
   | `read` | Sites, services, logs, requests, history, Doctor, worktrees, databases, snapshots |
   | `isolate` | Make a worktree with its own database, or a database; keep a snapshot; run tests on a database no site uses; change or remove what an assistant made |
   | `change` | The same on what is the user's: roll back their database, share it with a worktree, remove their worktree; and services and undo |

2. **`kiln mcp allow-changes on` means what it did:** its four tools (services and undo), at any
   level, and none of the new ones. `off` means only reading, so it takes the level back too. Setting
   a level turns the older switch off: the level then says all that is allowed.
3. **Each tool says what it needs** in its description, and marks itself as reading or destructive in
   MCP's own way. A tool that isn't allowed isn't listed; called all the same, it is refused, with the
   command that allows it. What is allowed is asked at every call (I-121).
4. **The arguments count, not only the tool.** `kiln_worktree_add` gives a worktree an empty database
   of its own by default; asked for the site's (`shared`), it needs `change`. Removing a worktree and
   rolling back a database need `change` unless an assistant made them.
5. **What assistants made is a list** (the setting `mcp.made`): worktrees by the id Kiln gave them,
   databases by the mark that tells one from a later one of its name (ADR 0098 §6). A folder or a name
   alone isn't enough. Without a mark, as for MySQL on a server Kiln doesn't run, a database counts as
   the user's. Something leaves the list when it is removed, dropped, or made again by someone else. A
   database the user has since pointed a site of theirs at is theirs. The command that makes the thing
   writes it down, not the server: a connection may end before a worktree is done.
6. **`kiln test <site> [--filter <name>]`** runs Pest or PHPUnit only when it can reach no database a
   site uses. It asks the app where each of its connections leads, not only the default one, as a test
   or a migration can name another, with what `phpunit.xml` sets in its environment, so `.env.testing`,
   `DB_URL`, a cached config and a database chosen in code all count. Without `APP_ENV` in
   `phpunit.xml`, tests run as the site does and `.env.testing` isn't read: it asks for that, and for
   `testing` too, and both must be safe. A worktree's own, made by Kiln, is fine. When the app can't
   say, it refuses. So it does for a project that isn't Laravel's, unless `phpunit.xml` names a
   database by a key the project's own settings have too. `kiln run` still runs tests as they are, for
   the user.
7. **The record:** `assistants.log`, beside Kiln's logs and on the Logs page.
   - One line when a change starts and one when it ends (`done`, `failed`), and one for a refusal:
     the time, the program's name as it gives it, the call, the tool, its arguments.
   - Never what a command said, an error, or a test's filter: those can hold anything. The arguments
     are names Kiln has checked.
   - If it can't be written, the change isn't made.
   - 1 MB, then rotated, two older files kept. It is cut off by size, not a history to rely on for
     ever; what Kiln journals is in History as before.

## Consequences

- An assistant can take a task from branch to tested code without touching the developer's checkout,
  site or database, on a level that can't reach them through Kiln.
- **It is not a sandbox.** The levels bound what Kiln does for an assistant. One that may also run
  commands in a terminal can do what the user can, `kiln mcp access` included, and a project's own
  scripts and tests run as the user. The guide says so.
- The level holds for every assistant. Names in the record are what each program calls itself.
- A call answers when its command ends: a worktree with its packages takes minutes, and that connection
  waits. A client that asks for progress hears each step, as some give up on a silent call. Other assistants have a `kiln mcp` of their own.
- `--db empty` for a site of plain files makes a worktree without a database, and says so. Of any
  other project without a database in its `.env` nobody knows, and it is refused.
- On `isolate`, a worktree with its own database is for Laravel apps with their packages installed: only
  those can be asked whether they would share another database. For the rest it takes `change`.

## Alternatives considered

- **A level per assistant.** Its name is only what it says, so it would promise more than it holds.
- **Asking the user at each call.** The assistants' own programs do that already, per tool.
- **Kiln's operation journal for the record.** It holds what can be undone. A test run or a snapshot
  can't, and refusals would have no place in it.
- **Reading `phpunit.xml` alone to judge a test run.** Rejected for Laravel: too much else decides the
  database. It is what is left for other projects, and there an unclear answer is a refusal.
