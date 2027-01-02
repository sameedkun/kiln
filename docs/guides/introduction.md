# What Kiln is

Kiln runs your web projects on your own Windows PC while you work on them. Each project gets a name
like `shop.test`, HTTPS, and the PHP and Node version it needs. Kiln also runs the things a project
leans on: a database, a cache, something to catch mail, queue workers.

It is free and open source, under the Apache-2.0 licence.

> **Kiln is an alpha.** Its author uses it every day on Windows 11, but it is young. Keep backups of
> databases you care about, and please [report what breaks](https://github.com/sameedkun/kiln/issues).

![Kiln's Home page, with four sample sites and five running services](../images/home.png)

## Who it is for

People who write Laravel or other PHP projects on Windows. Kiln recognises Laravel, Symfony, WordPress
(Bedrock too), Drupal, Craft, plain PHP and static sites. [Go, Rust, Python and Node apps](other-languages.md)
get a name and HTTPS as well, and Kiln keeps them running.

## What it does

- [Serves your projects](sites.md) at `.test` names, [with HTTPS](https-and-names.md) that browsers accept.
- Keeps several versions of [PHP](php.md) and [Node](node.md) side by side, chosen per project.
- Runs [databases and other services](services.md), and keeps [snapshots](snapshots.md) of databases.
- Keeps [queue workers, the scheduler and Vite](dev-processes.md) running.
- Shows [what a site is doing](debugging.md): requests, logs, dumps, Xdebug.
- Gives each Git branch [its own site and database](parallel-work.md), also for [an AI assistant](ai-assistants.md).
- Lists everything it changed on your PC, and [can undo it](privacy-and-safety.md#every-change-can-be-undone).

## What it is made of

| Part | What it does |
|---|---|
| **The app** | The window and the tray icon. Closing the window leaves it in the tray |
| **`kiln`** | The command. The app and the command do the same things, so use whichever suits you |
| **`kilnd`** | A small program in the background that keeps the web server and services running |

The web server is [Caddy](https://caddyserver.com). PHP, Node, databases and the rest are the usual
programs from their own publishers. Kiln downloads each one when you ask for it.

Quitting the app doesn't stop your sites. `kiln shutdown` stops everything. Opening Kiln starts your
sites again, and `kiln services resume` your services.

## What it isn't

- **Not a container platform.** It needs no Docker and no WSL.
- **Not for serving a real website.** It is made for one developer's PC: databases have no password,
  and nothing listens beyond the PC unless you share a site.
- **Not a backup.** Snapshots are on the same disk as the database.

[What you need](requirements.md) says which systems it runs on.
