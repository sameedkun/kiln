# 0098. Worktrees ready to use, with a database of their own

- **Status:** accepted
- **Date:** 2026-12-25
- **Task:** roadmap milestone 3, parallel work · Builds on
  [ADR 0075](0075-git-branches-and-worktrees.md), [0080](0080-setting-up-a-cloned-project.md),
  [0045](0045-env-wiring.md), [0086](0086-automatic-snapshots.md), [0097](0097-copying-databases.md)

## Context

`kiln git worktree add` (ADR 0075) checked a branch out and served it, and nothing more: no
`.env`, no packages. Made to work by hand, with the project's `.env` copied, it used the project's
database. Two people, or two AI assistants, on two branches then change each other's data, and a
`migrate:fresh` on one empties the main site's.

It also held Kiln's change lock, as every change does. With Composer added, one assistant's install
would stop every other change for minutes.

## Decision

1. **`kiln git worktree add <site> <branch> [--new] [--db shared|empty|copy] [--no-install]`** ends
   with a site that works, or with nothing. In order:
   1. everything that can refuse is checked: the folder, the site's name, the branch, the database;
   2. Git checks the branch out beside the project;
   3. it is linked as `<branch>.<site>`, with the site's HTTPS and its `kiln isolate` pin
      (`kiln.toml` comes with the branch);
   4. its database is made;
   5. the project's `.env` is copied, with `APP_URL` set to the new address and `DB_DATABASE` to
      its database. No other line changes. Keys that still name the project's address are listed;
   6. Composer, the front end and the storage link are done, by the same steps as `kiln init`.
      Services `kiln.toml` lists are left alone: the copied `.env` already points at them.

   This runs the project's own scripts, as `kiln init` does. It doesn't ask first: the branch is of
   a project the user already runs. `--no-install` leaves them out.
2. **The database** is the user's choice:
   - **shared**, the default and what happened before. Kiln says so. Nothing is ever migrated on it.
   - **empty**: made beside the project's, with its character set, and migrated.
   - **copy**: the project's own dump tool, then a load under the new name. The project's database
     is only read. The branch's own new migrations aren't run on it, and Kiln says so.

   It is called `<database>_<branch>`. A name that is there is never taken over: the next one gets
   `_2`.
3. **One of its own is refused, with the reason, when the worktree would go on using the
   project's, or couldn't use its own:** `DB_URL` is set, `config/database.php` doesn't read
   `DB_DATABASE`, the `.env` is committed, the server isn't on this PC or not one Kiln knows, or the
   project logs in as an account that may have no rights to a new database. Once the packages are
   in, **the app itself is asked** which database it uses, before anything is migrated.
4. **SQLite.** Laravel's default is a file inside each folder. Shared, the project's file is named by
   its full path. One of its own is a file in the worktree, copied with `VACUUM INTO`, so that what
   is still in the write-ahead log comes along.
5. **A failed `add` is undone:** the site, the folder, the database, and the branch if it was made.
   Up to the migrations every failure counts; a storage link or front end that fails is only a note.
   If a file in the folder isn't one Kiln wrote, all of it stays, and Kiln says so. This is the one
   place Kiln forces Git to remove a worktree.
6. **`kiln git worktree remove <site> <branch> [--delete-database]`** keeps the database and names it.
   - It is deleted only with that switch, or a yes on a terminal, and only after a snapshot,
     whatever `snapshots.auto` says. No snapshot, no removal.
   - Only a database Kiln made for this worktree can be: Kiln keeps a list (the setting
     `git.worktrees.databases`, by folder). `kiln db drop` and removing its service take it off that
     list, so one the user makes later under its name isn't on it.
   - Not while another site's `.env` names it.
   - An SQLite file in the folder would go with it: it is copied out first, to
     `<worktree's folder>.sqlite` beside it, whoever made it.
   - The database goes last. When Git refuses to remove the folder, the site is served again.
   - A service that runs in the worktree (a queue, Vite) is named, and nothing is removed.
7. **The change lock** is taken only for the moments Kiln's state changes: the link, making or
   dropping the database, the unlink. Each worktree has a lock of its own
   (`%LOCALAPPDATA%\Kiln\worktrees\<site>.lock`), so two commands never work on the same one. Left
   behind unlocked, it means an `add` was cut off.
8. **The app:** "New worktree…" gets the database and the packages; "Remove…" a switch, off, for a
   database Kiln made. A failure is shown in the dialog, which keeps what was typed.
   `git.branches` says which database each worktree has, and why a project's can't have one.

## Consequences

- Two branches run side by side, and a change in one reaches neither the other nor the project.
- What is still shared: Redis, the mail catcher, and any service `.env` names. Kiln says so when the
  cache, the sessions or the queue go through Redis.
- Removing a worktree also removes what Git ignores in it: its `.env`, its uploads. The dialog says so.
- A site called `api.shop.test` gets `<branch>.api.shop.test`; it was `<branch>.api.test`, which
  another project's `api` would have asked for too.
- A linked worktree in a parked folder is one site, not a second one under its folder's name.
- SQLite snapshots are in `%LOCALAPPDATA%\Kiln\worktrees\snapshots`. Kiln doesn't prune them, and
  `kiln uninstall` counts them as the user's data.

## Alternatives considered

- **A database of its own by default.** Safer, but it costs a migration or a copy on every worktree
  and not every project can have one. Assistants get their own default with the MCP tools.
- **Keeping what a failed `add` made.** Rejected: a half-made site is what this replaces, and the
  branch's folder would be in the way of the next try. `--no-install` is there to look into it.
- **Copying `vendor` and `node_modules` from the project.** Faster, but the branch's lock files
  decide what belongs in them.
- **Recording the `.env` in History.** Its undo would fail once the worktree is gone, and the file is
  new, not changed.
- **A table in Kiln's state for worktrees.** Git has the list already; only the database had to be
  remembered, and a setting holds that.
