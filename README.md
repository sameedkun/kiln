# Kiln

[![CI](https://github.com/sameedkun/kiln/actions/workflows/ci.yml/badge.svg)](https://github.com/sameedkun/kiln/actions/workflows/ci.yml)
[![Licence: Apache-2.0](https://img.shields.io/badge/licence-Apache--2.0-blue)](LICENSE)

**A free, open-source PHP development environment for Windows.** Kiln serves your projects at
names like `https://shop.test`, each with its own PHP and Node version, and runs the databases,
cache, mail catcher and queue workers they need. No Docker, no config files to write, and
every change it makes to your PC can be undone.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/home-light.png">
  <img alt="Kiln's Home page: four sites and five running services" src="docs/images/home.png">
</picture>

**[Download Kiln for Windows](https://github.com/sameedkun/kiln/releases/latest)** ·
[Install](#install) · [Guides](#guides) · [Commands](docs/guides/commands.md) ·
[Troubleshooting](docs/guides/troubleshooting.md) · [Uninstall](docs/guides/uninstalling.md)

> **Kiln is an alpha.** It's in daily use by its author on Windows 11, but it's young: keep
> backups of databases you care about, and please [report what breaks](https://github.com/sameedkun/kiln/issues).
> The pictures here show sample projects.

## Install

**You need** 64-bit Windows 11 and an internet connection, but no administrator account. Windows 10
should work too, but hasn't been tested.

1. Download `Kiln_<version>_x64-setup.exe` from the
   [latest release](https://github.com/sameedkun/kiln/releases/latest), and run it.
2. Kiln isn't code-signed yet, so Windows may say **"Windows protected your PC"**. If the file came from
   that page, choose **More info**, then **Run anyway**. A PC with Smart App Control on blocks it, and
   can't run Kiln for now.
3. Kiln opens on a short set-up, and each step says what it will change first.

[Install and update](docs/guides/installing.md) says how to check the download, and
[First run](docs/guides/first-run.md) goes through the set-up.

## A first project

In the app, press **Add a site** on **Sites**. Or in a terminal:

```powershell
kiln park D:\Code
kiln secure shop
kiln service add mysql
```

This serves every project in `D:\Code`, turns on HTTPS for `shop.test`, and starts a MySQL. In a project
you just cloned, `kiln init --db mysql` does the installs, `.env`, database and migrations.

## Guides

Also online, with search: <https://sameedkun.github.io/kiln/>.

| Start | |
|---|---|
| [What Kiln is](docs/guides/introduction.md) | What it does, what it's made of, and what it isn't |
| [What you need](docs/guides/requirements.md) | Which systems it runs on |
| [Questions people ask](docs/guides/questions.md) | Short answers |

| Your projects | |
|---|---|
| [Sites and domains](docs/guides/sites.md) | Park, link, start or clone a project; more names; dev servers |
| [HTTPS and names](docs/guides/https-and-names.md) | How `https://shop.test` opens without a warning |
| [PHP](docs/guides/php.md) and [Node](docs/guides/node.md) | Versions, extensions, the terminal |
| [Go, Rust, Python and Node apps](docs/guides/other-languages.md) | Projects that serve themselves, run and kept up by Kiln |
| [Workers, Vite and Stripe](docs/guides/dev-processes.md) | What runs beside a project |
| [Databases and services](docs/guides/services.md) | MySQL, PostgreSQL, Redis, mail, search, storage |
| [A service of your own](docs/guides/your-own-service.md) | Any Windows program, run like Kiln's others |
| [Snapshots and dumps](docs/guides/snapshots.md) | Copies of a database, to go back to |
| [See what a site does](docs/guides/debugging.md) | Requests, logs, the queue, dumps, Xdebug |
| [Find slow queries](docs/guides/queries.md) | What a Laravel page asks the database, and from which line |
| [Share a site](docs/guides/sharing.md) | Through a public address, or on your network |

| Moving, and working side by side | |
|---|---|
| [From another tool](docs/guides/moving-to-kiln.md) | Kiln next to Herd, XAMPP or Laragon, and switching |
| [Move from Herd](docs/guides/moving-from-herd.md) | Its folders, sites, HTTPS, PHP versions and proxies, in one go |
| [Move your databases](docs/guides/moving-databases.md) | Copied and checked; the originals stay |
| [Two branches at once](docs/guides/parallel-work.md) | A second checkout with its own address and database |
| [AI assistants](docs/guides/ai-assistants.md) | What an assistant may do through `kiln mcp` |

| Reference and help | |
|---|---|
| [Commands](docs/guides/commands.md) | Every command of `kiln` |
| [kiln.toml](docs/guides/kiln-toml.md) | What a project can ask for |
| [Doctor and troubleshooting](docs/guides/troubleshooting.md) | When something doesn't work |
| [Privacy and safety](docs/guides/privacy-and-safety.md) | What goes online, what is checked, what can be undone |
| [Uninstall](docs/guides/uninstalling.md) | What goes, and what you can keep |

[Known limitations](docs/internal/KNOWN_LIMITATIONS.md) lists what Kiln doesn't do, or does only in part.

Found a security problem? Please follow [SECURITY.md](SECURITY.md) instead of opening an issue.

## Linux and macOS

Kiln is built for Windows first. The command line also builds and is tested on Linux, without
the desktop app or a package. macOS isn't supported yet.

## Build it yourself

You need Rust through [rustup](https://rustup.rs) (the repository pins the version) and, on
Windows, the Visual Studio Build Tools with the C++ workload. The desktop app also needs Node.

```sh
cargo build --workspace
cargo test --workspace
```

[docs/dev-setup.md](docs/dev-setup.md) covers the desktop app, the installer and the documentation site.

| Path | Contents |
|---|---|
| `crates/` | The `kiln` command, the `kilnd` daemon, and the libraries behind them |
| `apps/desktop` | The desktop app (Tauri and React) |
| `docs/guides` | The guides, for people who use Kiln |
| `website` | The documentation site, made from the guides |
| `docs/adr` | Why things are the way they are, one decision per file |
| `docs/` | [Plan](docs/plan.md), [progress](docs/progress.md) and [known issues](docs/issues.md) |

Contributions are welcome: read [CONTRIBUTING.md](CONTRIBUTING.md) first.

## Licence

[Apache-2.0](LICENSE). Third-party parts are listed in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). The services and runtimes Kiln downloads have
their own licences, which `kiln service catalog` shows. Kiln is an independent project, not
affiliated with Laravel, Herd or the other products named here.
