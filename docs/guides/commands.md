# Commands

Every command of `kiln`, from the program's own help. `kiln <command> --help` shows the same in a
terminal. In a line that shows how a command is written, `<NAME>` is something you fill in, and
`[NAME]` may be left out.

This page is written by `website/scripts/commands.mjs`: change the help text in the code, not here.

These work with every command:

- `--json`: Print JSON Lines for programs instead of text: events, then one `result` or `error`. Never asks on the terminal
- `--confirmed`: With --json: answer yes to the command's confirmation. Without it, a command that asks stops there with exit code 3, after showing its preview
- `-h, --help`: Print help
- `-V, --version`: Print version

## Sites

### `kiln link`

Serve a folder as \<name>.test, over plain HTTP unless --secure is given.

```text
kiln link [OPTIONS] [NAME]
```

- `[NAME]`: Site name (default: the folder's name), with or without `.test`
- `--path <PATH>`: Folder to serve (default: the current folder)
- `--secure`: Serve it over HTTPS (same as `kiln secure` afterwards)
- `--apps [<FOLDER>...]`: The folder is a repository: link each app in it, as \<app>.\<name>.test, or only those in the folders given here (`--apps apps/web apps/api`). Shows them first
- `--files`: Serve the folder's files as they are, though it is a repository of several apps
- `-y, --yes`: With --apps: do not ask

### `kiln unlink`

Stop serving a site. Its files are untouched.

```text
kiln unlink [OPTIONS] <NAME>
```

### `kiln park`

Serve every subfolder of a folder as \<subfolder>.test (default: the current folder).

```text
kiln park [OPTIONS] [PATH]
```

### `kiln unpark`

Stop serving a parked folder's subfolders. Nothing is deleted.

```text
kiln unpark [OPTIONS] [PATH]
```

### `kiln proxy`

Serve `<name>.test` from a local dev server: a port (5173), `host:port`, or `http(s)://host:port` on this machine. Live reload keeps working through it.

```text
kiln proxy [OPTIONS] <NAME> <TARGET>
```

- `--secure`: Serve it over HTTPS

### `kiln unproxy`

Stop serving a proxy site.

```text
kiln unproxy [OPTIONS] <NAME>
```

### `kiln sites`

List sites (linked and parked) with their URLs, framework and document root.

```text
kiln sites [OPTIONS]
```

### `kiln domain`

A site's other names, kept by Kiln (not in the project): add, remove or list them.

#### `kiln domain add`

Give a site other names, e.g. `kiln domain add shop admin api` (admin.test, api.test).

```text
kiln domain add [OPTIONS] <SITE> <NAMES>...
```

- `<SITE>`: The site, e.g. shop or shop.test
- `<NAMES>...`: The names, short (admin) or with the TLD (admin.test)

#### `kiln domain remove`

Take names Kiln added away from a site.

```text
kiln domain remove [OPTIONS] <SITE> <NAMES>...
```

#### `kiln domain list`

Each site's other names, Kiln's and its kiln.toml's.

```text
kiln domain list [OPTIONS] [SITE]
```

### `kiln group`

Put a site in a group (sites that belong together, shown together), or with no group given, take it out of its group.

```text
kiln group [OPTIONS] <SITE> [GROUP]
```

- `<SITE>`: The site, e.g. shop or shop.test
- `[GROUP]`: The group's name, e.g. "Acme"

### `kiln new`

Create a Laravel project with Kiln's PHP and Composer, and serve it as \<name>.test.

```text
kiln new [OPTIONS] <NAME>
```

- `<NAME>`: Project and site name, e.g. shop (served as shop.test)
- `--template <TEMPLATE>`: What to start from: laravel, react, vue, livewire (Laravel's starter kits), symfony, wordpress (from wordpress.org, with --db), bedrock or empty \[default: laravel\]
- `--path <PATH>`: Folder to create it in (default: the current folder)
- `--php <PHP>`: PHP version to use, e.g. 8.3; also written to the project's kiln.toml
- `--secure`: Serve it over HTTPS
- `--db <DB>`: Use a Kiln database: mysql, mariadb or pgsql (its first instance), or an instance such as mysql-8.4. Its .env is pointed there and the migrations run

### `kiln init`

Set up a project cloned from Git and serve it: Composer and npm installs, .env and its key, a database, migrations, the storage link, the front end built. Each step is skipped when it's done, so running it again picks up where it stopped.

```text
kiln init [OPTIONS] [PATH]
```

- `[PATH]`: The project folder (default: the current one)
- `--db <DB>`: Use a Kiln database: mysql, mariadb or pgsql (its first instance), or an instance such as mysql-8.4. Its .env is pointed there and the migrations run
- `--php <PHP>`: PHP version to use, e.g. 8.3; written to a new kiln.toml
- `--secure`: Serve it over HTTPS
- `--seed`: Seed the database after migrating
- `--no-build`: Leave the front end (npm) out
- `-y, --yes`: Do not ask before running the steps

### `kiln import`

Bring a project's settings over from another tool.

#### `kiln import herd`

Write the folder's kiln.toml from its Laravel Herd herd.yml (name, PHP, HTTPS, aliases), and link the folder if it isn't a site yet.

```text
kiln import herd [OPTIONS] [PATH]
```

- `[PATH]`: The project folder (default: the current one)
- `--force`: Replace an existing kiln.toml

### `kiln code`

Open a site's folder in your editor, or with --goto a file in it at a line, e.g. `kiln code shop --goto app/Models/User.php:42`.

```text
kiln code [OPTIONS] [SITE]
```

- `[SITE]`: The site (default: the one whose folder you're in)
- `--goto <GOTO>`: A file in the site (relative, or absolute inside its folder), with :line or (line)

### `kiln editor`

The editors Kiln finds, and the one sites open in; `kiln editor use <id>` chooses one.

```text
kiln editor [OPTIONS] [COMMAND]
```

#### `kiln editor use`

Choose the editor: vscode, cursor, phpstorm, zed or sublime; `auto` picks the first found.

```text
kiln editor use [OPTIONS] <ID>
```

## HTTPS, names and the web server

### `kiln secure`

Turn HTTPS on for a site (HTTP then redirects to it). Needs `kiln ca init` once.

```text
kiln secure [OPTIONS] <NAME>
```

### `kiln unsecure`

Turn HTTPS off for a site again; it is served over plain HTTP.

```text
kiln unsecure [OPTIONS] <NAME>
```

### `kiln ca`

Kiln's local certificate authority (only ever valid for the development TLD).

#### `kiln ca init`

Create the root CA (if there is none) and issue a fresh intermediate for the web server.

```text
kiln ca init [OPTIONS]
```

- `--tld <TLD>`: The development TLD, fixed by the root: test (the default), internal, example or invalid. Only when the root is created; changing it later needs a new root

#### `kiln ca info`

Show the CA's certificates, fingerprints and expiry.

```text
kiln ca info [OPTIONS]
```

#### `kiln ca trust`

Trust the root CA for your account: the Windows certificate store (Windows asks you to confirm), or on Linux each browser's NSS database (Chrome, Firefox).

```text
kiln ca trust [OPTIONS]
```

- `-y, --yes`: Do not ask for confirmation in the terminal (Windows still shows its own dialog)
- `--system`: Linux: also trust it machine-wide in the system store, for command-line tools (curl, PHP, Node, git). Asks for an administrator password

#### `kiln ca renew`

Issue a new intermediate certificate for the web server if fewer than 10 days are left (Kiln's daemon does this by itself). A running server restarts to use it.

```text
kiln ca renew [OPTIONS]
```

- `--force`: Renew now, however long the current one is still valid

### `kiln dns`

Names without the hosts file (Windows): `on` adds one rule to Windows' name resolution policy (an administrator prompt) so every name under Kiln's TLD reaches this PC through Kiln; `off` takes it out. Previewed, and in History.

```text
kiln dns [OPTIONS] <STATE>
```

- `<STATE>`: on, off or status
- `-y, --yes`: Do not ask for confirmation

### `kiln hosts`

Manage Kiln's block in the system hosts file (Windows; needs administrator approval).

#### `kiln hosts set`

Make Kiln's block contain exactly these site names (replacing its previous content).

```text
kiln hosts set [OPTIONS] <NAMES>...
```

- `<NAMES>...`: Site names, with or without the TLD (e.g. `blog` or `blog.test`)
- `--tld <TLD>`: The development TLD; defaults to Kiln's (`test` unless chosen at `kiln ca init`)
- `-y, --yes`: Do not ask for confirmation

#### `kiln hosts sync`

Make Kiln's block list exactly the linked and parked sites (and reload the server).

```text
kiln hosts sync [OPTIONS]
```

- `-y, --yes`: Do not ask for confirmation

#### `kiln hosts clear`

Remove Kiln's block from the hosts file.

```text
kiln hosts clear [OPTIONS]
```

- `--tld <TLD>`: The development TLD; defaults to Kiln's (`test` unless chosen at `kiln ca init`)
- `-y, --yes`: Do not ask for confirmation

### `kiln web`

Kiln's web server (Caddy, running as kiln-caddy).

#### `kiln web install`

Download (or take from --archive) the pinned Caddy release, verify its SHA-512, install it.

```text
kiln web install [OPTIONS]
```

- `--archive <ARCHIVE>`: Use this already downloaded release archive instead of downloading it

#### `kiln web start`

Start the web server in the background.

```text
kiln web start [OPTIONS]
```

- `--http-port <HTTP_PORT>`: HTTP port, kept even if busy (remembered). Without it Kiln picks a free one: 80, else 8080, 8000, 8081, 8888
- `--https-port <HTTPS_PORT>`: HTTPS port, kept even if busy (remembered). Without it Kiln picks a free one: 443, else 8443, 4443, 9443. Only used when a site is secure
- `--auto-ports`: Forget ports chosen with --http-port/--https-port and pick free ones again

#### `kiln web stop`

Stop the web server.

```text
kiln web stop [OPTIONS]
```

#### `kiln web reload`

Apply the current sites and settings to the running server without restarting it.

```text
kiln web reload [OPTIONS]
```

#### `kiln web restart`

Stop and start the web server (needed after changing ports).

```text
kiln web restart [OPTIONS]
```

#### `kiln web status`

Show whether the web server is installed and running.

```text
kiln web status [OPTIONS]
```

#### `kiln web config`

Print the Caddy config Kiln would run, without starting anything.

```text
kiln web config [OPTIONS]
```

## PHP and Node

### `kiln php`

PHP runtimes from windows.php.net (verified downloads, into Kiln's own folder).

#### `kiln php available`

List the PHP versions that can be installed (latest patch of each).

```text
kiln php available [OPTIONS]
```

#### `kiln php install`

Download, verify and install a PHP version, e.g. 8.4 (or its exact latest patch).

```text
kiln php install [OPTIONS] <VERSION>
```

- `--system`: Linux: use the PHP your distribution installed (php8.3 and php-fpm8.3) instead of downloading one
- `--without-redis`: Windows: don't add phpredis, which Kiln adds to a new PHP by default

#### `kiln php list`

List the PHP versions Kiln has installed.

```text
kiln php list [OPTIONS]
```

#### `kiln php remove`

Delete an installed PHP version.

```text
kiln php remove [OPTIONS] <VERSION>
```

#### `kiln php update`

Install the newest patch of each installed PHP version (or of one, e.g. 8.4) beside the current one, and switch to it live. The previous patch is kept for `rollback`.

```text
kiln php update [OPTIONS] [VERSION]
```

#### `kiln php rollback`

Go back to the patch the last `kiln php update` replaced, and remove the newer one.

```text
kiln php rollback [OPTIONS] [VERSION]
```

#### `kiln php default`

Choose the PHP version that serves sites (applied live if the server runs).

```text
kiln php default [OPTIONS] <VERSION>
```

#### `kiln php workers`

Set how many PHP workers serve sites per version (1–32, default 4; applied live).

```text
kiln php workers [OPTIONS] <COUNT>
```

#### `kiln php ext`

The extensions of a PHP build: list them, or turn them on and off (undoable).

#### `kiln php ext add`

Add a PECL extension Kiln pins (redis), checked, and turn it on.

```text
kiln php ext add [OPTIONS] <NAME>
```

- `--php <PHP>`: The PHP build: 8.4 (its newest patch) or 8.4.26. Default: the default PHP

#### `kiln php ext list`

Show which extensions are on, off or built in.

```text
kiln php ext list [OPTIONS]
```

- `--php <PHP>`: The PHP build: 8.4 (its newest patch) or 8.4.26. Default: the default PHP

#### `kiln php ext on`

Turn extensions on in the build's php.ini, e.g. `kiln php ext on xsl gmp`.

```text
kiln php ext on [OPTIONS] <NAMES>...
```

- `--php <PHP>`: The PHP build: 8.4 (its newest patch) or 8.4.26. Default: the default PHP

#### `kiln php ext off`

Turn extensions off in the build's php.ini.

```text
kiln php ext off [OPTIONS] <NAMES>...
```

- `--php <PHP>`: The PHP build: 8.4 (its newest patch) or 8.4.26. Default: the default PHP

#### `kiln php xdebug`

Xdebug on demand: a debug worker per PHP version that only requests asking for Xdebug reach (the `XDEBUG_SESSION` cookie or `?XDEBUG_SESSION_START=1`). Windows only.

#### `kiln php xdebug on`

Fetch the pinned Xdebug build (checked) and run the debug worker.

```text
kiln php xdebug on [OPTIONS]
```

- `--php <PHP>`: The PHP build: 8.4 (its newest patch) or 8.4.26. Default: the default PHP

#### `kiln php xdebug mode`

Choose what the debug worker runs on a trigger: debug, profile, trace, or several, e.g. `debug,profile`.

```text
kiln php xdebug mode [OPTIONS] <MODES>...
```

- `<MODES>...`: debug, profile, trace: comma-separated or as separate words

#### `kiln php xdebug status`

Where Xdebug is on, its modes, and the profile and trace files.

```text
kiln php xdebug status [OPTIONS]
```

#### `kiln php xdebug clear`

Delete the profile and trace files.

```text
kiln php xdebug clear [OPTIONS]
```

#### `kiln php xdebug off`

Stop the debug worker.

```text
kiln php xdebug off [OPTIONS]
```

- `--php <PHP>`: The PHP build: 8.4 (its newest patch) or 8.4.26. Default: the default PHP

### `kiln node`

Node runtimes from nodejs.org (signature-checked downloads, into Kiln's own folder).

#### `kiln node available`

List the newest release of each Node line, with its LTS name.

```text
kiln node available [OPTIONS]
```

#### `kiln node install`

Download, check and install a Node version: 22, 22.11.0, lts, lts/jod or latest.

```text
kiln node install [OPTIONS] <VERSION>
```

#### `kiln node list`

List the Node versions Kiln has installed.

```text
kiln node list [OPTIONS]
```

#### `kiln node remove`

Delete an installed Node version (with its global packages).

```text
kiln node remove [OPTIONS] <VERSION>
```

#### `kiln node default`

Choose the Node version used where no project asks for one: 22, lts, ….

```text
kiln node default [OPTIONS] <VERSION>
```

### `kiln isolate`

Pin a site to a PHP version, e.g. `kiln isolate 8.3` in its folder, or `kiln isolate 8.3 blog`.

```text
kiln isolate [OPTIONS] <VERSION> [SITE]
```

- `<VERSION>`: A minor version (newest installed patch) or an exact one, e.g. 8.3 or 8.3.36
- `[SITE]`: The site (default: the one whose folder contains the current folder)

### `kiln unisolate`

Let a site use the default PHP version again.

```text
kiln unisolate [OPTIONS] [SITE]
```

### `kiln which`

Show what `php`, `composer` and `node` run in a folder (default: the current one), and why.

```text
kiln which [OPTIONS] [PATH]
```

### `kiln composer`

Composer (verified download from getcomposer.org, run through the `composer` shim).

#### `kiln composer install`

Download and verify the current stable Composer.

```text
kiln composer install [OPTIONS]
```

### `kiln shims`

The `php`, `composer`, `node`, `npm`, `npx` and `corepack` commands on your PATH that follow each project's PHP and Node versions.

#### `kiln shims install`

Install the `php`, `composer`, `node`, `npm`, `npx` and `corepack` shims and put them first on your user PATH (asks first; undoable).

```text
kiln shims install [OPTIONS]
```

- `-y, --yes`: Do not ask for confirmation

### `kiln path`

The `kiln` command itself in every terminal: its folder on your user PATH. The Windows installer turns it on.

#### `kiln path on`

Put this Kiln's folder on your user PATH (asks first; undoable).

```text
kiln path on [OPTIONS]
```

- `-y, --yes`: Do not ask for confirmation

#### `kiln path off`

Take it off again. The shims' own entry stays.

```text
kiln path off [OPTIONS]
```

- `-y, --yes`: Do not ask for confirmation

### `kiln run`

Run a site's own command with its PHP, in its folder: artisan, composer or a tool in vendor/bin, e.g. `kiln run shop artisan migrate:status` or `kiln run shop pest`. `--list` says what the site has.

```text
kiln run [OPTIONS] <SITE> [COMMAND]...
```

- `<SITE>`: The site, e.g. shop or shop.test
- `[COMMAND]...`: The command and its arguments
- `--list`: List what the site can run instead

### `kiln test`

Run a project's tests (Pest or `PHPUnit`), never on a database a site uses: refused when phpunit.xml would leave them on one, or when Kiln can't tell. `kiln run` runs them as they are.

```text
kiln test [OPTIONS] <SITE>
```

- `<SITE>`: The site, e.g. shop or feature-x.shop
- `--filter <FILTER>`: Only the tests whose name matches

### `kiln tinker`

Run PHP in a Laravel site's app (`php artisan tinker --execute`), with its PHP.

```text
kiln tinker [OPTIONS] <SITE> <CODE>
```

- `<SITE>`: The site, e.g. shop
- `<CODE>`: The PHP to run, e.g. `echo App\Models\User::count();`. Only what it prints shows

## Services and databases

### `kiln service`

Services such as Mailpit: instances that run on this computer only, each with its data.

#### `kiln service catalog`

What Kiln can run: every kind with its versions for this machine, licence and ports.

```text
kiln service catalog [OPTIONS]
```

#### `kiln service updates`

Which services are on an older patch than the one Kiln pins for their series.

```text
kiln service updates [OPTIONS]
```

#### `kiln service attach`

Use a MySQL, MariaDB, PostgreSQL, Redis or MongoDB server Kiln doesn't run (Herd's, XAMPP's, a container) for wiring and copying, and the first three for dumps and snapshots; Kiln never starts or changes it.

```text
kiln service attach [OPTIONS] --port <PORT> <KIND>
```

- `<KIND>`: mysql, mariadb, postgres, redis or mongodb
- `--port <PORT>`: Its port on 127.0.0.1
- `--name <NAME>`: The name it gets in Kiln (default: \<kind>-\<port>)
- `--user <USER>`: Its login (default: root, or postgres; none for redis and mongodb)
- `--password <PASSWORD>`: Its password (default: none)
- `--password-staged <PASSWORD_STAGED>`: Its password, staged by the app (`config.stage`), so it never shows in a job
- `--bin <BIN>`: Its install folder (the one with bin\ in it), for its own client and dump tools (default: found from its running program, else Kiln's own)

#### `kiln service define`

Make a program of your own a service Kiln can run, from a small file that says how: shown first, and kept in Kiln's folder.

```text
kiln service define [OPTIONS] [FILE]
```

- `[FILE]`: The file, called after the service: nats.toml
- `-y, --yes`: Do not ask for confirmation

#### `kiln service definition`

Show what Kiln keeps of a service of your own.

```text
kiln service definition [OPTIONS] <KIND>
```

- `<KIND>`: Its name, e.g. nats

#### `kiln service undefine`

Forget a service of your own, once none of it is left.

```text
kiln service undefine [OPTIONS] <KIND>
```

- `<KIND>`: Its name, e.g. nats
- `-y, --yes`: Do not ask for confirmation

#### `kiln service detach`

Forget an attached server; nothing on it changes.

```text
kiln service detach [OPTIONS] <NAME>
```

#### `kiln service data-folder`

Where new services keep their data and logs (default: Kiln's own folder). Existing ones stay where they are.

```text
kiln service data-folder [OPTIONS] [FOLDER]
```

- `[FOLDER]`: A folder on this PC; Kiln makes `<folder>/<name>` for each new service
- `--default`: Back to Kiln's own folder

#### `kiln service update`

Update services to the patch Kiln pins: data stays, a database is snapshotted first, the previous version is kept for `kiln service rollback`.

```text
kiln service update [OPTIONS] [NAMES]...
```

- `[NAMES]...`: The instances (see `kiln service updates`)
- `--all`: Every service that has an update
- `-y, --yes`: Do not ask for confirmation

#### `kiln service rollback`

Put a service back on the version before its last update.

```text
kiln service rollback [OPTIONS] <NAME>
```

- `-y, --yes`: Do not ask for confirmation

#### `kiln service add`

Download (checked against Kiln's pinned SHA-256), set up and start a service.

```text
kiln service add [OPTIONS] <KIND>
```

- `<KIND>`: What to run, e.g. mailpit
- `--version <VERSION>`: A pinned version, e.g. 1.31 (default: the newest Kiln has)
- `--name <NAME>`: Its name (default: \<kind>-\<major>, e.g. mailpit-1)
- `--port <ROLE=PORT>`: A port by role, e.g. smtp=2525 (default: the usual one, or the next free one)
- `--project <PROJECT>`: For reverb: the Laravel project it runs in (default: the current folder)
- `--data-folder <DATA_FOLDER>`: The folder it is made in, as \<folder>/\<name>, for this one service (default: the one `kiln service data-folder` set, or Kiln's own)
- `--from-data <FOLDER>`: Begin with a copy of data that was kept: a folder in `Kiln data (<date>)`, as `kiln uninstall --keep-data` made it, or one a removed service left
- `--stopped`: Add it without starting it (`kiln service start` runs it later)

#### `kiln service list`

List the services, their ports and whether they run.

```text
kiln service list [OPTIONS]
```

#### `kiln service start`

Start services (all of them without names).

```text
kiln service start [OPTIONS] [NAMES]...
```

#### `kiln service stop`

Stop services (all of them without names). Their data stays.

```text
kiln service stop [OPTIONS] [NAMES]...
```

#### `kiln service restart`

Stop and start a service again.

```text
kiln service restart [OPTIONS] <NAME>
```

#### `kiln service port`

Move a service to other ports, e.g. `kiln service port mailpit-1 smtp=2525`. A running service restarts on them; its data stays.

```text
kiln service port [OPTIONS] <NAME> <ROLE=PORT>...
```

- `<ROLE=PORT>...`: New ports by role

#### `kiln service logs`

Show a service's recent output.

```text
kiln service logs [OPTIONS] <NAME>
```

- `--lines <LINES>`: How many lines \[default: 40\]

#### `kiln service remove`

Stop a service and remove it. Its data is kept unless --delete-data is given.

```text
kiln service remove [OPTIONS] <NAME>
```

- `--delete-data`: Also delete its data

### `kiln services`

Start or stop all services at once.

#### `kiln services up`

In a project whose kiln.toml has \[services\]: find or add each one, start it and point the .env at it (showing the change first). Elsewhere: start every service.

```text
kiln services up [OPTIONS]
```

- `--project <PROJECT>`: The project folder (default: the current one)
- `-y, --yes`: Do not ask before changing the .env

#### `kiln services down`

Stop every service. Their data stays.

```text
kiln services down [OPTIONS]
```

#### `kiln services resume`

Start the services again that ran when Kiln was stopped (`kiln shutdown`), crashed or the PC was restarted. Starts none that you had stopped. Kiln's daemon runs this too.

```text
kiln services resume [OPTIONS]
```

### `kiln db`

Open a database service's client on an instance (`kiln db mysql-8.4 [database]`), or dump and restore its data as portable .sql files.

```text
kiln db [OPTIONS] [NAME] [DATABASE]
kiln db <COMMAND>
```

- `[NAME]`: The instance, e.g. mysql-8.4 (see `kiln service list`)
- `[DATABASE]`: A database to open

#### `kiln db dump`

Write a database (or all of them) to a .sql file with the service's own tool (`mysqldump`, `mariadb-dump`, `pg_dump`).

```text
kiln db dump [OPTIONS] <NAME> [DATABASE]
```

- `<NAME>`: The instance, e.g. mysql-8.4
- `[DATABASE]`: The database (default: every one)
- `-o, --output <OUTPUT>`: The file to write (default: \<instance>-\<database>-\<time>.sql here). Never overwritten

#### `kiln db list`

The instance's databases and their size (MySQL, MariaDB, PostgreSQL).

```text
kiln db list [OPTIONS] <NAME>
```

- `<NAME>`: The instance, e.g. mysql-8.4

#### `kiln db create`

Make an empty database.

```text
kiln db create [OPTIONS] <NAME> <DATABASE>
```

- `<NAME>`: The instance, e.g. mysql-8.4
- `<DATABASE>`: The database

#### `kiln db drop`

Delete a database and everything in it, after asking. It can't be undone: dump it first (`kiln db dump`) to keep a copy.

```text
kiln db drop [OPTIONS] <NAME> <DATABASE>
```

- `<NAME>`: The instance, e.g. mysql-8.4
- `<DATABASE>`: The database

#### `kiln db snapshot`

Keep a snapshot of a database in Kiln, to roll back to.

```text
kiln db snapshot [OPTIONS] <NAME> <DATABASE>
```

- `<NAME>`: The instance, e.g. mysql-8.4
- `<DATABASE>`: The database

#### `kiln db snapshots`

The instance's snapshots, newest first.

```text
kiln db snapshots [OPTIONS] <NAME>
```

- `<NAME>`: The instance, e.g. mysql-8.4

#### `kiln db keep`

Keep an automatic snapshot past the limit: Kiln won't delete it.

```text
kiln db keep [OPTIONS] <NAME> <SNAPSHOT>
```

- `<NAME>`: The instance, e.g. mysql-8.4
- `<SNAPSHOT>`: The snapshot's file name, from `kiln db snapshots`

#### `kiln db accept`

Say that a database is right as it is, after a load of it was cut off. The snapshots from before are kept.

```text
kiln db accept [OPTIONS] <NAME> [DATABASE]
```

- `<NAME>`: The instance, e.g. mysql-8.4
- `[DATABASE]`: The database; without it, everything a cut-off dump of the whole server was loading

#### `kiln db snapshot-due`

Take the daily snapshots that are due (kilnd runs it hourly while daily snapshots are on).

```text
kiln db snapshot-due [OPTIONS]
```

#### `kiln db snapshot-settings`

Show or change Kiln's own snapshots: before risky steps, daily, how many kept.

```text
kiln db snapshot-settings [OPTIONS]
```

- `--auto <AUTO>`: Snapshot before a branch switch, migrations, a drop: on or off
- `--daily <DAILY>`: A daily snapshot of each database a site uses: on or off
- `--keep <KEEP>`: Automatic snapshots kept per database (1–100)

#### `kiln db rollback`

Put a database back as a snapshot has it, after asking (a snapshot of it as it is now is kept first).

```text
kiln db rollback [OPTIONS] <NAME> <SNAPSHOT>
```

- `<NAME>`: The instance, e.g. mysql-8.4
- `<SNAPSHOT>`: The snapshot's file name, from `kiln db snapshots`

#### `kiln db restore`

Load a .sql file into an instance: into a database (made if missing), or the whole server for a dump of every database.

```text
kiln db restore [OPTIONS] <NAME> <FILE> [DATABASE]
```

- `<NAME>`: The instance, e.g. mysql-8.4
- `<FILE>`: The .sql file
- `[DATABASE]`: The database to load it into
- `-y, --yes`: Do not ask before loading over a database that is already there

### `kiln env`

Point a project's .env at a Kiln service (journaled: `kiln undo` reverses it).

#### `kiln env use`

Set the .env keys for an instance, e.g. `kiln env use mysql-8.4`: shows the old and new values first. A database instance also gets the project's database, made if missing.

```text
kiln env use [OPTIONS] <NAME>
```

- `<NAME>`: The instance (see `kiln service list`)
- `--project <PROJECT>`: The project folder (default: the current one)
- `--database <DATABASE>`: The database to use (default: the folder's name)
- `--cache`: Use this Redis instance for Laravel's cache (`CACHE_STORE=redis`)
- `--session`: Use it for sessions (`SESSION_DRIVER=redis`)
- `--queue`: Use it for queues (`QUEUE_CONNECTION=redis`)
- `-y, --yes`: Do not ask for confirmation

#### `kiln env show`

List a project's .env, secrets hidden unless --reveal (with --json: every key and value, and which ones are Kiln's).

```text
kiln env show [OPTIONS]
```

- `--project <PROJECT>`: The project folder (default: the current one)
- `--reveal`: Show the values of secrets (keys with KEY, SECRET, PASSWORD or TOKEN) too

### `kiln tool`

Database web tools served as sites: phpMyAdmin (pma.test) and Adminer (adminer.test), pointed at Kiln's instances.

#### `kiln tool add`

Download (checked against Kiln's pinned SHA-256) and serve a tool: phpmyadmin or adminer.

```text
kiln tool add [OPTIONS] <NAME>
```

#### `kiln tool remove`

Stop serving a tool and delete its files.

```text
kiln tool remove [OPTIONS] <NAME>
```

### `kiln migrate`

Move databases from another tool's server (Herd, XAMPP, a container) into one of Kiln's: copied, checked, and the original left as it is.

#### `kiln migrate scan`

The database servers other tools run on this PC, and how to reach them. Changes nothing.

```text
kiln migrate scan [OPTIONS]
```

#### `kiln migrate databases`

Copy databases from one server into one of Kiln's, after showing what will happen, and check each copy against what was read. A database that is already there is never replaced. Redis's databases are numbers: 0, 1….

```text
kiln migrate databases [OPTIONS] <FROM> <TO> [NAMES]...
```

- `<FROM>`: Where they are: a server attached with `kiln service attach`, or one of Kiln's
- `<TO>`: Where they go: one of Kiln's, e.g. mysql-9.7 (see `kiln service list`)
- `[NAMES]...`: The databases (default: every one)
- `--as <[DATABASE=]NAME>`: Another name for the copy: --as shop2 for the one database named, or --as shop=shop2, once for each
- `--keep-dumps`: Keep the dumps the copies were made from (Redis has none)
- `-y, --yes`: Do not ask for confirmation

#### `kiln migrate sites`

Bring Laravel Herd's sites into Kiln, after showing what will happen: parked folders, links, HTTPS, PHP versions and proxies. Herd and your projects stay as they are.

```text
kiln migrate sites [OPTIONS] [WHAT]...
```

- `[WHAT]...`: Only these: a parked folder's path, or a site or proxy by name (default: everything)
- `--plan`: Only show what would happen
- `--install-php`: Install the PHP versions these sites use and Kiln doesn't have
- `--undo`: Take what was brought over out of Kiln again
- `-y, --yes`: Do not ask for confirmation

## Git and AI assistants

### `kiln git`

A site's Git branch and worktrees, through your own Git. Never on a tree with uncommitted changes.

#### `kiln git branches`

The site's branch, its local branches, whether it has uncommitted changes, and its worktrees. Changes nothing.

```text
kiln git branches [OPTIONS] <SITE>
```

- `<SITE>`: The site, e.g. shop

#### `kiln git switch`

Switch the site's folder to another branch (`git switch`), only with no uncommitted changes.

```text
kiln git switch [OPTIONS] <SITE> <BRANCH>
```

- `<SITE>`: The site, e.g. shop
- `<BRANCH>`: The branch

#### `kiln git trust`

Trust the site's folder in your Git config (`safe.directory`), for a folder another Windows account owns, as Git itself suggests.

```text
kiln git trust [OPTIONS] <SITE>
```

- `<SITE>`: The site, e.g. shop

#### `kiln git worktree`

Worktrees of the site's repository, served as sites of their own.

#### `kiln git worktree add`

A worktree of a branch beside the project, served as \<branch>.\<site> and ready to use: the project's .env with its own address, its PHP version and HTTPS, its packages installed. Runs the project's Composer and npm scripts.

```text
kiln git worktree add [OPTIONS] <SITE> <BRANCH>
```

- `<SITE>`: The site, e.g. shop
- `<BRANCH>`: The branch
- `--new`: Make the branch, from the one the site is on
- `--db <DB>`: Its database: the site's (shared), or one of its own, empty and migrated (empty) or with the site's data (copy) \[default: shared\] \[possible values: shared, empty, copy\]
- `--no-install`: Leave out Composer, npm and the migrations

#### `kiln git worktree remove`

Stop serving a worktree and remove it (Git refuses if it has uncommitted changes). The branch stays, and so does a database Kiln made for it.

```text
kiln git worktree remove [OPTIONS] <SITE> <BRANCH>
```

- `<SITE>`: The site, e.g. shop
- `<BRANCH>`: The worktree's branch
- `--delete-database`: Delete the database Kiln made for it as well; a snapshot is kept

### `kiln mcp`

A Model Context Protocol server on standard input and output, for AI assistants: reads sites, services, logs and history. What else it may do is `kiln mcp access`.

```text
kiln mcp [OPTIONS] [COMMAND]
```

#### `kiln mcp access`

How far assistants may go: only read (the default); isolate: also make worktrees and databases of their own, run tests on a database no site uses, and change what they made; change: also what is yours. Without a level, shows it, and each tool.

```text
kiln mcp access [OPTIONS] [LEVEL]
```

- `[LEVEL]`: \[possible values: read, isolate, change\]

#### `kiln mcp allow-changes`

Let assistants start, stop and restart services and undo changes (`on`), as before there were levels; `off` lets them only read.

```text
kiln mcp allow-changes [OPTIONS] <STATE>
```

- `<STATE>`: \[possible values: on, off\]

## Sharing

### `kiln share`

Share a site through a Cloudflare quick tunnel: a public https://….trycloudflare.com address that reaches it while it's shared. Anyone with the address can open it.

```text
kiln share [OPTIONS] <SITE>
```

- `<SITE>`: The site, e.g. shop
- `--stop`: Stop sharing it
- `--lan`: On your local network instead: this PC's address and a port of its own

## Seeing what happens

### `kiln doctor`

Check Kiln's health: state, ports, web server, PHP, sites, DNS, certificates, shims. Changes nothing; exits with 1 if something failed. With --json, the findings are the result's data. With a site (or a folder), checks that project instead: its .env, packages, database, PHP and its answer.

```text
kiln doctor [OPTIONS] [SITE]
```

- `[SITE]`: A site's name, or a folder (with a path separator, or `.`)

### `kiln requests`

How fast each site answers, from the web server's access log: requests, failures, median, slowest 5%, the slowest requests. Changes nothing.

```text
kiln requests [OPTIONS] [SITE]
```

- `[SITE]`: One site, e.g. shop or shop.test

### `kiln logs`

Kiln's logs: without a source, every log Kiln knows of (its own, the web server's, PHP's, each service's, each Laravel site's); with one, its last lines.

```text
kiln logs [OPTIONS] [SOURCE]
```

- `[SOURCE]`: A log's id, as `kiln logs` lists it (such as `web`, `php`, `service:mysql`)
- `--lines <LINES>`: How many lines \[default: 200\]

### `kiln footprint`

What Kiln uses on this PC: memory and CPU per kind of Kiln process, disk use per folder. Changes nothing.

```text
kiln footprint [OPTIONS]
```

## Kiln itself

### `kiln setup`

What's set up and what isn't yet: the web server, PHP, HTTPS, the hosts file, the shims, starting at sign-in. What first-run onboarding asks about. Changes nothing.

```text
kiln setup [OPTIONS]
```

### `kiln settings`

Kiln's settings: the development TLD, the web server's ports (and whether Kiln picks them), PHP's worker count. Changes nothing.

```text
kiln settings [OPTIONS]
```

### `kiln config`

Edit a PHP's php.ini, a site's .env or a service's own settings, checked first and backed up. Targets: php:\<version>, env:\<site>, service:\<instance>.

#### `kiln config show`

Print the file (with --json: its path, text and backups).

```text
kiln config show [OPTIONS] <TARGET>
```

#### `kiln config save`

Write a new version from a file: the changed lines shown, checked, the old one backed up.

```text
kiln config save [OPTIONS] <TARGET>
```

- `--from <FROM>`: The new text
- `--staged <STAGED>`: Text the app staged (`config.stage`)
- `-y, --yes`: Do not ask for confirmation

#### `kiln config backups`

The backups, newest first.

```text
kiln config backups [OPTIONS] <TARGET>
```

#### `kiln config restore`

Put a backup back (itself a save: the current file is backed up first).

```text
kiln config restore [OPTIONS] <TARGET> <BACKUP>
```

- `-y, --yes`: Do not ask for confirmation

### `kiln updates`

What can be updated: PHP patch releases for Kiln's PHP, and a new Kiln on GitHub if checking for it is on (off by default).

```text
kiln updates [OPTIONS] [COMMAND]
```

#### `kiln updates check`

Ask GitHub once, now, for a newer Kiln.

```text
kiln updates check [OPTIONS]
```

#### `kiln updates install`

Install the newest Kiln over this one: downloaded, checked against Kiln's signature, then installed by its setup. Everything Kiln runs stops for it and starts again.

```text
kiln updates install [OPTIONS]
```

- `-y, --yes`: Do not ask for confirmation
- `--from <FOLDER>`: Use the setup and signature in this folder instead of downloading them

#### `kiln updates check-kiln`

Let Kiln ask GitHub for its newest release (`on`), or not (`off`, the default).

```text
kiln updates check-kiln [OPTIONS] <STATE>
```

- `<STATE>`: \[possible values: on, off\]

### `kiln app`

A site that serves itself (Go, Rust, Python, Node): start, stop and read its app. And `enable`/`disable`: Kiln's own desktop app when you sign in.

#### `kiln app start`

Run a site's own app and keep it running: its command is shown first, and asked about again when it changes. `[app]` in the project's `kiln.toml` sets it.

```text
kiln app start [OPTIONS] <SITE>
```

- `<SITE>`: The site, e.g. `shop` or `shop.test`
- `--no-wait`: Come back once it is started, not once it answers

#### `kiln app stop`

Stop a site's own app; its page says so until it is started again.

```text
kiln app stop [OPTIONS] <SITE>
```

#### `kiln app restart`

Stop a site's own app and start it again, for code it doesn't pick up by itself.

```text
kiln app restart [OPTIONS] <SITE>
```

- `--no-wait`: Come back once it is started, not once it answers

#### `kiln app logs`

The last lines a site's own app printed.

```text
kiln app logs [OPTIONS] <SITE>
```

- `--lines <LINES>`: \[default: 50\]

#### `kiln app enable`

Start Kiln's app in the tray when you sign in; it starts the daemon too. Takes over Kiln's login item from `kiln daemon enable` (journaled, undoable).

```text
kiln app enable [OPTIONS]
```

#### `kiln app disable`

Start nothing of Kiln's at sign-in (the app's item and the daemon's).

```text
kiln app disable [OPTIONS]
```

### `kiln daemon`

Kiln's optional background daemon (kilnd): keeps the web server running.

#### `kiln daemon start`

Start the daemon for this user (it runs until stopped or you log out).

```text
kiln daemon start [OPTIONS]
```

#### `kiln daemon stop`

Stop the daemon. The web server keeps running.

```text
kiln daemon stop [OPTIONS]
```

#### `kiln daemon status`

Show whether the daemon runs and what it watches.

```text
kiln daemon status [OPTIONS]
```

#### `kiln daemon enable`

Start the daemon whenever you log in (and now). Undo with `disable` or `kiln undo`.

```text
kiln daemon enable [OPTIONS]
```

- `-y, --yes`: Do not ask for confirmation

#### `kiln daemon disable`

Stop starting the daemon at login. A running daemon keeps running.

```text
kiln daemon disable [OPTIONS]
```

- `-y, --yes`: Do not ask for confirmation

#### `kiln daemon call`

Make one call to the daemon's API and print the JSON result.

```text
kiln daemon call [OPTIONS] <METHOD> [PARAMS]
```

- `<METHOD>`: The method, e.g. `web.status`
- `[PARAMS]`: Its parameters as JSON

### `kiln history`

List what Kiln changed on this machine (newest first) and what is still in effect.

```text
kiln history [OPTIONS]
```

- `--all`: Include operations that were undone or rolled back

### `kiln undo`

Undo a recorded operation by its number (see `kiln history`), or the newest one.

```text
kiln undo [OPTIONS] [ID]
```

- `[ID]`: The operation number (see `kiln history`); default: the newest one still in effect
- `--force`: Undo even if the target was edited by hand since (overwrites those edits)
- `-y, --yes`: Do not ask for confirmation

### `kiln plan`

Show what a change would do, without applying it.

#### `kiln plan uninstall`

Show what `kiln uninstall` would do (same as `kiln uninstall --dry-run`).

```text
kiln plan uninstall [OPTIONS]
```

#### `kiln plan hosts`

Preview Kiln's managed block in the hosts file for the given site names.

```text
kiln plan hosts [OPTIONS] [NAMES]...
```

- `[NAMES]...`: Site names, with or without the TLD (e.g. `blog` or `blog.test`)
- `--tld <TLD>`: The development TLD; defaults to Kiln's (`test` unless chosen at `kiln ca init`)
- `--file <FILE>`: Hosts file to read instead of the system one

### `kiln cache`

Kiln's download cache: `kiln cache clear` removes it; Kiln downloads again what it needs.

#### `kiln cache clear`

Remove the verified copies of downloads Kiln has already installed.

```text
kiln cache clear [OPTIONS]
```

### `kiln state`

Inspect Kiln's own state database.

#### `kiln state info`

Where the state database is, its schema version and journal summary.

```text
kiln state info [OPTIONS]
```

- `--dir <DIR>`: State directory to inspect instead of the per-user default

### `kiln shutdown`

Stop everything that runs from Kiln's programs: the app, the daemon, the web server and PHP, and the services. Fails, and names what still runs, if something does. Nothing is marked stopped: opening the app starts the web server and PHP again, and `kiln services resume` the services. Installers run this before replacing Kiln's files (0117).

```text
kiln shutdown [OPTIONS]
```

### `kiln uninstall`

Remove Kiln: stop it, undo every system change (newest first), delete its folders. Always shows the full plan first; your projects and other tools are never touched.

```text
kiln uninstall [OPTIONS]
```

- `--dry-run`: Show the plan and change nothing
- `--keep-files`: Stop and undo system changes, but keep Kiln's folders (e.g. before reinstalling)
- `-y, --yes`: Do not ask for confirmation (the plan is still printed)
- `--delete-data`: Also delete the services' data (databases, caught mail). Without it, uninstall refuses while there is any
- `--keep-data`: Copy the services' data to `Kiln data (<date>)` in your home folder, then uninstall

## Other commands

### `kiln queue`

A Laravel site's queue: how many jobs wait, and which failed.

#### `kiln queue show`

How many jobs wait, and the newest that failed; with an id, that one's whole error.

```text
kiln queue show [OPTIONS] <SITE> [ID]
```

- `<SITE>`: The site, e.g. shop
- `[ID]`: A failed job's id

#### `kiln queue retry`

Put a failed job back on its queue, where a worker runs it again.

```text
kiln queue retry [OPTIONS] <SITE> <ID>
```

- `<SITE>`: The site, e.g. shop
- `<ID>`: A failed job's id, or `all`

#### `kiln queue forget`

Delete a failed job. It can't be run again after.

```text
kiln queue forget [OPTIONS] <SITE> <ID>
```

- `<SITE>`: The site, e.g. shop
- `<ID>`: A failed job's id, or `all`
- `--yes`: Don't ask

### `kiln queries`

The database queries of each request to a Laravel site being recorded: how many, how long, where in your code they came from, and which repeat.

```text
kiln queries [OPTIONS] <SITE> [REQUEST]
```

- `<SITE>`: The site, e.g. shop
- `[REQUEST]`: One request in full, by its id from the list

### `kiln record`

Record what a Laravel site's requests do, for `kiln queries`. Off until you turn it on.

#### `kiln record on`

Record each request to a Laravel site from now on: its queries, calls to other servers, jobs. Only that site's requests cost a little more; the project isn't changed.

```text
kiln record on [OPTIONS] <SITE>
```

#### `kiln record off`

Stop recording. What was recorded stays.

```text
kiln record off [OPTIONS] <SITE>
```

#### `kiln record clear`

Delete what was recorded of a site.

```text
kiln record clear [OPTIONS] <SITE>
```

### `kiln completion`

Print what makes your shell complete Kiln's commands with Tab. In PowerShell, add to your profile: `kiln completion powershell | Out-String | Invoke-Expression`.

```text
kiln completion [OPTIONS] <SHELL>
```

- `<SHELL>`: powershell, bash, zsh, fish or elvish \[possible values: bash, elvish, fish, powershell, zsh\]
