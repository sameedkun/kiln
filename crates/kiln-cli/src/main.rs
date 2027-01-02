//! `kiln` CLI: previews (`plan`), state inspection (`state info`), hosts block changes
//! (`hosts set|sync|clear`), the local CA (`ca`), sites and the web server (`link`, `secure`,
//! `web`), PHP runtimes (`php`), and `undo`.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use kiln_core::Tld;
use kiln_platform::hosts;

// First: its `say!` and `say_err!` macros are used by every module after it.
#[macro_use]
mod out;
mod app;
mod app_databases;
mod apply;
mod coexist;
mod config;
mod daemon;
mod doctor;
mod domain;
mod dump;
mod editor;
mod env;
mod ext;
mod external;
mod footprint;
mod git;
mod groups;
mod herd_plan;
mod history;
mod init;
mod kept;
mod link_apps;
mod loading;
mod lock;
mod logs;
mod mcp;
mod mcp_log;
mod mcp_made;
mod migrate;
mod migrate_mongo;
mod migrate_redis;
mod migrate_sites;
mod new;
mod node;
mod own_service;
mod pecl;
mod php;
mod pool;
mod project;
mod proxy;
mod queries;
mod queue;
mod requests;
mod run;
mod self_update;
mod service;
mod service_update;
mod services_up;
mod share;
mod shutdown;
mod site_app;
mod site_doctor;
mod snapshot;
mod state_format;
mod stop;
mod tinker;
mod tool;
mod toolchain;
mod uninstall;
mod updates;
mod web;
mod whole_postgres;
mod wordpress;
mod worktree;
mod worktree_db;
mod xdebug;

pub(crate) use lock::change_lock;

