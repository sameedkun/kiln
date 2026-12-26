# Feature matrix

As of 2026-12-26, Kiln 0.1.8. The other tools' columns are of 2026-12-24. Kiln's column is judged by its code, not its plans: **yes**, **part** (what is
missing is named) or **no**. The others are from their public documentation, linked below, and were
not tried. "?" means it wasn't found out. Lerd runs on Windows inside WSL 2; Herd and Kiln run on
Windows itself.

| | Kiln | Where in Kiln | Lerd | Herd (Windows) |
|---|---|---|---|---|
| **PHP** | | | | |
| Versions side by side, updated, rolled back | yes | `kiln-php`, `kiln-cli/src/php.rs` | yes | yes |
| A version per site, also from `.php-version` and `composer.json` | yes | `kiln-runtime` | yes | yes |
| Extensions | part: bundled ones and phpredis | `ext.rs`, `pecl.rs` | yes | ? |
| Xdebug only for requests that ask | yes | `xdebug.rs` | ? | ? |
| **Other languages** | | | | |
| Node versions | yes | `kiln-node` | yes | yes |
| Bun, pnpm, Yarn | part: found, not installed | `init.rs` | yes | ? |
| Rust, Go, Python, Node apps kept up at a name | yes, with the PC's own toolchains | `site_app.rs`, `kiln-sites/src/app.rs` | dev servers kept up | Rust and Go installed |
| **Projects** | | | | |
| A project file | part: no workers or document root | `kiln-sites/src/manifest.rs` | yes | yes |
| A cloned project set up | yes | `init.rs` | yes | yes |
| Brought over from Herd | yes, in the app and the terminal, and taken back | `kiln-coexist/src/herd.rs`, `herd_plan.rs`, `migrate_sites.rs`, `MigrateSites.tsx` | ? | |
| Several apps in a repository | yes: each a site, linked in one go | `link_apps.rs`, `kiln-sites/src/repository.rs` | ? | ? |
| **Services** | | | | |
| Databases, search, mail, storage | yes: 13 | `kiln-services` | about 40 | 9, in Pro |
| Valkey, RabbitMQ, Memcached, Typesense and others | no | | yes | some |
| Your own service | yes, any Windows program | `defined.rs` | yes | ? |
| A server Kiln doesn't run | yes | `external.rs` | yes | ? |
| **Databases** | | | | |
| Snapshots, also before risky steps | yes: MySQL, MariaDB, PostgreSQL | `snapshot.rs` | yes | ? |
| Moved from another server, and checked | yes, in the app and the terminal: MySQL, MariaDB, PostgreSQL, Redis, MongoDB, also out of containers | `migrate.rs`, `migrate_redis.rs`, `migrate_mongo.rs`, `Migrate.tsx` | a guide | ? |
| Moved to a newer major version | yes, in the app and the terminal | `migrate.rs`, `Migrate.tsx` | yes | ? |
| **Parallel work** | | | | |
| A worktree as a site | yes: `.env`, address, PHP, HTTPS, packages | `worktree.rs` | yes | yes, as copies |
| A database for each | yes: shared, empty or copied | `worktree_db.rs` | yes | yes |
| **Assistants (MCP)** | | | | |
| Reading | yes | `mcp.rs` | yes | yes |
| Changing | yes: worktrees, databases, snapshots, tests, services, undo; not PHP versions or links | `mcp.rs` | yes | yes |
| Read-only unless allowed | yes, in three levels | `mcp.rs` | not described | not described |
| A record of what they changed | yes | `mcp_log.rs` | not described | not described |
| **Command line** | | | | |
| JSON for scripts | yes, everywhere | `out.rs` | some | many |
| Completion in the shell | yes | `main.rs` | yes | not described |
| **Seeing inside** | | | | |
| Requests: time, status, slowest | yes | `requests.rs` | yes | yes |
| Queries of a request, where they came from, which repeat | yes, Laravel | `queries.rs`, `record.php` | yes | yes, in Pro |
| Dumps | yes | `devprocs.rs` | yes | yes, in Pro |
| Failed jobs and queue length | yes, for Laravel | `queue.rs`, `Queue.tsx` | yes | part |
| **The product** | | | | |
| Undo for changes to the PC | yes | `kiln-ops` | not described | not described |
| Updates itself, signed | yes | `self_update.rs` | yes | ? |
| A documentation site | yes: [online](https://sameedkun.github.io/kiln/), with search | `website` | yes | yes |

Sources: Lerd's [features](https://lerd.sh/features/) and
[MCP](https://lerd.sh/features/mcp); Herd's
[changelog](https://herd.laravel.com/docs/windows/changelog),
[services](https://herd.laravel.com/docs/windows/herd-pro-services/services),
[workspaces](https://herd.laravel.com/docs/windows/sites/workspaces) and
[Insights](https://herd.laravel.com/docs/windows/debugging/insights).

## What it says to do

The gaps this list was made for are closed: databases and sites for a Laravel team leaving Herd, queries, worktrees and
their databases for agents side by side. What still says **no** or **part** waits until after 1.0.
