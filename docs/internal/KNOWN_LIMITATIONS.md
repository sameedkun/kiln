# Known limitations

What Kiln doesn't do, or does only in part, as of 2026-12-26. Bugs are in [issues.md](../issues.md).

## Platforms

- Windows 11 on x64 is what is used and tested. Windows 10 should work and is untested. ARM isn't built.
- On Linux only the command line builds and is tested. macOS isn't supported.
- The installer isn't code-signed: SmartScreen warns, and Smart App Control blocks it.

## Data

- Snapshots are on the same PC, so they aren't a backup. MySQL, MariaDB and PostgreSQL only.
- Loading a dump of a whole server asks first, but takes no snapshots.
- `kiln service remove --delete-data` deletes the instance's snapshots too.
- A rollback or a load that is cut off, as when Windows shuts down, leaves a part of the database. Kiln says so
  afterwards and has a snapshot from before ([ADR 0116](../adr/0116-one-use-of-a-database-at-a-time.md)). `kiln shutdown` and
  `kiln uninstall` wait for a load, at most ten minutes. They don't wait for databases being moved in: copied again,
  those are made anew.
- MySQL 9.7 has no `MD5()` and `SHA1()` until its component is installed. Kiln leaves that to the user; the
  [guide](../guides/troubleshooting.md) says how. A view that uses them can't be copied there before that.
- A database of 3 GB was put through everything on 2026-12-26: 45 seconds for a snapshot, three minutes to roll back or
  load. Larger ones weren't tried.