#[derive(Debug, Parser)]
#[command(
    name = "kiln",
    version,
    about = "Local PHP development environment (alpha)"
)]
struct Cli {
    /// Print JSON Lines for programs instead of text (ADR 0053): events, then one `result`
    /// or `error`. Never asks on the terminal.
    #[arg(long, global = true)]
    json: bool,
    /// With --json: answer yes to the command's confirmation. Without it, a command that
    /// asks stops there with exit code 3, after showing its preview.
    #[arg(long, global = true)]
    confirmed: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Show what a change would do, without applying it.
    Plan {
        #[command(subcommand)]
        target: PlanTarget,
    },
    /// Inspect Kiln's own state database.
    State {
        #[command(subcommand)]
        action: StateAction,
    },
    /// Manage Kiln's block in the system hosts file (Windows; needs administrator approval).
    Hosts {
        #[command(subcommand)]
        action: HostsAction,
    },
    /// Kiln's local certificate authority (only ever valid for the development TLD).
    Ca {
        #[command(subcommand)]
        action: CaAction,
    },
    /// Serve a folder as <name>.test, over plain HTTP unless --secure is given.
    Link {
        #[command(flatten)]
        options: LinkOptions,
    },
    /// Stop serving a site. Its files are untouched.
    Unlink { name: String },
    /// Serve `<name>.test` from a local dev server: a port (5173), `host:port`, or
    /// `http(s)://host:port` on this machine. Live reload keeps working through it.
    Proxy {
        name: String,
        target: String,
        /// Serve it over HTTPS.
        #[arg(long)]
        secure: bool,
    },
    /// Stop serving a proxy site.
    Unproxy { name: String },
    /// Serve every subfolder of a folder as <subfolder>.test (default: the current folder).
    Park { path: Option<PathBuf> },
    /// Stop serving a parked folder's subfolders. Nothing is deleted.
    Unpark { path: Option<PathBuf> },
    /// Turn HTTPS on for a site (HTTP then redirects to it). Needs `kiln ca init` once.
    Secure { name: String },
    /// Turn HTTPS off for a site again; it is served over plain HTTP.
    Unsecure { name: String },
    /// List sites (linked and parked) with their URLs, framework and document root.
    Sites,
    /// Pin a site to a PHP version, e.g. `kiln isolate 8.3` in its folder, or `kiln isolate 8.3 blog`.
    Isolate {
        /// A minor version (newest installed patch) or an exact one, e.g. 8.3 or 8.3.36.
        version: String,
        /// The site (default: the one whose folder contains the current folder).
        site: Option<String>,
    },
    /// Let a site use the default PHP version again.
    Unisolate { site: Option<String> },
    /// Check Kiln's health: state, ports, web server, PHP, sites, DNS, certificates, shims.
    /// Changes nothing; exits with 1 if something failed.
    /// With --json, the findings are the result's data.
    /// With a site (or a folder), checks that project instead: its .env, packages, database,
    /// PHP and its answer (ADR 0081).
    Doctor {
        /// A site's name, or a folder (with a path separator, or `.`).
        site: Option<String>,
    },
    /// What can be updated: PHP patch releases for Kiln's PHP, and a new Kiln on GitHub if
    /// checking for it is on (off by default; ADR 0064).
    Updates {
        #[command(subcommand)]
        action: Option<UpdatesAction>,
    },
    /// A Model Context Protocol server on standard input and output, for AI assistants: reads
    /// sites, services, logs and history. What else it may do is `kiln mcp access` (ADR 0066,
    /// ADR 0100).
    Mcp {
        #[command(subcommand)]
        action: Option<McpAction>,
    },
    /// A site's Git branch and worktrees, through your own Git (ADR 0075). Never on a tree
    /// with uncommitted changes.
    Git {
        #[command(subcommand)]
        action: GitAction,
    },
    /// Run PHP in a Laravel site's app (`php artisan tinker --execute`), with its PHP
    /// (ADR 0079).
    Tinker {
        /// The site, e.g. shop.
        site: String,
        /// The PHP to run, e.g. `echo App\Models\User::count();`. Only what it prints shows.
        code: String,
    },
    /// A Laravel site's queue: how many jobs wait, and which failed (ADR 0107).
    Queue {
        #[command(subcommand)]
        action: QueueAction,
    },
    /// Share a site through a Cloudflare quick tunnel: a public https://….trycloudflare.com
    /// address that reaches it while it's shared (ADR 0076). Anyone with the address can open it.
    Share {
        /// The site, e.g. shop.
        site: String,
        /// Stop sharing it.
        #[arg(long)]
        stop: bool,
        /// On your local network instead: this PC's address and a port of its own (ADR 0076).
        #[arg(long)]
        lan: bool,
    },
    /// Names without the hosts file (Windows, ADR 0078): `on` adds one rule to Windows' name
    /// resolution policy (an administrator prompt) so every name under Kiln's TLD reaches
    /// this PC through Kiln; `off` takes it out. Previewed, and in History.
    Dns {
        /// on, off or status.
        state: String,
        /// Do not ask for confirmation.
        #[arg(long, short)]
        yes: bool,
    },
    /// Put a site in a group (sites that belong together, shown together), or with no group
    /// given, take it out of its group (ADR 0074).
    Group {
        /// The site, e.g. shop or shop.test.
        site: String,
        /// The group's name, e.g. "Acme".
        group: Option<String>,
    },
    /// Run a site's own command with its PHP, in its folder: artisan, composer or a tool in
    /// vendor/bin, e.g. `kiln run shop artisan migrate:status` or `kiln run shop pest`
    /// (ADR 0084). `--list` says what the site has.
    Run {
        /// The site, e.g. shop or shop.test.
        site: String,
        /// List what the site can run instead.
        #[arg(long)]
        list: bool,
        /// The command and its arguments.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },
    /// Run a project's tests (Pest or `PHPUnit`), never on a database a site uses: refused when
    /// phpunit.xml would leave them on one, or when Kiln can't tell (ADR 0100). `kiln run`
    /// runs them as they are.
    Test {
        /// The site, e.g. shop or feature-x.shop.
        site: String,
        /// Only the tests whose name matches.
        #[arg(long, allow_hyphen_values = true)]
        filter: Option<String>,
    },
    /// Open a site's folder in your editor, or with --goto a file in it at a line, e.g.
    /// `kiln code shop --goto app/Models/User.php:42` (ADR 0085).
    Code {
        /// The site (default: the one whose folder you're in).
        site: Option<String>,
        /// A file in the site (relative, or absolute inside its folder), with :line or (line).
        #[arg(long)]
        goto: Option<String>,
    },
    /// The editors Kiln finds, and the one sites open in; `kiln editor use <id>` chooses one
    /// (ADR 0085).
    Editor {
        #[command(subcommand)]
        action: Option<EditorAction>,
    },
    /// Edit a PHP's php.ini, a site's .env or a service's own settings, checked first and
    /// backed up (ADR 0089). Targets: php:<version>, env:<site>, service:<instance>.
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// A site's other names, kept by Kiln (not in the project): add, remove or list them
    /// (ADR 0083).
    Domain {
        #[command(subcommand)]
        action: DomainAction,
    },
    /// How fast each site answers, from the web server's access log: requests, failures,
    /// median, slowest 5%, the slowest requests (ADR 0065). Changes nothing.
    Requests {
        /// One site, e.g. shop or shop.test.
        site: Option<String>,
    },
    /// The database queries of each request to a Laravel site being recorded: how many, how long,
    /// where in your code they came from, and which repeat (ADR 0105).
    Queries {
        /// The site, e.g. shop.
        site: String,
        /// One request in full, by its id from the list.
        request: Option<String>,
    },
    /// Record what a Laravel site's requests do, for `kiln queries`. Off until you turn it on.
    Record {
        #[command(subcommand)]
        action: RecordAction,
    },
    /// Print what makes your shell complete Kiln's commands with Tab. In PowerShell, add to your
    /// profile: `kiln completion powershell | Out-String | Invoke-Expression`.
    Completion {
        /// powershell, bash, zsh, fish or elvish.
        shell: clap_complete::Shell,
    },
    /// What Kiln uses on this PC: memory and CPU per kind of Kiln process, disk use per folder
    /// (ADR 0063). Changes nothing.
    Footprint,
    /// Kiln's download cache: `kiln cache clear` removes it; Kiln downloads again what it
    /// needs.
    Cache {
        #[command(subcommand)]
        action: CacheAction,
    },
    /// Kiln's logs: without a source, every log Kiln knows of (its own, the web server's,
    /// PHP's, each service's, each Laravel site's); with one, its last lines (ADR 0059).
    Logs {
        /// A log's id, as `kiln logs` lists it (such as `web`, `php`, `service:mysql`).
        source: Option<String>,
        /// How many lines.
        #[arg(long, default_value_t = 200)]
        lines: usize,
    },
    /// Kiln's settings: the development TLD, the web server's ports (and whether Kiln picks
    /// them), PHP's worker count (ADR 0058). Changes nothing.
    Settings,
    /// What's set up and what isn't yet: the web server, PHP, HTTPS, the hosts file, the shims,
    /// starting at sign-in. What first-run onboarding asks about (ADR 0057). Changes nothing.
    Setup,
    /// Show what `php`, `composer` and `node` run in a folder (default: the current one), and
    /// why.
    Which { path: Option<PathBuf> },
    /// Composer (verified download from getcomposer.org, run through the `composer` shim).
    Composer {
        #[command(subcommand)]
        action: ComposerAction,
    },
    /// The `php`, `composer`, `node`, `npm`, `npx` and `corepack` commands on your PATH that
    /// follow each project's PHP and Node versions.
    Shims {
        #[command(subcommand)]
        action: ShimsAction,
    },
    /// The `kiln` command itself in every terminal: its folder on your user PATH. The Windows
    /// installer turns it on.
    #[cfg(windows)]
    Path {
        #[command(subcommand)]
        action: PathAction,
    },
    /// PHP runtimes from windows.php.net (verified downloads, into Kiln's own folder).
    Php {
        #[command(subcommand)]
        action: PhpAction,
    },
    /// Node runtimes from nodejs.org (signature-checked downloads, into Kiln's own folder).
    Node {
        #[command(subcommand)]
        action: NodeAction,
    },
    /// Kiln's web server (Caddy, running as kiln-caddy).
    Web {
        #[command(subcommand)]
        action: WebAction,
    },
    /// Create a Laravel project with Kiln's PHP and Composer, and serve it as <name>.test.
    New {
        /// Project and site name, e.g. shop (served as shop.test).
        name: String,
        /// What to start from: laravel, react, vue, livewire (Laravel's starter kits), symfony,
        /// wordpress (from wordpress.org, with --db), bedrock or empty.
        #[arg(long, default_value = "laravel")]
        template: String,
        /// Folder to create it in (default: the current folder).
        #[arg(long)]
        path: Option<PathBuf>,
        /// PHP version to use, e.g. 8.3; also written to the project's kiln.toml.
        #[arg(long)]
        php: Option<String>,
        /// Serve it over HTTPS.
        #[arg(long)]
        secure: bool,
        /// Use a Kiln database: mysql, mariadb or pgsql (its first instance), or an instance
        /// such as mysql-8.4. Its .env is pointed there and the migrations run.
        #[arg(long)]
        db: Option<String>,
    },
    /// Set up a project cloned from Git and serve it: Composer and npm installs, .env and its
    /// key, a database, migrations, the storage link, the front end built. Each step is
    /// skipped when it's done, so running it again picks up where it stopped.
    Init {
        /// The project folder (default: the current one).
        path: Option<PathBuf>,
        /// Use a Kiln database: mysql, mariadb or pgsql (its first instance), or an instance
        /// such as mysql-8.4. Its .env is pointed there and the migrations run.
        #[arg(long)]
        db: Option<String>,
        /// PHP version to use, e.g. 8.3; written to a new kiln.toml.
        #[arg(long)]
        php: Option<String>,
        /// Serve it over HTTPS.
        #[arg(long)]
        secure: bool,
        /// Seed the database after migrating.
        #[arg(long)]
        seed: bool,
        /// Leave the front end (npm) out.
        #[arg(long)]
        no_build: bool,
        /// Do not ask before running the steps.
        #[arg(long, short)]
        yes: bool,
    },
    /// Bring a project's settings over from another tool.
    Import {
        #[command(subcommand)]
        from: ImportFrom,
    },
    /// Move databases from another tool's server (Herd, XAMPP, a container) into one of
    /// Kiln's: copied, checked, and the original left as it is (ADR 0097).
    Migrate {
        #[command(subcommand)]
        action: MigrateAction,
    },
    /// Services such as Mailpit: instances that run on this computer only, each with its data.
    Service {
        #[command(subcommand)]
        action: ServiceAction,
    },
    /// Open a database service's client on an instance (`kiln db mysql-8.4 [database]`), or
    /// dump and restore its data as portable .sql files.
    #[command(args_conflicts_with_subcommands = true)]
    Db {
        #[command(subcommand)]
        action: Option<DbAction>,
        /// The instance, e.g. mysql-8.4 (see `kiln service list`).
        name: Option<String>,
        /// A database to open.
        database: Option<String>,
    },
    /// Point a project's .env at a Kiln service (journaled: `kiln undo` reverses it).
    Env {
        #[command(subcommand)]
        action: EnvAction,
    },
    /// Database web tools served as sites: phpMyAdmin (pma.test) and Adminer (adminer.test),
    /// pointed at Kiln's instances.
    Tool {
        #[command(subcommand)]
        action: ToolAction,
    },
    /// Start or stop all services at once.
    Services {
        #[command(subcommand)]
        action: ServicesAction,
    },
    /// A site that serves itself (Go, Rust, Python, Node): start, stop and read its app. And
    /// `enable`/`disable`: Kiln's own desktop app when you sign in.
    App {
        #[command(subcommand)]
        action: AppAction,
    },
    /// Kiln's optional background daemon (kilnd): keeps the web server running.
    Daemon {
        #[command(subcommand)]
        action: DaemonAction,
    },
    /// List what Kiln changed on this machine (newest first) and what is still in effect.
    History {
        /// Include operations that were undone or rolled back.
        #[arg(long)]
        all: bool,
    },
    /// Stop everything that runs from Kiln's programs: the app, the daemon, the web server
    /// and PHP, and the services. Fails, and names what still runs, if something does. Nothing
    /// is marked stopped: opening the app starts the web server and PHP again, and
    /// `kiln services resume` the services. Installers run this before replacing Kiln's files
    /// (ADR 0093, 0117).
    Shutdown,
    /// Remove Kiln: stop it, undo every system change (newest first), delete its folders.
    /// Always shows the full plan first; your projects and other tools are never touched.
    Uninstall {
        #[command(flatten)]
        options: uninstall::Options,
    },
    /// Undo a recorded operation by its number (see `kiln history`), or the newest one.
    Undo {
        /// The operation number (see `kiln history`); default: the newest one still in effect.
        id: Option<u64>,
        /// Undo even if the target was edited by hand since (overwrites those edits).
        #[arg(long)]
        force: bool,
        /// Do not ask for confirmation.
        #[arg(long, short)]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
enum ImportFrom {
    /// Write the folder's kiln.toml from its Laravel Herd herd.yml (name, PHP, HTTPS, aliases),
    /// and link the folder if it isn't a site yet.
    Herd {
        /// The project folder (default: the current one).
        path: Option<PathBuf>,
        /// Replace an existing kiln.toml.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Debug, Subcommand)]
enum RecordAction {
    /// Record each request to a Laravel site from now on: its queries, calls to other servers,
    /// jobs. Only that site's requests cost a little more; the project isn't changed.
    On { site: String },
    /// Stop recording. What was recorded stays.
    Off { site: String },
    /// Delete what was recorded of a site.
    Clear { site: String },
}

#[derive(Debug, Subcommand)]
enum MigrateAction {
    /// The database servers other tools run on this PC, and how to reach them. Changes nothing.
    Scan,
    /// Copy databases from one server into one of Kiln's, after showing what will happen, and
    /// check each copy against what was read. A database that is already there is never replaced.
    /// Redis's databases are numbers: 0, 1…
    Databases {
        /// Where they are: a server attached with `kiln service attach`, or one of Kiln's.
        from: String,
        /// Where they go: one of Kiln's, e.g. mysql-9.7 (see `kiln service list`).
        to: String,
        /// The databases (default: every one).
        names: Vec<String>,
        /// Another name for the copy: --as shop2 for the one database named, or --as shop=shop2,
        /// once for each.
        #[arg(long = "as", value_name = "[DATABASE=]NAME")]
        rename: Vec<String>,
        /// Keep the dumps the copies were made from (Redis has none).
        #[arg(long)]
        keep_dumps: bool,
        /// Do not ask for confirmation.
        #[arg(long, short)]
        yes: bool,
    },
    /// Bring Laravel Herd's sites into Kiln, after showing what will happen: parked folders, links,
    /// HTTPS, PHP versions and proxies. Herd and your projects stay as they are.
    Sites {
        /// Only these: a parked folder's path, or a site or proxy by name (default: everything).
        what: Vec<String>,
        /// Only show what would happen.
        #[arg(long, conflicts_with_all = ["undo", "yes"])]
        plan: bool,
        /// Install the PHP versions these sites use and Kiln doesn't have.
        #[arg(long, conflicts_with = "undo")]
        install_php: bool,
        /// Take what was brought over out of Kiln again.
        #[arg(long, conflicts_with = "what")]
        undo: bool,
        /// Do not ask for confirmation.
        #[arg(long, short)]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
enum QueueAction {
    /// How many jobs wait, and the newest that failed; with an id, that one's whole error.
    Show {
        /// The site, e.g. shop.
        site: String,
        /// A failed job's id.
        id: Option<String>,
    },
    /// Put a failed job back on its queue, where a worker runs it again.
    Retry {
        /// The site, e.g. shop.
        site: String,
        /// A failed job's id, or `all`.
        id: String,
    },
    /// Delete a failed job. It can't be run again after.
    Forget {
        /// The site, e.g. shop.
        site: String,
        /// A failed job's id, or `all`.
        id: String,
        /// Don't ask.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
enum GitAction {
    /// The site's branch, its local branches, whether it has uncommitted changes, and its
    /// worktrees. Changes nothing.
    Branches {
        /// The site, e.g. shop.
        site: String,
    },
    /// Switch the site's folder to another branch (`git switch`), only with no uncommitted
    /// changes.
    Switch {
        /// The site, e.g. shop.
        site: String,
        /// The branch.
        branch: String,
    },
    /// Trust the site's folder in your Git config (`safe.directory`), for a folder another
    /// Windows account owns, as Git itself suggests.
    Trust {
        /// The site, e.g. shop.
        site: String,
    },
    /// Worktrees of the site's repository, served as sites of their own.
    Worktree {
        #[command(subcommand)]
        action: WorktreeAction,
    },
}

#[derive(Debug, Subcommand)]
enum WorktreeAction {
    /// A worktree of a branch beside the project, served as <branch>.<site> and ready to use:
    /// the project's .env with its own address, its PHP version and HTTPS, its packages
    /// installed (ADR 0098). Runs the project's Composer and npm scripts.
    Add {
        /// The site, e.g. shop.
        site: String,
        /// The branch.
        branch: String,
        /// Make the branch, from the one the site is on.
        #[arg(long)]
        new: bool,
        /// Its database: the site's (shared), or one of its own, empty and migrated (empty) or
        /// with the site's data (copy).
        #[arg(long, value_parser = ["shared", "empty", "copy"], default_value = "shared")]
        db: String,
        /// Leave out Composer, npm and the migrations.
        #[arg(long)]
        no_install: bool,
    },
    /// Stop serving a worktree and remove it (Git refuses if it has uncommitted changes).
    /// The branch stays, and so does a database Kiln made for it.
    Remove {
        /// The site, e.g. shop.
        site: String,
        /// The worktree's branch.
        branch: String,
        /// Delete the database Kiln made for it as well; a snapshot is kept.
        #[arg(long)]
        delete_database: bool,
    },
}

#[derive(Debug, Subcommand)]
enum DbAction {
    /// Write a database (or all of them) to a .sql file with the service's own tool
    /// (`mysqldump`, `mariadb-dump`, `pg_dump`).
    Dump {
        /// The instance, e.g. mysql-8.4.
        name: String,
        /// The database (default: every one).
        database: Option<String>,
        /// The file to write (default: <instance>-<database>-<time>.sql here). Never overwritten.
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// The instance's databases and their size (MySQL, MariaDB, PostgreSQL).
    List {
        /// The instance, e.g. mysql-8.4.
        name: String,
    },
    /// Make an empty database.
    Create {
        /// The instance, e.g. mysql-8.4.
        name: String,
        /// The database.
        database: String,
    },
    /// Delete a database and everything in it, after asking. It can't be undone: dump it
    /// first (`kiln db dump`) to keep a copy.
    Drop {
        /// The instance, e.g. mysql-8.4.
        name: String,
        /// The database.
        database: String,
    },
    /// Keep a snapshot of a database in Kiln, to roll back to (ADR 0079).
    Snapshot {
        /// The instance, e.g. mysql-8.4.
        name: String,
        /// The database.
        database: String,
    },
    /// The instance's snapshots, newest first.
    Snapshots {
        /// The instance, e.g. mysql-8.4.
        name: String,
    },
    /// Keep an automatic snapshot past the limit: Kiln won't delete it (ADR 0086).
    Keep {
        /// The instance, e.g. mysql-8.4.
        name: String,
        /// The snapshot's file name, from `kiln db snapshots`.
        snapshot: String,
    },
    /// Say that a database is right as it is, after a load of it was cut off (ADR 0116). The snapshots
    /// from before are kept.
    Accept {
        /// The instance, e.g. mysql-8.4.
        name: String,
        /// The database; without it, everything a cut-off dump of the whole server was loading.
        database: Option<String>,
    },
    /// Take the daily snapshots that are due (kilnd runs it hourly while daily snapshots are
    /// on; ADR 0086).
    SnapshotDue,
    /// Show or change Kiln's own snapshots: before risky steps, daily, how many kept (ADR 0086).
    SnapshotSettings {
        /// Snapshot before a branch switch, migrations, a drop: on or off.
        #[arg(long)]
        auto: Option<String>,
        /// A daily snapshot of each database a site uses: on or off.
        #[arg(long)]
        daily: Option<String>,
        /// Automatic snapshots kept per database (1–100).
        #[arg(long)]
        keep: Option<usize>,
    },
    /// Put a database back as a snapshot has it, after asking (a snapshot of it as it is now
    /// is kept first).
    Rollback {
        /// The instance, e.g. mysql-8.4.
        name: String,
        /// The snapshot's file name, from `kiln db snapshots`.
        snapshot: String,
    },
    /// Load a .sql file into an instance: into a database (made if missing), or the whole
    /// server for a dump of every database.
    Restore {
        /// The instance, e.g. mysql-8.4.
        name: String,
        /// The .sql file.
        file: PathBuf,
        /// The database to load it into.
        database: Option<String>,
        /// Do not ask before loading over a database that is already there.
        #[arg(long, short)]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
enum ConfigAction {
    /// Print the file (with --json: its path, text and backups).
    Show { target: String },
    /// Write a new version from a file: the changed lines shown, checked, the old one backed up.
    Save {
        target: String,
        /// The new text.
        #[arg(long)]
        from: Option<PathBuf>,
        /// Text the app staged (`config.stage`).
        #[arg(long)]
        staged: Option<String>,
        /// Do not ask for confirmation.
        #[arg(long, short)]
        yes: bool,
    },
    /// The backups, newest first.
    Backups { target: String },
    /// Put a backup back (itself a save: the current file is backed up first).
    Restore {
        target: String,
        backup: String,
        /// Do not ask for confirmation.
        #[arg(long, short)]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
enum EditorAction {
    /// Choose the editor: vscode, cursor, phpstorm, zed or sublime; `auto` picks the first found.
    Use { id: String },
}

#[derive(Debug, Subcommand)]
enum DomainAction {
    /// Give a site other names, e.g. `kiln domain add shop admin api` (admin.test, api.test).
    Add {
        /// The site, e.g. shop or shop.test.
        site: String,
        /// The names, short (admin) or with the TLD (admin.test).
        #[arg(required = true)]
        names: Vec<String>,
    },
    /// Take names Kiln added away from a site.
    Remove {
        site: String,
        #[arg(required = true)]
        names: Vec<String>,
    },
    /// Each site's other names, Kiln's and its kiln.toml's.
    List { site: Option<String> },
}

#[derive(Debug, Subcommand)]
enum EnvAction {
    /// Set the .env keys for an instance, e.g. `kiln env use mysql-8.4`: shows the old and new
    /// values first. A database instance also gets the project's database, made if missing.
    Use {
        /// The instance (see `kiln service list`).
        name: String,
        /// The project folder (default: the current one).
        #[arg(long)]
        project: Option<PathBuf>,
        /// The database to use (default: the folder's name).
        #[arg(long)]
        database: Option<String>,
        /// Use this Redis instance for Laravel's cache (`CACHE_STORE=redis`).
        #[arg(long)]
        cache: bool,
        /// Use it for sessions (`SESSION_DRIVER=redis`).
        #[arg(long)]
        session: bool,
        /// Use it for queues (`QUEUE_CONNECTION=redis`).
        #[arg(long)]
        queue: bool,
        /// Do not ask for confirmation.
        #[arg(long, short)]
        yes: bool,
    },
    /// List a project's .env, secrets hidden unless --reveal (with --json: every key and value,
    /// and which ones are Kiln's).
    Show {
        /// The project folder (default: the current one).
        #[arg(long)]
        project: Option<PathBuf>,
        /// Show the values of secrets (keys with KEY, SECRET, PASSWORD or TOKEN) too.
        #[arg(long)]
        reveal: bool,
    },
}

#[derive(Debug, Subcommand)]
enum ToolAction {
    /// Download (checked against Kiln's pinned SHA-256) and serve a tool: phpmyadmin or adminer.
    Add { name: String },
    /// Stop serving a tool and delete its files.
    Remove { name: String },
}

#[derive(Debug, Subcommand)]
enum ServiceAction {
    /// What Kiln can run: every kind with its versions for this machine, licence and ports.
    Catalog,
    /// Which services are on an older patch than the one Kiln pins for their series (ADR 0090).
    Updates,
    /// Use a MySQL, MariaDB, PostgreSQL, Redis or MongoDB server Kiln doesn't run (Herd's, XAMPP's,
    /// a container) for wiring and copying, and the first three for dumps and snapshots; Kiln never
    /// starts or changes it (ADR 0091).
    Attach {
        /// mysql, mariadb, postgres, redis or mongodb.
        kind: String,
        /// Its port on 127.0.0.1.
        #[arg(long)]
        port: u16,
        /// The name it gets in Kiln (default: <kind>-<port>).
        #[arg(long)]
        name: Option<String>,
        /// Its login (default: root, or postgres; none for redis and mongodb).
        #[arg(long)]
        user: Option<String>,
        /// Its password (default: none).
        #[arg(long)]
        password: Option<String>,
        /// Its password, staged by the app (`config.stage`), so it never shows in a job.
        #[arg(long)]
        password_staged: Option<String>,
        /// Its install folder (the one with bin\ in it), for its own client and dump tools
        /// (default: found from its running program, else Kiln's own).
        #[arg(long)]
        bin: Option<PathBuf>,
    },
    /// Make a program of your own a service Kiln can run, from a small file that says how: shown
    /// first, and kept in Kiln's folder (ADR 0110).
    Define {
        /// The file, called after the service: nats.toml.
        #[arg(required_unless_present = "staged", conflicts_with = "staged")]
        file: Option<PathBuf>,
        /// The app's text instead of a file (`config.stage`).
        #[arg(long, hide = true, requires = "kind")]
        staged: Option<String>,
        /// With --staged: what the service is called.
        #[arg(long, hide = true, requires = "staged")]
        kind: Option<String>,
        /// With --confirmed: what the preview showed, as its question gave it.
        #[arg(long, hide = true)]
        shown: Option<String>,
        /// Do not ask for confirmation.
        #[arg(long, short)]
        yes: bool,
    },
    /// Show what Kiln keeps of a service of your own.
    Definition {
        /// Its name, e.g. nats.
        kind: String,
    },
    /// Forget a service of your own, once none of it is left.
    Undefine {
        /// Its name, e.g. nats.
        kind: String,
        /// Do not ask for confirmation.
        #[arg(long, short)]
        yes: bool,
    },
    /// Forget an attached server; nothing on it changes.
    Detach { name: String },
    /// Where new services keep their data and logs (default: Kiln's own folder). Existing
    /// ones stay where they are (ADR 0092 §5).
    DataFolder {
        /// A folder on this PC; Kiln makes `<folder>/<name>` for each new service.
        folder: Option<PathBuf>,
        /// Back to Kiln's own folder.
        #[arg(long, conflicts_with = "folder")]
        default: bool,
    },
    /// Update services to the patch Kiln pins: data stays, a database is snapshotted first,
    /// the previous version is kept for `kiln service rollback` (ADR 0090).
    Update {
        /// The instances (see `kiln service updates`).
        names: Vec<String>,
        /// Every service that has an update.
        #[arg(long)]
        all: bool,
        /// Do not ask for confirmation.
        #[arg(long, short)]
        yes: bool,
    },
    /// Put a service back on the version before its last update.
    Rollback {
        name: String,
        /// Do not ask for confirmation.
        #[arg(long, short)]
        yes: bool,
    },
    /// Download (checked against Kiln's pinned SHA-256), set up and start a service.
    Add {
        /// What to run, e.g. mailpit.
        kind: String,
        /// A pinned version, e.g. 1.31 (default: the newest Kiln has).
        #[arg(long)]
        version: Option<String>,
        /// Its name (default: <kind>-<major>, e.g. mailpit-1).
        #[arg(long)]
        name: Option<String>,
        /// A port by role, e.g. smtp=2525 (default: the usual one, or the next free one).
        #[arg(long = "port", value_name = "ROLE=PORT")]
        ports: Vec<String>,
        /// For reverb: the Laravel project it runs in (default: the current folder).
        #[arg(long)]
        project: Option<PathBuf>,
        /// The folder it is made in, as <folder>/<name>, for this one service (default: the
        /// one `kiln service data-folder` set, or Kiln's own).
        #[arg(long, conflicts_with = "project")]
        data_folder: Option<PathBuf>,
        /// Begin with a copy of data that was kept: a folder in `Kiln data (<date>)`, as
        /// `kiln uninstall --keep-data` made it, or one a removed service left (ADR 0111).
        #[arg(long, value_name = "FOLDER", conflicts_with = "project")]
        from_data: Option<PathBuf>,
        /// Add it without starting it (`kiln service start` runs it later).
        #[arg(long)]
        stopped: bool,
    },
    /// List the services, their ports and whether they run.
    List,
    /// Start services (all of them without names).
    Start { names: Vec<String> },
    /// Stop services (all of them without names). Their data stays.
    Stop { names: Vec<String> },
    /// Stop and start a service again.
    Restart { name: String },
    /// Move a service to other ports, e.g. `kiln service port mailpit-1 smtp=2525`. A
    /// running service restarts on them; its data stays.
    Port {
        name: String,
        /// New ports by role.
        #[arg(value_name = "ROLE=PORT", required = true)]
        ports: Vec<String>,
    },
    /// Show a service's recent output.
    Logs {
        name: String,
        /// How many lines.
        #[arg(long, default_value_t = 40)]
        lines: usize,
    },
    /// Stop a service and remove it. Its data is kept unless --delete-data is given.
    Remove {
        name: String,
        /// Also delete its data.
        #[arg(long)]
        delete_data: bool,
    },
}

#[derive(Debug, Subcommand)]
enum ServicesAction {
    /// In a project whose kiln.toml has [services]: find or add each one, start it and point
    /// the .env at it (showing the change first). Elsewhere: start every service.
    Up {
        /// The project folder (default: the current one).
        #[arg(long)]
        project: Option<PathBuf>,
        /// Do not ask before changing the .env.
        #[arg(long, short)]
        yes: bool,
    },
    /// Stop every service. Their data stays.
    Down,
    /// Start the services again that ran when Kiln was stopped (`kiln shutdown`), crashed or
    /// the PC was restarted. Starts none that you had stopped. Kiln's daemon runs this too.
    Resume,
}

#[derive(Debug, Clone, Subcommand)]
enum AppAction {
    /// Run a site's own app and keep it running: its command is shown first, and asked about
    /// again when it changes. `[app]` in the project's `kiln.toml` sets it.
    Start {
        /// The site, e.g. `shop` or `shop.test`.
        site: String,
        /// Come back once it is started, not once it answers.
        #[arg(long)]
        no_wait: bool,
        /// With --confirmed: what the preview showed, as its question gave it.
        #[arg(long, hide = true)]
        shown: Option<String>,
        #[arg(long, short)]
        yes: bool,
    },
    /// Stop a site's own app; its page says so until it is started again.
    Stop { site: String },
    /// Stop a site's own app and start it again, for code it doesn't pick up by itself.
    Restart {
        site: String,
        /// Come back once it is started, not once it answers.
        #[arg(long)]
        no_wait: bool,
        /// With --confirmed: what the preview showed, as its question gave it.
        #[arg(long, hide = true)]
        shown: Option<String>,
        #[arg(long, short)]
        yes: bool,
    },
    /// Start again the apps that should be running, after their supervisor stopped on its own.
    /// Kiln's daemon runs this; it starts nothing that was stopped, and nothing not agreed to.
    #[command(hide = true)]
    Resume,
    /// The last lines a site's own app printed.
    Logs {
        site: String,
        #[arg(long, default_value_t = 50)]
        lines: usize,
    },
    /// Start Kiln's app in the tray when you sign in; it starts the daemon too. Takes over
    /// Kiln's login item from `kiln daemon enable` (journaled, undoable).
    Enable {
        #[arg(long, short)]
        yes: bool,
    },
    /// Start nothing of Kiln's at sign-in (the app's item and the daemon's).
    Disable {
        #[arg(long, short)]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
enum McpAction {
    /// How far assistants may go: only read (the default); isolate: also make worktrees and
    /// databases of their own, run tests on a database no site uses, and change what they made;
    /// change: also what is yours. Without a level, shows it, and each tool.
    Access {
        #[arg(value_parser = ["read", "isolate", "change"])]
        level: Option<String>,
    },
    /// Let assistants start, stop and restart services and undo changes (`on`), as before there
    /// were levels; `off` lets them only read.
    AllowChanges {
        #[arg(value_parser = ["on", "off"])]
        state: String,
    },
}

#[derive(Debug, Subcommand)]
enum UpdatesAction {
    /// Ask GitHub once, now, for a newer Kiln.
    Check,
    /// The app's own read: like `check`, but only when `check-kiln` is on.
    #[command(hide = true)]
    Kiln,
    /// Install the newest Kiln over this one: downloaded, checked against Kiln's signature,
    /// then installed by its setup. Everything Kiln runs stops for it and starts again.
    Install {
        /// Do not ask for confirmation.
        #[arg(long, short)]
        yes: bool,
        /// Use the setup and signature in this folder instead of downloading them.
        #[arg(long, value_name = "FOLDER")]
        from: Option<std::path::PathBuf>,
    },
    /// Let Kiln ask GitHub for its newest release (`on`), or not (`off`, the default).
    CheckKiln {
        #[arg(value_parser = ["on", "off"])]
        state: String,
    },
}

#[derive(Debug, Subcommand)]
enum CacheAction {
    /// Remove the verified copies of downloads Kiln has already installed.
    Clear,
}

#[derive(Debug, Subcommand)]
enum DaemonAction {
    /// Start the daemon for this user (it runs until stopped or you log out).
    Start,
    /// Stop the daemon. The web server keeps running.
    Stop,
    /// Show whether the daemon runs and what it watches.
    Status,
    /// Start the daemon whenever you log in (and now). Undo with `disable` or `kiln undo`.
    Enable {
        /// Do not ask for confirmation.
        #[arg(long, short)]
        yes: bool,
    },
    /// Stop starting the daemon at login. A running daemon keeps running.
    Disable {
        /// Do not ask for confirmation.
        #[arg(long, short)]
        yes: bool,
    },
    /// Make one call to the daemon's API and print the JSON result.
    Call {
        /// The method, e.g. `web.status`.
        method: String,
        /// Its parameters as JSON.
        params: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
enum ComposerAction {
    /// Download and verify the current stable Composer.
    Install,
}

#[cfg(windows)]
#[derive(Debug, Subcommand)]
enum PathAction {
    /// Put this Kiln's folder on your user PATH (asks first; undoable).
    On {
        /// Do not ask for confirmation.
        #[arg(long, short)]
        yes: bool,
    },
    /// Take it off again. The shims' own entry stays.
    Off {
        /// Do not ask for confirmation.
        #[arg(long, short)]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
enum ShimsAction {
    /// Bring shims that are already installed up to this Kiln's version (its setup runs it).
    #[command(hide = true)]
    Refresh,
    /// Install the `php`, `composer`, `node`, `npm`, `npx` and `corepack` shims and put them
    /// first on your user PATH (asks first; undoable).
    Install {
        /// Do not ask for confirmation.
        #[arg(long, short)]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
enum PhpAction {
    /// List the PHP versions that can be installed (latest patch of each).
    Available,
    /// Download, verify and install a PHP version, e.g. 8.4 (or its exact latest patch).
    Install {
        version: String,
        /// Linux: use the PHP your distribution installed (php8.3 and php-fpm8.3) instead of
        /// downloading one.
        #[arg(long)]
        system: bool,
        /// Windows: don't add phpredis, which Kiln adds to a new PHP by default (ADR 0072).
        #[arg(long)]
        without_redis: bool,
    },
    /// List the PHP versions Kiln has installed.
    List,
    /// Delete an installed PHP version.
    Remove { version: String },
    /// Install the newest patch of each installed PHP version (or of one, e.g. 8.4) beside
    /// the current one, and switch to it live. The previous patch is kept for `rollback`.
    Update { version: Option<String> },
    /// Go back to the patch the last `kiln php update` replaced, and remove the newer one.
    Rollback { version: Option<String> },
    /// Choose the PHP version that serves sites (applied live if the server runs).
    Default { version: String },
    /// Set how many PHP workers serve sites per version (1–32, default 4; applied live).
    Workers { count: usize },
    /// The extensions of a PHP build: list them, or turn them on and off (undoable).
    Ext {
        #[command(subcommand)]
        action: ExtAction,
    },
    /// Xdebug on demand: a debug worker per PHP version that only requests asking for
    /// Xdebug reach (the `XDEBUG_SESSION` cookie or `?XDEBUG_SESSION_START=1`). Windows only.
    Xdebug {
        #[command(subcommand)]
        action: XdebugAction,
    },
}

#[derive(Debug, Subcommand)]
enum XdebugAction {
    /// Fetch the pinned Xdebug build (checked) and run the debug worker.
    On {
        /// The PHP build: 8.4 (its newest patch) or 8.4.26. Default: the default PHP.
        #[arg(long)]
        php: Option<String>,
    },
    /// Choose what the debug worker runs on a trigger: debug, profile, trace, or several,
    /// e.g. `debug,profile` (ADR 0088).
    Mode {
        /// debug, profile, trace: comma-separated or as separate words.
        #[arg(required = true)]
        modes: Vec<String>,
    },
    /// Where Xdebug is on, its modes, and the profile and trace files.
    Status,
    /// Delete the profile and trace files.
    Clear,
    /// Stop the debug worker.
    Off {
        /// The PHP build: 8.4 (its newest patch) or 8.4.26. Default: the default PHP.
        #[arg(long)]
        php: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
enum ExtAction {
    /// Add a PECL extension Kiln pins (redis), checked, and turn it on (ADR 0067).
    Add {
        name: String,
        /// The PHP build: 8.4 (its newest patch) or 8.4.26. Default: the default PHP.
        #[arg(long)]
        php: Option<String>,
    },
    /// Show which extensions are on, off or built in.
    List {
        /// The PHP build: 8.4 (its newest patch) or 8.4.26. Default: the default PHP.
        #[arg(long)]
        php: Option<String>,
    },
    /// Turn extensions on in the build's php.ini, e.g. `kiln php ext on xsl gmp`.
    On {
        #[arg(required = true)]
        names: Vec<String>,
        /// The PHP build: 8.4 (its newest patch) or 8.4.26. Default: the default PHP.
        #[arg(long)]
        php: Option<String>,
    },
    /// Turn extensions off in the build's php.ini.
    Off {
        #[arg(required = true)]
        names: Vec<String>,
        /// The PHP build: 8.4 (its newest patch) or 8.4.26. Default: the default PHP.
        #[arg(long)]
        php: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
enum NodeAction {
    /// List the newest release of each Node line, with its LTS name.
    Available,
    /// Download, check and install a Node version: 22, 22.11.0, lts, lts/jod or latest.
    Install { version: String },
    /// List the Node versions Kiln has installed.
    List,
    /// Delete an installed Node version (with its global packages).
    Remove { version: String },
    /// Choose the Node version used where no project asks for one: 22, lts, ….
    Default { version: String },
}

#[derive(Debug, clap::Args)]
struct LinkOptions {
    /// Site name (default: the folder's name), with or without `.test`.
    name: Option<String>,
    /// Folder to serve (default: the current folder).
    #[arg(long)]
    path: Option<PathBuf>,
    /// Serve it over HTTPS (same as `kiln secure` afterwards).
    #[arg(long)]
    secure: bool,
    /// The folder is a repository: link each app in it, as <app>.<name>.test, or only those in
    /// the folders given here (`--apps apps/web apps/api`). Shows them first.
    #[arg(long, value_name = "FOLDER", num_args = 0..)]
    apps: Option<Vec<PathBuf>>,
    /// Serve the folder's files as they are, though it is a repository of several apps.
    #[arg(long, conflicts_with = "apps")]
    files: bool,
    /// With --apps: do not ask.
    #[arg(long, short, requires = "apps")]
    yes: bool,
}

#[derive(Debug, Subcommand)]
enum WebAction {
    /// Download (or take from --archive) the pinned Caddy release, verify its SHA-512, install it.
    Install {
        /// Use this already downloaded release archive instead of downloading it.
        #[arg(long)]
        archive: Option<PathBuf>,
    },
    /// Start the web server in the background.
    Start {
        /// HTTP port, kept even if busy (remembered). Without it Kiln picks a free one:
        /// 80, else 8080, 8000, 8081, 8888.
        #[arg(long)]
        http_port: Option<u16>,
        /// HTTPS port, kept even if busy (remembered). Without it Kiln picks a free one:
        /// 443, else 8443, 4443, 9443. Only used when a site is secure.
        #[arg(long)]
        https_port: Option<u16>,
        /// Forget ports chosen with --http-port/--https-port and pick free ones again.
        #[arg(long, conflicts_with_all = ["http_port", "https_port"])]
        auto_ports: bool,
    },
    /// Stop the web server.
    Stop,
    /// Apply the current sites and settings to the running server without restarting it.
    Reload,
    /// Stop and start the web server (needed after changing ports).
    Restart,
    /// Show whether the web server is installed and running.
    Status,
    /// Print the Caddy config Kiln would run, without starting anything.
    Config,
}

#[derive(Debug, Subcommand)]
enum CaAction {
    /// Create the root CA (if there is none) and issue a fresh intermediate for the web server.
    Init {
        /// The development TLD, fixed by the root: test (the default), internal, example or
        /// invalid. Only when the root is created; changing it later needs a new root.
        #[arg(long)]
        tld: Option<String>,
    },
    /// Show the CA's certificates, fingerprints and expiry.
    Info,
    /// Trust the root CA for your account: the Windows certificate store (Windows asks you to
    /// confirm), or on Linux each browser's NSS database (Chrome, Firefox).
    Trust {
        /// Do not ask for confirmation in the terminal (Windows still shows its own dialog).
        #[arg(long, short)]
        yes: bool,
        /// Linux: also trust it machine-wide in the system store, for command-line tools
        /// (curl, PHP, Node, git). Asks for an administrator password.
        #[arg(long)]
        system: bool,
    },
    /// Issue a new intermediate certificate for the web server if fewer than 10 days are left
    /// (Kiln's daemon does this by itself). A running server restarts to use it.
    Renew {
        /// Renew now, however long the current one is still valid.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Debug, Subcommand)]
enum HostsAction {
    /// Make Kiln's block contain exactly these site names (replacing its previous content).
    Set {
        /// Site names, with or without the TLD (e.g. `blog` or `blog.test`).
        #[arg(required = true)]
        names: Vec<String>,
        /// The development TLD; defaults to Kiln's (`test` unless chosen at `kiln ca init`).
        #[arg(long)]
        tld: Option<String>,
        /// Do not ask for confirmation.
        #[arg(long, short)]
        yes: bool,
    },
    /// Make Kiln's block list exactly the linked and parked sites (and reload the server).
    Sync {
        /// Do not ask for confirmation.
        #[arg(long, short)]
        yes: bool,
    },
    /// Remove Kiln's block from the hosts file.
    Clear {
        /// The development TLD; defaults to Kiln's (`test` unless chosen at `kiln ca init`).
        #[arg(long)]
        tld: Option<String>,
        /// Do not ask for confirmation.
        #[arg(long, short)]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
enum StateAction {
    /// Where the state database is, its schema version and journal summary.
    Info {
        /// State directory to inspect instead of the per-user default.
        #[arg(long)]
        dir: Option<PathBuf>,
    },
}

fn state_info(dir: Option<PathBuf>) -> Result<(), String> {
    let dir = dir
        .or_else(kiln_state::default_state_dir)
        .ok_or("cannot determine the state directory (APPDATA/HOME not set)")?;
    let db = dir.join(kiln_state::DB_FILE);
    say!("State directory: {}", dir.display());
    if !db.is_file() {
        say!("No state database yet ({} does not exist).", db.display());
        if dir.join(kiln_state::LEGACY_JOURNAL_FILE).is_file() {
            say!("A legacy journal.jsonl is present; it will be imported on first use.");
        }
        return Ok(());
    }
    // Only looked at: it may be a copy somebody put aside.
    let store = kiln_state::StateStore::open_read_only(&db).map_err(|e| e.to_string())?;
    let format = store.schema_version().map_err(|e| e.to_string())?;
    say!("Database:        {}", db.display());
    say!(
        "Schema version:  {format} (this build: {})",
        kiln_state::SCHEMA_VERSION
    );
    if format < kiln_state::SCHEMA_VERSION {
        say!("The next command that uses it brings it up to date, and keeps a copy first.");
    }
    for copy in kiln_state::copies(&dir) {
        say!(
            "Copy from before: version {}, {}",
            copy.format,
            copy.path.display()
        );
    }
    let counts = store.counts_by_state().map_err(|e| e.to_string())?;
    let total: u64 = counts.iter().map(|(_, n)| n).sum();
    say!("Operations:      {total}");
    for (state, n) in counts {
        say!("  {state:?}: {n}");
    }
    Ok(())
}

#[derive(Debug, Subcommand)]
enum PlanTarget {
    /// Show what `kiln uninstall` would do (same as `kiln uninstall --dry-run`).
    Uninstall,
    /// Preview Kiln's managed block in the hosts file for the given site names.
    Hosts {
        /// Site names, with or without the TLD (e.g. `blog` or `blog.test`).
        names: Vec<String>,
        /// The development TLD; defaults to Kiln's (`test` unless chosen at `kiln ca init`).
        #[arg(long)]
        tld: Option<String>,
        /// Hosts file to read instead of the system one.
        #[arg(long)]
        file: Option<PathBuf>,
    },
}

pub(crate) fn system_hosts_path() -> PathBuf {
    if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        PathBuf::from(root).join("System32\\drivers\\etc\\hosts")
    } else {
        PathBuf::from("/etc/hosts")
    }
}

/// `--tld` as given (it must be one a user can choose), else Kiln's current TLD.
fn tld_arg(tld: Option<&str>) -> Result<Tld, String> {
    match tld {
        Some(tld) => Tld::new(tld).map_err(|e| e.to_string()),
        None => web::current_tld(),
    }
}

fn plan_hosts(names: &[String], tld: Option<&str>, file: Option<PathBuf>) -> Result<(), String> {
    let (_tld, entries) = apply::site_entries(names, tld_arg(tld)?)?;
    let path = file.unwrap_or_else(system_hosts_path);
    let current =
        std::fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let before = hosts::read_block(&current).map_err(|e| e.to_string())?;
    let updated = hosts::upsert_block(&current, &entries).map_err(|e| e.to_string())?;
    let after = hosts::read_block(&updated).map_err(|e| e.to_string())?;

    say!("Plan: update Kiln's block in {}", path.display());
    for (ip, name) in &before {
        if !after.contains(&(ip.clone(), name.clone())) {
            say!("  - {ip} {name}");
        }
    }
    for (ip, name) in &after {
        if !before.contains(&(ip.clone(), name.clone())) {
            say!("  + {ip} {name}");
        }
    }
    if before == after {
        say!("  (no changes)");
    }
    let other = hosts::remove_block(&current)
        .map_err(|e| e.to_string())?
        .len();
    say!("Lines outside Kiln's block stay unchanged ({other} bytes of other content).");
    say!("Nothing was written. Use `kiln hosts set` to apply.");
    Ok(())
}

/// Whether `command` may change Kiln's state or the machine, and so takes the change lock.
/// `uninstall` doesn't: it stops the daemon and deletes the folder the lock file is in.
fn changes_state(command: &Command) -> bool {
    !matches!(
        command,
        Command::Plan { .. }
            | Command::State { .. }
            | Command::Sites
            | Command::Which { .. }
            | Command::History { .. }
            | Command::Doctor { .. }
            | Command::Setup
            | Command::Settings
            | Command::Logs { .. }
            // A first build takes minutes: they take the lock themselves while they change
            // something (ADR 0102).
            | Command::App {
                action: AppAction::Start { .. }
                    | AppAction::Restart { .. }
                    | AppAction::Stop { .. }
                    | AppAction::Logs { .. },
            }
            | Command::Footprint
            // It serves for hours; each tool runs its own `kiln`, which locks as it needs.
            | Command::Mcp {
                action: None | Some(McpAction::Access { level: None }),
            }
            | Command::Requests { .. }
            | Command::Queries { .. }
            | Command::Completion { .. }
            | Command::Updates { action: None }
            | Command::Db {
                // None is the client: a session can last hours, and changes nothing of Kiln's.
                // Dumps and snapshots only read, and a big database takes minutes. The rest takes the lock, so that nothing stops the server
                // under a database being loaded (I-115).
                action: None
                    | Some(
                        DbAction::List { .. }
                            | DbAction::Snapshots { .. }
                            | DbAction::Dump { .. }
                            | DbAction::Snapshot { .. }
                            | DbAction::SnapshotDue
                    ),
                ..
            }
            | Command::Tinker { .. }
            // The app's own jobs, not Kiln's state.
            | Command::Queue { .. }
            // A big database takes many minutes. It changes nothing of Kiln's state, and has a
            // lock of its own for each database it makes (ADR 0097).
            | Command::Migrate {
                action: MigrateAction::Scan
                    | MigrateAction::Databases { .. }
                    | MigrateAction::Sites { plan: true, .. },
            }
            // A test run or queue:work lasts minutes or hours; it reads Kiln's state once and
            // changes nothing of Kiln's (ADR 0084).
            | Command::Run { .. }
            | Command::Test { .. }
            | Command::Code { .. }
            | Command::Editor { action: None }
            | Command::Config {
                action: ConfigAction::Show { .. } | ConfigAction::Backups { .. }
            }
            | Command::Domain {
                action: DomainAction::List { .. }
            }
            | Command::Git {
                // A worktree is minutes of checkout, copying and Composer: it takes the lock
                // itself for the moments it changes Kiln's state (ADR 0098).
                action: GitAction::Branches { .. } | GitAction::Worktree { .. }
            }
            | Command::Env {
                action: EnvAction::Show { .. }
            }
            | Command::Uninstall { .. }
            | Command::Shutdown
            | Command::Daemon {
                action: DaemonAction::Start
                    | DaemonAction::Stop
                    | DaemonAction::Status
                    | DaemonAction::Call { .. }
            }
            | Command::Ca {
                action: CaAction::Info
            }
            | Command::Php {
                action: PhpAction::Available
                    | PhpAction::List
                    | PhpAction::Ext {
                        action: ExtAction::List { .. }
                    }
                    | PhpAction::Xdebug {
                        action: XdebugAction::Status
                    }
            }
            | Command::Node {
                action: NodeAction::Available | NodeAction::List
            }
            | Command::Web {
                action: WebAction::Status | WebAction::Config
            }
            | Command::Service {
                action: ServiceAction::List
                    | ServiceAction::Catalog
                    | ServiceAction::Logs { .. }
                    | ServiceAction::Updates
            }
    )
}

/// Exit code when the output's reader went away (128 + SIGPIPE, as for Unix tools).
const CLOSED_OUTPUT: i32 = 141;

/// Ends quietly when the program reading kiln's output has stopped (`kiln … | head`), as
/// Unix tools do, instead of panicking at the next `println!` (I-63). Other panics are
/// reported as before.
fn quiet_on_closed_output() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = info
            .payload()
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| info.payload().downcast_ref::<&str>().copied())
            .unwrap_or_default();
        // Unix: EPIPE "Broken pipe" (32). Windows: "The pipe is being closed" (232).
        if message.starts_with("failed printing to std")
            && (message.contains("os error 32)") || message.contains("os error 232)"))
        {
            std::process::exit(CLOSED_OUTPUT);
        }
        default(info);
    }));
}

/// How much stack Kiln's work gets. The command dispatch is one large function: in a debug
/// build each of its arms keeps its own stack slots, which outgrew Windows' 1 MB main-thread
/// stack (I-103). A thread of its own, with room to spare, runs it.
const STACK: usize = 16 * 1024 * 1024;

fn main() -> ExitCode {
    std::thread::Builder::new()
        .name("kiln".into())
        .stack_size(STACK)
        .spawn(kiln_main)
        .and_then(|worker| {
            worker
                .join()
                .map_err(|_| std::io::Error::other("Kiln stopped unexpectedly"))
        })
        .unwrap_or_else(|e| {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        })
}

fn kiln_main() -> ExitCode {
    quiet_on_closed_output();
    // Before anything else: a command that began before Kiln was stopped starts nothing after it.
    if let Some(state) = kiln_state::default_state_dir() {
        kiln_sys::stopping::watch(&state);
    }
    own_service::look();
    let cli = Cli::parse();
    out::start(cli.json, cli.confirmed);
    if cli.confirmed && !cli.json {
        return out::finish(Err(
            "--confirmed goes with --json; on a terminal, use the command's --yes".into(),
        ));
    }
    if let Err(e) = state_format::before(&cli.command) {
        return out::finish(Err(e));
    }
    if let Command::Doctor { site } = &cli.command {
        // A failed check is still a successful read: the final line says so, the exit code
        // is 1 as before (ADR 0053 §1).
        let healthy = match site {
            None => doctor::run(),
            Some(site) => match site_doctor::run(site) {
                Ok(healthy) => healthy,
                Err(e) => return out::finish(Err(e)),
            },
        };
        let code = out::finish(Ok(()));
        return if healthy { code } else { ExitCode::FAILURE };
    }
    if cli.json && is_interactive(&cli.command) {
        return out::finish(Err(
            "this command talks to the terminal, so it doesn't run with --json".into(),
        ));
    }
    // One change at a time, whether from another `kiln` or from the daemon (ADR 0026 §1).
    let result = if changes_state(&cli.command) {
        lock::with_lock(|| run(cli.command))
    } else {
        run(cli.command)
    };
    out::finish(result)
}

/// Commands that hand the terminal to another program: a database client.
fn is_interactive(command: &Command) -> bool {
    matches!(
        command,
        Command::Db {
            action: None,
            name: Some(_),
            ..
        }
    )
}

fn run_ca(action: CaAction) -> Result<(), String> {
    match action {
        CaAction::Init { tld } => apply::ca_init(tld.as_deref()),
        CaAction::Info => apply::ca_info(),
        CaAction::Trust { yes, system } => apply::ca_trust(yes, system),
        CaAction::Renew { force } => web::ca_renew(force),
    }
}

fn run_php(action: PhpAction) -> Result<(), String> {
    match action {
        PhpAction::Available => php::available(),
        PhpAction::Install {
            version,
            system,
            without_redis,
        } => php::install(&version, system, !without_redis),
        PhpAction::List => php::list(),
        PhpAction::Remove { version } => php::remove(&version),
        PhpAction::Update { version } => php::update(version.as_deref()),
        PhpAction::Rollback { version } => php::rollback(version.as_deref()),
        PhpAction::Default { version } => php::set_default(&version),
        PhpAction::Workers { count } => php::set_workers(count),
        PhpAction::Xdebug { action } => match action {
            XdebugAction::On { php } => xdebug::on(php.as_deref()),
            XdebugAction::Off { php } => xdebug::off(php.as_deref()),
            XdebugAction::Mode { modes } => xdebug::set_modes(&modes.join(",")),
            XdebugAction::Status => xdebug::status(),
            XdebugAction::Clear => xdebug::clear(),
        },
        PhpAction::Ext { action } => match action {
            ExtAction::List { php } => ext::list(php.as_deref()),
            ExtAction::On { names, php } => ext::toggle(&names, php.as_deref(), true),
            ExtAction::Off { names, php } => ext::toggle(&names, php.as_deref(), false),
            ExtAction::Add { name, php } => pecl::add(&name, php.as_deref()),
        },
    }
}

fn run_db(
    action: Option<DbAction>,
    name: Option<String>,
    database: Option<&str>,
) -> Result<(), String> {
    match (action, name) {
        (
            Some(DbAction::Dump {
                name,
                database,
                output,
            }),
            _,
        ) => dump::dump(&name, database.as_deref(), output),
        (
            Some(DbAction::Restore {
                name,
                file,
                database,
                yes,
            }),
            _,
        ) => dump::restore(&name, &file, database.as_deref(), yes),
        (Some(DbAction::List { name }), _) => dump::list(&name),
        (Some(DbAction::Snapshot { name, database }), _) => snapshot::snapshot(&name, &database),
        (Some(DbAction::Snapshots { name }), _) => snapshot::list(&name),
        (Some(DbAction::Rollback { name, snapshot }), _) => snapshot::rollback(&name, &snapshot),
        (Some(DbAction::Keep { name, snapshot }), _) => snapshot::keep(&name, &snapshot),
        (Some(DbAction::Accept { name, database }), _) => {
            loading::accept(&name, database.as_deref())
        }
        (Some(DbAction::SnapshotDue), _) => snapshot::due(),
        (Some(DbAction::SnapshotSettings { auto, daily, keep }), _) => {
            snapshot::settings(auto.as_deref(), daily.as_deref(), keep)
        }
        (Some(DbAction::Create { name, database }), _) => dump::create(&name, &database),
        (Some(DbAction::Drop { name, database }), _) => dump::drop(&name, &database),
        (None, Some(name)) => service::db(&name, database),
        (None, None) => {
            Err("give an instance, e.g. `kiln db mysql-8.4` (see `kiln service list`)".into())
        }
    }
}

fn run_services(action: ServicesAction) -> Result<(), String> {
    match action {
        ServicesAction::Up { project, yes } => services_up::up(project, yes),
        ServicesAction::Down => service::stop(&[]),
        ServicesAction::Resume => service::resume(),
    }
}

fn run_env(action: EnvAction) -> Result<(), String> {
    match action {
        EnvAction::Use {
            name,
            project,
            database,
            cache,
            session,
            queue,
            yes,
        } => env::use_instance(&name, project, database, cache, session, queue, yes).map(|_| ()),
        EnvAction::Show { project, reveal } => env::show(project, reveal),
    }
}

fn run_tool(action: ToolAction) -> Result<(), String> {
    match action {
        ToolAction::Add { name } => tool::add(&name),
        ToolAction::Remove { name } => tool::remove(&name),
    }
}

fn run_service(action: ServiceAction) -> Result<(), String> {
    match action {
        ServiceAction::Add {
            kind,
            version,
            name,
            ports,
            project,
            data_folder,
            from_data,
            stopped,
        } => service::add_with(
            &kind,
            version.as_deref(),
            name.as_deref(),
            &ports,
            project,
            data_folder.as_deref(),
            &service::Begin {
                start: !stopped,
                from_data: from_data.as_deref(),
            },
        )
        .map(|_| ()),
        ServiceAction::List => service::list(),
        ServiceAction::Catalog => {
            service::catalog();
            Ok(())
        }
        ServiceAction::Start { names } => service::start(&names),
        ServiceAction::Stop { names } => service::stop(&names),
        ServiceAction::Restart { name } => service::restart(&name),
        ServiceAction::Updates => service_update::list(),
        ServiceAction::Attach {
            kind,
            port,
            name,
            user,
            password,
            password_staged,
            bin,
        } => external::attach_with(
            &kind,
            port,
            name.as_deref(),
            user.as_deref(),
            password,
            password_staged.as_deref(),
            bin,
        ),
        ServiceAction::Detach { name } => external::detach(&name),
        ServiceAction::Define {
            file,
            staged,
            kind,
            shown,
            yes,
        } => own_service::define(
            match (&file, &staged, &kind) {
                (_, Some(token), Some(kind)) => own_service::From::Staged { token, kind },
                (Some(file), ..) => own_service::From::File(file),
                _ => return Err("name the file, such as nats.toml".into()),
            },
            yes,
            shown.as_deref(),
        ),
        ServiceAction::Definition { kind } => own_service::show(&kind),
        ServiceAction::Undefine { kind, yes } => own_service::undefine(&kind, yes),
        ServiceAction::DataFolder { folder, default } => {
            service::set_data_folder(folder.as_deref(), default)
        }
        ServiceAction::Update { names, all, yes } => service_update::update(&names, all, yes),
        ServiceAction::Rollback { name, yes } => service_update::rollback(&name, yes),
        ServiceAction::Port { name, ports } => service::port(&name, &ports),
        ServiceAction::Logs { name, lines } => service::logs(&name, lines),
        ServiceAction::Remove { name, delete_data } => service::remove(&name, delete_data),
    }
}

fn run_link(options: LinkOptions) -> Result<(), String> {
    let LinkOptions {
        name,
        path,
        secure,
        apps,
        files,
        yes,
    } = options;
    let Some(only) = apps else {
        return if files {
            web::link_files(name, path, secure)
        } else {
            web::link(name, path, secure)
        };
    };
    link_apps::link(&link_apps::Options {
        name,
        path,
        only,
        secure,
        yes,
    })
}

fn run(command: Command) -> Result<(), String> {
    match command {
        Command::Doctor { .. } => unreachable!("handled in main"),
        Command::Setup => doctor::setup(),
        Command::Settings => web::settings(),
        Command::Footprint => footprint::footprint(),
        Command::Mcp { action } => run_mcp(action),
        Command::Requests { site } => requests::requests(site.as_deref()),
        Command::Dns { state, yes } => web::dns(&state, yes),
        Command::Updates { action } => run_updates(action),
        // `clear` is its only action.
        Command::Cache { .. } => footprint::clear_cache(),
        Command::Logs { source, lines } => logs::logs(source.as_deref(), lines),
        Command::Plan {
            target: PlanTarget::Hosts { names, tld, file },
        } => plan_hosts(&names, tld.as_deref(), file),
        Command::Plan {
            target: PlanTarget::Uninstall,
        } => uninstall::uninstall(uninstall::Options {
            dry_run: true,
            ..uninstall::Options::default()
        }),
        Command::History { all } => history::history(all),
        Command::Shutdown => shutdown::shutdown(),
        Command::Uninstall { options } => uninstall::uninstall(options),
        Command::Service { action } => run_service(action),
        Command::Db {
            action,
            name,
            database,
        } => run_db(action, name, database.as_deref()),
        Command::Env { action } => run_env(action),
        Command::Tool { action } => run_tool(action),
        Command::Services { action } => run_services(action),
        Command::State {
            action: StateAction::Info { dir },
        } => state_info(dir),
        Command::Hosts {
            action: HostsAction::Set { names, tld, yes },
        } => tld_arg(tld.as_deref())
            .and_then(|tld| apply::site_entries(&names, tld))
            .and_then(|(tld, entries)| apply::hosts_set(tld, entries, yes)),
        Command::Hosts {
            action: HostsAction::Clear { tld, yes },
        } => tld_arg(tld.as_deref()).and_then(|tld| apply::hosts_set(tld, Vec::new(), yes)),
        Command::Ca { action } => run_ca(action),
        Command::Hosts {
            action: HostsAction::Sync { yes },
        } => web::hosts_sync(yes),
        Command::Link { options } => run_link(options),
        Command::Unlink { name } => web::unlink(&name),
        Command::Proxy {
            name,
            target,
            secure,
        } => proxy::proxy(&name, &target, secure),
        Command::Unproxy { name } => proxy::unproxy(&name),
        Command::Park { path } => web::park(path),
        Command::Unpark { path } => web::unpark(path),
        Command::Secure { name } => web::set_secure(&name, true),
        Command::Unsecure { name } => web::set_secure(&name, false),
        Command::Sites => web::sites(),
        Command::Isolate { version, site } => php::isolate(&version, site),
        Command::Unisolate { site } => php::unisolate(site),
        Command::Which { path } => php::which(path),
        Command::Composer {
            action: ComposerAction::Install,
        } => php::composer_install(),
        #[cfg(windows)]
        Command::Path { action } => match action {
            PathAction::On { yes } => apply::path_on(yes),
            PathAction::Off { yes } => apply::path_off(yes),
        },
        Command::Shims { action } => run_shims(&action),
        Command::Php { action } => run_php(action),
        Command::Node { action } => run_node(action),
        Command::Web { action } => run_web(action),
        Command::New {
            name,
            template,
            path,
            php,
            secure,
            db,
        } => new::new(
            &name,
            &template,
            path,
            php.as_deref(),
            secure,
            db.as_deref(),
        ),
        Command::Import {
            from: ImportFrom::Herd { path, force },
        } => project::import_herd(path, force),
        Command::Migrate { action } => run_migrate(action),
        Command::App { action } => run_app(action),
        Command::Daemon { action } => run_daemon(action),
        Command::Undo { id, force, yes } => apply::undo(id, force, yes),
        // What works on one site or its project (`is_site_tool`).
        command => run_site_tools(command),
    }
}

fn run_record(action: &RecordAction) -> Result<(), String> {
    match action {
        RecordAction::On { site } => queries::record(site, true),
        RecordAction::Off { site } => queries::record(site, false),
        RecordAction::Clear { site } => queries::clear(site),
    }
}

fn run_migrate(action: MigrateAction) -> Result<(), String> {
    match action {
        MigrateAction::Scan => migrate::scan(),
        MigrateAction::Databases {
            from,
            to,
            names,
            rename,
            keep_dumps,
            yes,
        } => migrate::databases(&from, &to, &names, &rename, keep_dumps, yes),
        MigrateAction::Sites {
            what,
            plan,
            install_php,
            undo,
            yes,
        } => migrate_sites::run(&migrate_sites::Options {
            what,
            plan,
            install_php,
            undo,
            yes,
        }),
    }
}

/// `kiln completion <shell>`: the script, as it is, for the shell to read.
fn completion(shell: clap_complete::Shell) {
    let mut script = Vec::new();
    clap_complete::generate(
        shell,
        &mut <Cli as clap::CommandFactory>::command(),
        "kiln",
        &mut script,
    );
    let script = String::from_utf8_lossy(&script);
    if out::json() {
        out::data(serde_json::json!({"shell": shell.to_string(), "script": script}));
    } else {
        print!("{script}");
    }
}

fn run_node(action: NodeAction) -> Result<(), String> {
    match action {
        NodeAction::Available => node::available(),
        NodeAction::Install { version } => node::install(&version),
        NodeAction::List => node::list(),
        NodeAction::Remove { version } => node::remove(&version),
        NodeAction::Default { version } => node::set_default(&version),
    }
}

/// A site's tools: its group, Git, sharing, Tinker.
/// The commands `run_site_tools` dispatches: what works on one site or its project.
fn is_site_tool(command: &Command) -> bool {
    matches!(
        command,
        Command::Queries { .. }
            | Command::Record { .. }
            | Command::Completion { .. }
            | Command::Group { .. }
            | Command::Git { .. }
            | Command::Share { .. }
            | Command::Tinker { .. }
            | Command::Queue { .. }
            | Command::Init { .. }
            | Command::Domain { .. }
            | Command::Run { .. }
            | Command::Test { .. }
            | Command::Code { .. }
            | Command::Editor { .. }
            | Command::Config { .. }
    )
}

fn run_site_tools(command: Command) -> Result<(), String> {
    debug_assert!(is_site_tool(&command), "{command:?} isn't a site tool");
    match command {
        Command::Queries { site, request } => queries::queries(&site, request.as_deref()),
        Command::Record { action } => run_record(&action),
        Command::Completion { shell } => {
            completion(shell);
            Ok(())
        }
        Command::Group { site, group } => groups::set(&site, group.as_deref()),
        Command::Git { action } => run_git(action),
        Command::Share { site, stop, lan } => share::run(&site, stop, lan),
        Command::Tinker { site, code } => tinker::run(&site, &code),
        Command::Queue { action } => match action {
            QueueAction::Show { site, id } => queue::show(&site, id.as_deref()),
            QueueAction::Retry { site, id } => queue::retry(&site, &id),
            QueueAction::Forget { site, id, yes } => queue::forget(&site, &id, yes),
        },
        Command::Init {
            path,
            db,
            php,
            secure,
            seed,
            no_build,
            yes,
        } => init::init(&init::Options {
            dir: path,
            db,
            php,
            secure,
            seed,
            no_build,
            yes,
        }),
        Command::Run {
            site, list: true, ..
        } => run::list(&site),
        Command::Run { site, command, .. } => run::run(&site, &command),
        Command::Test { site, filter } => run::test(&site, filter.as_deref()),
        Command::Config { action } => match action {
            ConfigAction::Show { target } => config::show(&target),
            ConfigAction::Save {
                target,
                from,
                staged,
                yes,
            } => config::save(&target, from.as_deref(), staged.as_deref(), yes),
            ConfigAction::Backups { target } => config::list_backups(&target),
            ConfigAction::Restore {
                target,
                backup,
                yes,
            } => config::restore(&target, &backup, yes),
        },
        Command::Code { site, goto } => editor::code(site.as_deref(), goto.as_deref()),
        Command::Editor { action: None } => editor::show(),
        Command::Editor {
            action: Some(EditorAction::Use { id }),
        } => editor::choose(&id),
        Command::Domain { action } => match action {
            DomainAction::Add { site, names } => domain::add(&site, &names),
            DomainAction::Remove { site, names } => domain::remove(&site, &names),
            DomainAction::List { site } => domain::list(site.as_deref()),
        },
        _ => unreachable!("run passes only a site's tools here"),
    }
}

fn run_git(action: GitAction) -> Result<(), String> {
    match action {
        GitAction::Branches { site } => git::branches(&site),
        GitAction::Switch { site, branch } => git::switch(&site, &branch),
        GitAction::Trust { site } => git::trust(&site),
        GitAction::Worktree {
            action:
                WorktreeAction::Add {
                    site,
                    branch,
                    new,
                    db,
                    no_install,
                },
        } => worktree::add(&worktree::Add {
            site: &site,
            branch: &branch,
            new,
            database: worktree_db::Choice::parse(&db),
            install: !no_install,
        }),
        GitAction::Worktree {
            action:
                WorktreeAction::Remove {
                    site,
                    branch,
                    delete_database,
                },
        } => worktree::remove(&site, &branch, delete_database),
    }
}

fn run_shims(action: &ShimsAction) -> Result<(), String> {
    match action {
        ShimsAction::Install { yes } => apply::shims_install(*yes),
        ShimsAction::Refresh => apply::shims_refresh(),
    }
}

fn run_updates(action: Option<UpdatesAction>) -> Result<(), String> {
    match action {
        None => updates::updates(),
        Some(UpdatesAction::Check) => updates::kiln(true),
        Some(UpdatesAction::Kiln) => updates::kiln(false),
        Some(UpdatesAction::Install { yes, from }) => self_update::install(from.as_deref(), yes),
        Some(UpdatesAction::CheckKiln { state }) => updates::set_check_kiln(state == "on"),
    }
}

fn run_mcp(action: Option<McpAction>) -> Result<(), String> {
    match action {
        None => mcp::serve(),
        Some(McpAction::Access { level }) => mcp::access(level.as_deref()),
        Some(McpAction::AllowChanges { state }) => mcp::set_allow_changes(state == "on"),
    }
}

fn run_web(action: WebAction) -> Result<(), String> {
    match action {
        WebAction::Install { archive } => web::install(archive),
        WebAction::Start {
            http_port,
            https_port,
            auto_ports,
        } => web::start(http_port, https_port, auto_ports),
        WebAction::Stop => web::stop(),
        WebAction::Reload => web::reload(),
        WebAction::Restart => web::restart(),
        WebAction::Status => web::status(),
        WebAction::Config => web::print_config(),
    }
}

fn run_app(action: AppAction) -> Result<(), String> {
    match action {
        AppAction::Enable { yes } => app::enable(yes),
        AppAction::Disable { yes } => app::disable(yes),
        AppAction::Start {
            site,
            no_wait,
            shown,
            yes,
        } => site_app::start(&site, yes, false, no_wait, shown.as_deref()),
        AppAction::Restart {
            site,
            no_wait,
            shown,
            yes,
        } => site_app::start(&site, yes, true, no_wait, shown.as_deref()),
        AppAction::Resume => site_app::resume(),
        AppAction::Stop { site } => site_app::stop(&site),
        AppAction::Logs { site, lines } => site_app::logs(&site, lines),
    }
}

fn run_daemon(action: DaemonAction) -> Result<(), String> {
    match action {
        DaemonAction::Start => daemon::start(),
        DaemonAction::Stop => daemon::stop(),
        DaemonAction::Status => daemon::status(),
        DaemonAction::Enable { yes } => daemon::enable(yes),
        DaemonAction::Disable { yes } => daemon::disable(yes),
        DaemonAction::Call { method, params } => daemon::call(&method, params.as_deref()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_words(args: &[&str]) -> (bool, bool, Vec<String>) {
        let cli = Cli::try_parse_from(std::iter::once("kiln").chain(args.iter().copied()))
            .unwrap_or_else(|e| panic!("{args:?}: {e}"));
        match cli.command {
            Command::Run { list, command, .. } => (cli.json, list, command),
            other => panic!("{args:?} parsed as {other:?}"),
        }
    }

    /// Loading, rolling back and dropping hold the lock, so nothing stops the server under them
    /// (I-115); reading, and a client left open for hours, don't.
    /// Every shell's script is made, and knows a command and an option.
    #[test]
    fn completion_scripts_know_kilns_commands() {
        use clap::ValueEnum as _;
        for shell in clap_complete::Shell::value_variants() {
            let mut script = Vec::new();
            clap_complete::generate(
                *shell,
                &mut <Cli as clap::CommandFactory>::command(),
                "kiln",
                &mut script,
            );
            let script = String::from_utf8(script).unwrap();
            for word in ["worktree", "keep-dumps", "isolate"] {
                assert!(script.contains(word), "{shell}: {word}");
            }
        }
    }

    #[test]
    fn a_database_being_changed_holds_the_change_lock() {
        let locks = |args: &[&str]| {
            changes_state(
                &Cli::try_parse_from(std::iter::once("kiln").chain(args.iter().copied()))
                    .unwrap()
                    .command,
            )
        };
        for args in [
            &["db", "restore", "mysql-9.7", "a.sql", "shop"][..],
            &["db", "rollback", "mysql-9.7", "x.sql"],
            &["db", "drop", "mysql-9.7", "shop"],
            &["db", "create", "mysql-9.7", "shop"],
            &["db", "keep", "mysql-9.7", "x.sql"],
        ] {
            assert!(locks(args), "{args:?}");
        }
        for args in [
            &["db", "mysql-9.7", "shop"][..],
            &["db", "list", "mysql-9.7"],
            &["db", "snapshots", "mysql-9.7"],
            &["db", "dump", "mysql-9.7"],
            &["db", "snapshot", "mysql-9.7", "shop"],
            &["db", "snapshot-due"],
            // Minutes of Composer must not stop every other change (ADR 0098).
            &[
                "git", "worktree", "add", "shop", "x", "--new", "--db", "copy",
            ],
            &["git", "worktree", "remove", "shop", "x"],
        ] {
            assert!(!locks(args), "{args:?}");
        }
    }

    /// A site's command keeps its own options, even ones Kiln has too (ADR 0084).
    #[test]
    fn kiln_run_hands_every_word_after_the_command_to_it() {
        assert_eq!(
            run_words(&["run", "shop", "pint", "--test"]).2,
            ["pint", "--test"]
        );
        assert_eq!(run_words(&["run", "shop", "php", "-v"]).2, ["php", "-v"]);
        let (json, list, words) = run_words(&["run", "shop", "--list"]);
        assert!(!json && list && words.is_empty());
        let (json, _, words) =
            run_words(&["--json", "run", "shop", "artisan", "route:list", "--json"]);
        assert!(json);
        assert_eq!(words, ["artisan", "route:list", "--json"]);
    }
}
