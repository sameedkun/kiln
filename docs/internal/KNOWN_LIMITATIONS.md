# Known limitations

What Kiln doesn't do, or does only in part, as of 2026-12-24. Bugs are in [issues.md](../issues.md).

## Platforms

- Windows 11 on x64 is what is used and tested. Windows 10 should work and is untested. ARM isn't built.
- On Linux only the command line builds and is tested. macOS isn't supported.
- The installer isn't code-signed: SmartScreen warns, and Smart App Control blocks it.

## Data

- Snapshots are on the same PC, so they aren't a backup. MySQL, MariaDB and PostgreSQL only.
- Loading a dump of a whole server asks first, but takes no snapshots.
- `kiln service remove --delete-data` deletes the instance's snapshots too.
- `kiln shutdown` and `kiln uninstall` don't wait for a database that is being loaded.
- There is no command to run a data folder kept by `uninstall --keep-data` again.
- After a Kiln with a newer state format has run, an older one refuses to start.

## Copying databases

- In the terminal only; the app has no pages for it.
- DBngin's stopped servers are listed from a file DBngin doesn't document. Copying from a running
  DBngin server uses the same way as any other server, and hasn't been tried with DBngin itself.
- Herd's stopped servers can't be seen. Containers are found by their published port only.
- A MariaDB database whose tables use a collation only MariaDB has (the default since 11.5) isn't
  copied to MySQL. It goes to a MariaDB service.
- Accounts, rights and server settings aren't copied. The text of views and routines isn't compared.
- Between MySQL and MariaDB a difference may be reported where a number is only written otherwise.

## Projects

- A worktree is checked out and served, and nothing more: no `.env`, packages or database.
- `composer.json` and `.php-version` don't choose the PHP version; `kiln.toml` and `kiln isolate` do.
- One site per folder. A repository with several apps is linked folder by folder.
- Rust, Go and Python apps are reached through `kiln proxy`, started by hand.

## AI assistants

- `kiln mcp` reads sites, services, logs, requests, history and Doctor. With changes allowed, it starts,
  stops and restarts services and undoes changes. Nothing else.
- Changes are allowed for every assistant or none, and there is no record of which one made them.

## The app

- "Go to…" (Ctrl+K) in the title bar does nothing yet.
- No SQL queries, and no detail of a single request beyond its time and status.