- Kept data runs again only on the series that wrote it, and needs its space twice for that.
- After a Kiln with a newer state format has run, an older one refuses to start. No release has changed the format since
  the first public one. One that does keeps a copy first, and the [guide](../guides/installing.md#go-back-to-an-older-kiln)
  has the way back, by hand ([ADR 0114](../adr/0114-a-copy-before-the-format-changes.md)). What Kiln learnt since the update is
  lost on that way.
- An older Kiln goes over a newer one only after uninstalling "Kiln's programs only", which keeps all data. One before
  0.1.6 can't start services while an app or a service of your own is set up.
- What an app or another program writes to a database while Kiln loads it isn't kept apart.

## Copying databases

- If kilnd is started again meanwhile, the app can't say how the copy
  ended, and its result is forgotten.
- DBngin's stopped servers are listed from a file DBngin doesn't document. Copying from servers run with
  DBngin's own MySQL 8.4.2, PostgreSQL 18.4 and Redis 7.4 and 8.8 programs was tried; its MariaDB, Herd's servers and XAMPP's
  weren't.
- Herd's stopped servers can't be seen. A container is found by its image's name, or on
  the usual ports. Copying out of real ones is tried on Linux; with Docker Desktop on Windows it isn't.
- Redis: a source that is written to all the time is copied and never called verified. Only into a number without keys, and only to the same version or a newer one. Vector sets, arrays and
  the values of modules aren't copied, nor its functions. Of a stream's groups, only the numbers are compared.
- MongoDB: Kiln can't tell whether something wrote to the source while it was copied, and says so. From 4.2 on, no sharded clusters, no accounts. Two collections that differ only in capitals can't be
  copied. Loading shows no progress. DBngin's MongoDB wasn't tried.
- An SQLite file isn't turned into another kind of database.
- A MySQL 5.7 server or container needs Kiln's MySQL 8.4 installed: 9's programs can't log in to it.
- A MariaDB database whose tables use a collation only MariaDB has (the default since 11.5) isn't
  copied to MySQL. It goes to a MariaDB service.
- Accounts, rights and server settings aren't copied. The text of views and routines isn't compared.
- Between MySQL and MariaDB a difference may be reported where a number is only written otherwise.

## Bringing Herd's sites over

- Tried with one real Herd (2.4 and 2.4.1), also with a site that had a PHP version of its own. What Kiln can't read is
  said to be unknown.
- Herd opens `anything.shop.test` from `shop.test`. Kiln answers only the names it has.
- A proxy gets the target's address as `Host` in Kiln, and its own name in Herd. An app that reads
  `Host` has to read `X-Forwarded-Host`.
- Extra names share their project's HTTPS, so one on plain HTTP in Herd may get HTTPS.
- Changes made to a site's nginx file, Node versions and Herd's services aren't brought over.
- `.env` files aren't changed: while both run, an app's own links lead to Herd's address.
- `--undo` isn't in History; it is on the same page and in the terminal.

## Projects

- A worktree with its own database still shares Redis, the mail catcher and other services with its
  project, and no queue, scheduler or Vite is started for it.
- A worktree can't have its own database when the project sets `DB_URL`, commits its `.env`, logs in to
  its server as an account of its own, uses WordPress, or has a second connection that leads to a database
  that is there, also one it doesn't use. With `--no-install` the second connection isn't looked for.
- Composer's own scripts run before Kiln asks the app about its databases.
- On a MySQL or MariaDB server Kiln doesn't run, `--delete-database` is refused: nothing tells the
  database from a later one of its name. `kiln db drop` deletes it.
- A site whose code or committed config names its database, with nothing in `.env`, isn't seen as using it.
- `composer.lock` decides a worktree's packages; pnpm, Yarn and Bun are named, not run. In a project
  that commits no lock file, Composer and npm write one, which has to be committed or deleted before the
  worktree can be removed.
- A WordPress worktree isn't ready when it is made: `wp-config.php` isn't copied, and Bedrock's `WP_HOME`
  still names the project's site.
- One site per folder. `kiln link --apps` links those in a repository; one added later needs it again.

## Sites that serve themselves

- Kiln installs no Go, Rust or Python, and doesn't install a project's packages.
- One app for each folder. In a repository, workspace members written with more than `folder/*` aren't followed,
  and are named. A Cargo workspace's tools are listed as if they were servers.
- A Vite or Astro front end is served as files until `[app]` names its development server.
- Go and Rust apps don't pick up changed code by themselves; `kiln app restart` or a watcher does.
- An app that listens on every network address goes on doing so. Kiln says it, and can't change it.
- Kiln doesn't read a project's `.env` for its app.
- An app that couldn't start at sign-in, as its drive wasn't there yet, waits for Start on its page.
- `kiln footprint` doesn't count the programs an app runs, such as `go`: they aren't Kiln's. Nor Windows'
  console hosts, about 0.5 MB for each of Kiln's background programs. OPcache's memory is shared by a PHP's
  workers, so it is under "With shared" only: about 23 MB once per PHP version, for one Laravel app.
- A project with an `index.html` at its root is served as files until `[app]` names a command.
- The app runs with the `PATH` Kiln had when it was started from `kiln app start` last.
- Run for real on 2026-12-26, each as its own starter or tutorial makes it, on Windows: Django 6.1, FastAPI
  0.168, Flask 3.1, Next 16.5, Nuxt 4 and Nest with npm, Express 4, a plain Node server, axum, actix-web and Go.
  Each over HTTPS at its name, killed, stopped, and edited where it reloads. Not tried: Bun, Deno, Yarn, uv
  and Pipenv (not on the PC), and any of them on Linux. Repositories: Laravel, Next and Vite with pnpm, Express in an
  npm workspace, axum in a Cargo workspace; Go's only in tests on files.
- Nest's watcher stays up when its server dies, and waits for an edit or `kiln app restart`.
- Next 16.2 and later don't reload edited pages at the site's name before their configuration allows it, nor
  does an older one with a list that lacks the name. Kiln says so.
- A project of files with a script like `node server.js` is taken for a server. The folder with its pages can
  be linked instead.
- Each app on Windows has a small process of Kiln's beside it, for reloaders that use Ctrl+C.

## AI assistants

- The levels bound what Kiln does for an assistant. They are no sandbox: one that may run commands can do
  what the user can, and a project's scripts and tests run as the user.
- One level holds for every assistant. The record has the name each program gives itself.
- A connection waits while a worktree is made or tests run, and a call can't be cancelled.
- `kiln test` asks a Laravel app about its configured connections. A test that makes a connection of its
  own while it runs isn't seen. Other projects are refused unless `phpunit.xml` and the project's own
  settings both name the database.
- On `isolate`, an assistant gets a worktree of a project that isn't Laravel's only when it is a site of
  plain files.
- Not through MCP: linking, PHP versions, extensions, dropping a database, Composer or artisan commands.

## The app

- The queries of a request are recorded for Laravel sites on Windows only, and for web requests, not
  commands or queue workers. Other sites show a request's time and status.
- Unlinking a site, unparking a folder and removing a proxy can't be undone from History: they are Kiln's own
  records, not changes to the PC. Linking the folder again brings a site back without its HTTPS and other names.
- Defining a service of your own that Kiln downloads takes a file. The form changes the rest of one, not its
  address or checksum.
- A page of the app that ran somebody else's script could say yes for the user, to a program of its own as to
  `kiln tinker` ([ADR 0115](../adr/0115-defining-a-service-in-the-app.md)). It loads nothing from elsewhere.
- The design gallery shows the app's components and its tray popup, not its pages. Those are looked at and
  checked in the dev harness, with a made-up Kiln behind them.

- **`FLOAT` values with more than six digits are rounded** in copies between servers, dumps, snapshots and
  worktrees' databases (I-180), as `mysqldump` and `mariadb-dump` write them. Kiln says so and names the columns;
  it doesn't carry them over exactly yet. A dump of every database at once doesn't say it.
