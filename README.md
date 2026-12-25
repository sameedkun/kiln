# Kiln

[![CI](https://github.com/sameedkun/kiln/actions/workflows/ci.yml/badge.svg)](https://github.com/sameedkun/kiln/actions/workflows/ci.yml)
[![Licence: Apache-2.0](https://img.shields.io/badge/licence-Apache--2.0-blue)](LICENSE)

**A free, open-source PHP development environment for Windows.** Kiln serves your projects at
names like `https://shop.test`, each with its own PHP and Node version, and runs the databases,
cache, mail catcher and queue workers they need. No Docker, no config files to write, and
every change it makes to your PC can be undone.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/home-light.png">
  <img alt="Kiln's Home page: six sites and five running services" src="docs/images/home.png">
</picture>

**[Download Kiln for Windows](https://github.com/sameedkun/kiln/releases/latest)** ·
[Install](#install) · [First run](#first-run) · [Guide](#guide) ·
[Commands](#command-line) · [Troubleshooting](#troubleshooting) · [Uninstall](#uninstall)

> **Kiln is an alpha.** It's in daily use by its author on Windows 11, but it's young: keep
> backups of databases you care about, and please [report what breaks](https://github.com/sameedkun/kiln/issues).
> The pictures here show sample projects.

## What it does

- **Sites:** park a folder and every project in it gets a `.test` name. Laravel, Symfony,
  WordPress (Bedrock too), Drupal, Craft, plain PHP and static sites are recognised.
- **HTTPS without warnings,** from a certificate authority that is only valid for `.test` names.
- **PHP and Node versions side by side,** chosen per project. `php`, `composer`, `node` and `npm`
  in a terminal follow the project you're in. Kiln offers PHP 7.4 to 8.6 from windows.php.net;
  8.4 and 8.5 are the ones used and tested most.
- **Services in one click:** MySQL, MariaDB, PostgreSQL, Redis, MongoDB, Meilisearch,
  OpenSearch, Elasticsearch, Mailpit and RustFS (S3 storage), and phpMyAdmin, Adminer and
  pgAdmin to look inside them.
- **Laravel's helpers kept running:** queue workers, the scheduler, Vite, Reverb, Stripe
  webhooks and a `dump()` collector.
- **What a site is doing:** its requests, slow pages, logs, dumps, `.env`, Artisan and Composer
  commands, and Tinker, all on its page.
- **Database snapshots** to roll back to.
- **Xdebug on demand:** only requests that ask for it are slowed down.
- **Sharing** through a public link, or with phones on your Wi-Fi.
- **History:** everything Kiln changed on your PC, each with an Undo.

## Install

**You need** 64-bit Windows 11 and an internet connection. Windows 10 should work too, but hasn't
been tested. Installing doesn't need an administrator account.

1. Open the [latest release](https://github.com/sameedkun/kiln/releases/latest) and download
   `Kiln_<version>_x64-setup.exe`.
2. Optional, but a good habit: check the file is the one that was released. Run this in
   PowerShell and compare the result with the `.sha256` file next to the download:

   ```powershell
   Get-FileHash "$HOME\Downloads\Kiln_*_x64-setup.exe"
   ```

3. Run it. Kiln isn't code-signed yet, so Windows may say **"Windows protected your PC"** with
   an unknown publisher. If the file came from this page, choose **More info**, then
   **Run anyway**.
4. Follow the installer and leave **Run Kiln** ticked at the end.

Kiln goes in `%LOCALAPPDATA%\Programs\Kiln`, with a Start menu entry. PHP, databases and the
rest aren't in the installer: Kiln downloads each one when you ask for it, from its own
publisher, and checks it before using it.

> **Smart App Control:** if it's on (Windows Security → App & browser control), Windows 11
> blocks unsigned apps without offering "Run anyway", and Kiln can't be installed on that PC
> for now.

## First run

Kiln opens on a short set-up. Each step says what it will change and waits for you, and you can
leave any of them for later (**Settings → Set up Kiln** opens it again).

![The set-up: the web server and PHP, HTTPS and names, projects, the terminal and sign-in](docs/images/onboarding.png)

| Step | What happens | What Windows asks |
|---|---|---|
| Web server | Installs and starts Caddy, as you, not as an administrator | Nothing |
| PHP | Installs the version you pick | Nothing |
| HTTPS | Makes Kiln's certificate authority and trusts it for your account | A security prompt: check that it says **Kiln**, then Yes |
| Site names | Lets Kiln answer every `.test` name on this PC | One administrator prompt |
| Projects | Park a folder of projects, or link one | Nothing |
| Terminal | Puts `php`, `composer`, `node` and `npm` on your PATH | Nothing |
| Sign-in | Starts Kiln in the tray when you sign in | Nothing |

Then open one of your sites from **Sites**. That's all it takes.

## Guide

### Add a site

On **Sites**, press **Add a site**:

- **Park a folder of projects…** serves every folder inside it: `D:\Code\shop` becomes
  `shop.test`, and so does any project you add there later.
- **Link a folder…** serves one project, from anywhere.
- **New site from a template…** creates a Laravel (with React, Vue or Livewire if you like),
  Symfony, WordPress or empty PHP project.
- **Set up a cloned project…** takes a project you got from Git and does the rest: Composer and
  npm installs, `.env` and its key, a database, migrations and the front-end build.
- **Proxy to a port…** gives a local dev server a `.test` name.

### A site's page

![The page of shop.test: requests today, response times and requests by hour](docs/images/site.png)

The Overview has the site's PHP version, HTTPS switch, other names (such as `admin.shop.test`),
Git branch, services and dev processes. The tabs hold the rest:

| Tab | For |
|---|---|
| Requests | How fast the site answers, and its slowest requests |
| Logs | Its log, by level, followed live |
| Dumps | `dump()` output, collected here instead of in the page |
| .env | Reading and editing its settings, with a backup of each change |
| Commands | Artisan, Composer and the project's own tools |
| Check | What's wrong with this project: `.env`, packages, database, PHP |
| Tinker | Running PHP inside a Laravel app |

![A site's log with a warning and an error](docs/images/logs.png)

### PHP and Node versions

Install versions on the **PHP** and **Node** pages, and choose the default there. A project can
use another version: pick it on the site's page, or write it in the project so your team gets
the same one:

```toml
# kiln.toml, in the project's folder (every line is optional)
[site]
name = "shop"
secure = true
aliases = ["admin", "api"]

[php]
version = "8.4"

[node]
version = "22"
```

Without that, Kiln goes by the project's `.php-version`, or by `composer.json` when the default PHP
doesn't meet it.

Extensions are switches on the PHP page. Xdebug can stay on: a request reaches the debug worker
only when it carries an Xdebug trigger (your browser's Xdebug helper sets it), and every other
request stays fast.

![PHP versions, debugging switches and extensions](docs/images/php.png)

### Databases, Redis, mail and storage

On **Services**, press **Add a service** and pick one. Its page shows its address, databases,
logs and tools. Services only listen on this PC.

![Five services and the sites that use them](docs/images/services.png)

To connect a Laravel site, open the site, press **Use a service…** and choose it. Kiln creates
the database if it's missing, and shows you what it will change in `.env` before it does:

![The change to .env, with each value before and after](docs/images/preview.png)

Good to know:

- **Mail:** with Mailpit in use, everything the site sends lands in Mailpit instead of a real
  inbox. Open it at `mailpit.test`.
- **A database server you already have** (Herd's, XAMPP's, a Windows service) can be used too:
  **Connect to a server…**. Kiln never starts, stops or changes it.
- **Snapshots:** a database service's **Snapshots** tab keeps copies to roll back to. In
  Settings, Kiln can also take one before risky steps, or every day. They're on this PC, so
  they don't replace a backup.
- **MySQL's binary log is off.** It keeps a copy of every change for 30 days, which fills the
  disk and which few projects need. If yours does (replication, or reading changes from the
  log), add `log_bin=binlog` under **Edit settings…** on the service's page.

### Queue workers, scheduler, Vite and Stripe

A site's page lists its **Dev processes** with a Start button each. Kiln keeps the ones you
start running, and brings them back after a restart until you stop them.

**Stripe webhooks** needs `STRIPE_SECRET` (a test key) and `APP_URL` in the site's `.env`. Start
it, then copy the signing secret from its log into `.env` as `STRIPE_WEBHOOK_SECRET`.

### Share a site

On the site's page, under **Sharing**:

- **Share…** gives it a public `https://….trycloudflare.com` address, without an account.
  Anyone with the address can open the site until you stop sharing. A new address usually works
  within a minute, but Cloudflare sometimes takes several.
- **Share on the network…** lets phones and PCs on the same Wi-Fi open it.

### The tray

<img alt="Kiln's tray window with sites and services" src="docs/images/tray.png" width="255">

Click Kiln's tray icon for your sites and services. **Quit** closes the app only: your sites and
services keep running. To stop everything, run `kiln shutdown`; opening Kiln brings it all back.

### Undo something

**History** lists everything Kiln changed on your PC: PATH, certificates, site names, `.env`
files. Point at a line and press **Undo**. Kiln shows what it will put back first.

![History, with Undo on a change to a .env file](docs/images/history.png)

### Next to Herd, XAMPP or Laragon

Kiln never stops, changes or removes another tool. If one already uses ports 80 and 443, Kiln
serves on 8080 and 8443 instead, so addresses get a port, as in `http://shop.test:8080`. Quit
the other tool to use the plain addresses. A service whose usual port is taken gets the next
free one.

**Moving your databases** from DBngin, Herd, XAMPP or a container: **Services → Add a service → Move databases in…**, or
`kiln migrate`, copies them into Kiln's servers, checks every copy, and leaves the originals as they are. The
[guide](docs/guides/moving-databases.md) goes through it.

Coming from Herd? In a project with a `herd.yml`, `kiln import herd` writes the matching
`kiln.toml` and links the folder.

### AI assistants

`kiln mcp` is an MCP server that lets an assistant read your sites, services, logs and history.
Allow it in **Settings → AI assistants**, and it can also work in a copy of your project, with its own
branch, address and database, and run the tests there. The [guide](docs/guides/ai-assistants.md) says
what each level allows. For Claude Code:

```powershell
claude mcp add kiln -- kiln mcp
```

## Command line

The app and the `kiln` command do the same things. The installer puts `kiln` on your PATH; open
a new terminal to use it.

| Command | What it does |
|---|---|
| `kiln park D:\Code` | Serve every project in a folder |
| `kiln link shop --secure` | Serve the current folder at `https://shop.test` |
| `kiln new shop --template react --secure` | Create a Laravel project and serve it |
| `kiln init --db mysql` | Set up the cloned project you're in |
| `kiln git worktree add shop fix/cart --new --db copy` | A second checkout with its own address and database ([guide](docs/guides/parallel-work.md)) |
| `kiln proxy app 5173` | Give a local dev server a name |
| `kiln sites` | List the sites |
| `kiln php install 8.4` | Install a PHP version |
| `kiln isolate 8.3 shop` | Use another PHP for one site |
| `kiln node install lts` | Install Node |
| `kiln service catalog` | List the services Kiln can run |
| `kiln service add mysql` | Install and start one |
| `kiln env use mysql-9.7` | Point this project's `.env` at a service |
| `kiln db snapshot mysql-9.7 shop` | Keep a snapshot of a database |
| `kiln db dump mysql-9.7 shop` | Write a database to a `.sql` file |
| `kiln migrate scan` | Find other tools' database servers on this PC |
| `kiln migrate databases old mysql-9.7` | Copy databases into one of Kiln's servers, checked |
| `kiln tool add phpmyadmin` | Serve phpMyAdmin at `pma.test` |
| `kiln run shop artisan migrate` | Run a command with the site's PHP |
| `kiln test shop` | Run a site's tests, never on a database a site uses |
| `kiln share shop` | Share a site publicly; `--stop` ends it |
| `kiln logs` | List the logs Kiln knows of |
| `kiln doctor` | Check everything, or one site: `kiln doctor shop` |
| `kiln history` and `kiln undo` | See what changed, and undo it |
| `kiln shutdown` | Stop everything Kiln runs |

For Tab to complete commands, add `kiln completion powershell | Out-String | Invoke-Expression` to
your PowerShell profile.

`kiln --help` lists all of them, and `kiln <command> --help` explains one. `--json` gives output
for scripts.

## Troubleshooting

Start with **Doctor** in the app. It checks the web server, PHP, names, certificates, ports and
services, and offers to fix what it can. `kiln doctor` does the same checks in a terminal and
changes nothing.

| What you see | What to do |
|---|---|
| The browser can't find `shop.test` | Settings → Sites, or run `kiln dns on`. A VPN or a browser's own "secure DNS" can also get in the way |
| A certificate warning | Set up HTTPS in Settings → Set up Kiln, then restart the browser |
| The address needs `:8080` | Another program has port 80. Doctor names it |
| `php` or `kiln` isn't found, or is the wrong version | Open a new terminal. `kiln which` says what runs in a folder, and why |
| A page without styles | Start Vite on the site's page, or run `npm run build` in the project |
| A service won't start | Its page has its log. Often another program has its port, and the message names it |

Still stuck? [Open an issue](https://github.com/sameedkun/kiln/issues) with what `kiln doctor`
says. Read it before you post it: it can contain your project names and folder paths.

## Update

**From 0.1.3 on, Kiln updates itself:** open **Settings → About**, choose **Check now**, then
**Update**. Kiln downloads the new version, checks its signature, installs it and opens again.
Your sites and services stop for about a minute; your data and settings stay. In a terminal it's
`kiln updates install`.

To be told when there's a new version, turn on **Check GitHub for a new Kiln** there. It's off
until you do, and Kiln never installs an update by itself.

**On 0.1.2 or older,** download the new installer and run it over the old one.

## Uninstall

Use **Windows Settings → Apps → Installed apps → Kiln**. The uninstaller asks what to remove:

- **Kiln's programs only:** sites, services, databases and settings stay, and installing Kiln
  again carries on where you left off.
- **Everything Kiln set up:** also undoes its changes to your PC and deletes its settings,
  services and downloads. It keeps a copy of your databases and caught mail in your home folder,
  unless you clear that box.

Your projects' files are never deleted.

## Privacy and safety

- **No account and no telemetry.** Kiln goes online for what you ask it to: downloads, version
  lists, new projects and sharing. Checking for a new Kiln is off until you turn it on.
- **It runs as you.** The few changes that need an administrator go through a small helper with
  a fixed list of things it can do, one Windows prompt at a time.
- **It listens on this PC only,** unless you share a site.
- **Downloads are checked** against published or pinned checksums before they're used.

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

[docs/dev-setup.md](docs/dev-setup.md) covers the desktop app and the installer.

| Path | Contents |
|---|---|
| `crates/` | The `kiln` command, the `kilnd` daemon, and the libraries behind them |
| `apps/desktop` | The desktop app (Tauri and React) |
| `docs/adr` | Why things are the way they are, one decision per file |
| `docs/` | [Plan](docs/plan.md), [progress](docs/progress.md) and [known issues](docs/issues.md) |

Contributions are welcome: read [CONTRIBUTING.md](CONTRIBUTING.md) first.

## Licence

[Apache-2.0](LICENSE). Third-party parts are listed in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). The services and runtimes Kiln downloads have
their own licences, which `kiln service catalog` shows. Kiln is an independent project, not
affiliated with Laravel, Herd or the other products named here.
