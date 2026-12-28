//! `kiln mcp` ([ADR 0066], [ADR 0100]): a Model Context Protocol server over standard input and
//! output, so that an AI assistant can read Kiln's sites, services, logs and history and, as far
//! as the user allows, make worktrees and databases of its own, or change what is there.
//!
//! Each tool runs the same `kiln` command the user would. What it may do is asked at every call,
//! and every call that could change something is written to a log of its own ([`crate::mcp_log`]).
//!
//! [ADR 0066]: ../../../docs/adr/0066-mcp-server.md
//! [ADR 0100]: ../../../docs/adr/0100-what-assistants-may-do.md

use std::fmt::Write as _;
use std::io::{BufRead, Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// `on` when services may be started and stopped and changes undone ([ADR 0066]); off (unset)
/// by default.
///
/// [ADR 0066]: ../../../docs/adr/0066-mcp-server.md
const ALLOW_CHANGES_KEY: &str = "mcp.allow_changes";
/// How far assistants may go; only reading (unset) by default.
const ACCESS_KEY: &str = "mcp.access";

/// The protocol version answered when the client asks for one Kiln doesn't know.
const PROTOCOL: &str = "2025-06-18";

/// How far assistants may go, each including the one before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Access {
    Read,
    /// Make worktrees and databases of their own, run tests, and change what they made.
    Isolate,
    /// Change what is the user's.
    Change,
}

impl Access {
    /// Anything unknown is only reading.
    pub fn parse(word: &str) -> Self {
        match word {
            "isolate" => Self::Isolate,
            "change" => Self::Change,
            _ => Self::Read,
        }
    }

    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Isolate => "isolate",
            Self::Change => "change",
        }
    }
}

/// What the user allowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Allowed {
    pub access: Access,
    /// `kiln mcp allow-changes on`: the tools it always meant, and no others.
    pub services: bool,
}

/// What a tool needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Needs {
    Access(Access),
    /// `allow-changes on`, or everything.
    Services,
}

impl Needs {
    fn word(self) -> &'static str {
        match self {
            Self::Access(a) => a.word(),
            Self::Services => "change",
        }
    }

    /// How the user allows it.
    fn how(self) -> String {
        match self {
            Self::Access(a) => format!("`kiln mcp access {}`", a.word()),
            Self::Services => {
                "`kiln mcp allow-changes on`, or `kiln mcp access change` for everything".to_owned()
            }
        }
    }
}

impl Allowed {
    /// As the user has it now; only reading when that can't be read.
    pub fn now() -> Self {
        // On standard error: standard output is the protocol's.
        let store = crate::web::open_store()
            .inspect_err(|e| {
                eprintln!("Only reading is allowed, as Kiln can't read its settings: {e}");
            })
            .ok();
        let setting = |key: &str| store.as_ref().and_then(|s| s.setting(key).ok().flatten());
        Self {
            access: Access::parse(&setting(ACCESS_KEY).unwrap_or_default()),
            services: setting(ALLOW_CHANGES_KEY).is_some_and(|v| v == "on"),
        }
    }

    fn permits(self, needs: Needs) -> bool {
        match needs {
            Needs::Access(a) => self.access >= a,
            Needs::Services => self.services || self.access == Access::Change,
        }
    }

    /// In words, for the assistant and the terminal.
    fn words(self) -> String {
        let mut text = match self.access {
            Access::Read => "Assistants can only read".to_owned(),
            Access::Isolate => "Assistants can read, make worktrees and databases of their own, run tests on a database no site uses, and change or remove what they made".to_owned(),
            Access::Change => "Assistants can read, and change what is yours: roll databases back, share a site's database with a worktree, remove your worktrees, start and stop services, undo changes".to_owned(),
        };
        if self.services && self.access != Access::Change {
            text.push_str(", and also start, stop and restart services and undo changes");
        }
        text
    }
}

const READ: Needs = Needs::Access(Access::Read);
const ISOLATE: Needs = Needs::Access(Access::Isolate);
const CHANGE: Needs = Needs::Access(Access::Change);

struct Tool {
    name: &'static str,
    /// The least it needs. Some arguments need more: see [`needs_for`].
    needs: Needs,
    what: &'static str,
    properties: Value,
    required: &'static [&'static str],
}

fn text_of(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

/// Every tool, whatever is allowed.
#[allow(clippy::too_many_lines)] // a table
fn all_tools() -> Vec<Tool> {
    let site = || text_of("The project's site, e.g. shop.test");
    let branch = || text_of("The worktree's branch, e.g. feature/checkout");
    let service = || text_of("A database service, as kiln_services lists it, e.g. mysql-9.7");
    let instance = || json!({ "name": text_of("A service instance, as kiln_services lists it") });
    let tool = |name, needs, what, properties, required| Tool {
        name,
        needs,
        what,
        properties,
        required,
    };
    vec![
        tool(
            "kiln_sites",
            READ,
            "Kiln's sites: address, PHP and Node versions, HTTPS, project folder and framework. A site with `app` serves itself (Go, Rust, Python, Node): its command, port and state are there, and its output is the log service:<instance>.",
            json!({}),
            &[],
        ),
        tool(
            "kiln_services",
            READ,
            "Kiln's service instances (databases, Redis, Mailpit…): ports, whether they run, and which sites use them.",
            json!({}),
            &[],
        ),
        tool(
            "kiln_logs",
            READ,
            "Without `source`: every log Kiln knows of (its daemon, the web server, PHP errors, each service, each Laravel site). With `source` (an id from that list): its last lines.",
            json!({
                "source": text_of("A log's id, e.g. web, php, service:mysql-8.4, site:shop.test"),
                "lines": { "type": "integer", "description": "How many lines (default 100)" },
            }),
            &[],
        ),
        tool(
            "kiln_requests",
            READ,
            "How fast each site answers, from the web server's access log: requests, failures, median, slowest 5%, slowest requests.",
            json!({ "site": text_of("One site, e.g. shop.test") }),
            &[],
        ),
        tool(
            "kiln_queries",
            READ,
            "The database queries of each recorded request to a Laravel site: how many, how long, where in the code they came from, which repeat (N+1), calls to other servers, jobs. Without a request, the newest requests with their ids. The user turns recording on with `kiln record on <site>` or on the site's page.",
            json!({ "site": text_of("The site, e.g. shop.test"), "request": text_of("One request's id from the list, for its queries in full") }),
            &["site"],
        ),
        tool(
            "kiln_history",
            READ,
            "What Kiln changed on this PC, newest first, with each operation's id.",
            json!({}),
            &[],
        ),
        tool(
            "kiln_doctor",
            READ,
            "Kiln's health checks: ports, the web server, PHP, sites, the hosts file, services; each problem with its fix.",
            json!({}),
            &[],
        ),
        tool(
            "kiln_worktrees",
            READ,
            "A project's branches and worktrees: each worktree's folder, site and own database, and whether a new one could have a database of its own.",
            json!({ "site": site() }),
            &["site"],
        ),
        tool(
            "kiln_databases",
            READ,
            "The databases on a service, their size, and the sites that use each.",
            json!({ "service": service() }),
            &["service"],
        ),
        tool(
            "kiln_snapshots",
            READ,
            "The snapshots of a service's databases, newest first.",
            json!({ "service": service() }),
            &["service"],
        ),
        tool(
            "kiln_worktree_add",
            ISOLATE,
            "Make a worktree to work in without touching the user's own checkout: a folder beside the project, on its own branch, served at its own address, with the project's settings, its packages installed and a database of its own. Takes minutes: it runs the project's Composer and npm scripts. The answer has its folder and address. If anything fails, nothing of it is left.",
            json!({
                "site": site(),
                "branch": branch(),
                "new": { "type": "boolean", "description": "Make the branch, from the one the site is on (default true)" },
                "database": { "type": "string", "enum": ["empty", "copy", "shared"], "description": "empty (default): its own, migrated. copy: its own, with the site's data. shared: the site's own database, which the worktree then changes; that needs `change`" },
                "install": { "type": "boolean", "description": "Install its packages and run its migrations (default true)" },
            }),
            &["site", "branch"],
        ),
        tool(
            "kiln_worktree_remove",
            ISOLATE,
            "Remove a worktree and stop serving it. Refused when it has uncommitted changes. Its branch stays, and so does its database unless `delete_database`, which keeps a snapshot. One an assistant didn't make needs `change`.",
            json!({
                "site": site(),
                "branch": branch(),
                "delete_database": { "type": "boolean", "description": "Delete the database Kiln made for it too (default false)" },
            }),
            &["site", "branch"],
        ),
        tool(
            "kiln_database_create",
            ISOLATE,
            "Make a new, empty database on a service. Refused when there is one of that name.",
            json!({ "service": service(), "database": text_of("Its name: letters, digits, _ and -") }),
            &["service", "database"],
        ),
        tool(
            "kiln_database_snapshot",
            ISOLATE,
            "Keep a snapshot of a database, to roll back to with kiln_database_rollback. The database isn't changed.",
            json!({ "service": service(), "database": text_of("The database, as kiln_databases lists it") }),
            &["service", "database"],
        ),
        tool(
            "kiln_database_rollback",
            ISOLATE,
            "Put a database back as a snapshot has it. What it holds now is replaced, after a snapshot of that. A database an assistant didn't make needs `change`.",
            json!({ "service": service(), "snapshot": text_of("A snapshot's file, as kiln_snapshots lists it") }),
            &["service", "snapshot"],
        ),
        tool(
            "kiln_run_tests",
            ISOLATE,
            "Run a project's tests (Pest or PHPUnit) and give their output. Refused when they would run on a database a site uses, as tests may empty it; a worktree's own is fine.",
            json!({ "site": text_of("The site or worktree, e.g. feature-checkout.shop.test"), "filter": text_of("Only the tests whose name matches") }),
            &["site"],
        ),
        tool(
            "kiln_service_start",
            Needs::Services,
            "Start a service instance.",
            instance(),
            &["name"],
        ),
        tool(
            "kiln_service_stop",
            Needs::Services,
            "Stop a service instance.",
            instance(),
            &["name"],
        ),
        tool(
            "kiln_service_restart",
            Needs::Services,
            "Restart a service instance.",
            instance(),
            &["name"],
        ),
        tool(
            "kiln_undo",
            Needs::Services,
            "Undo one operation from kiln_history, as the user could in Kiln's History.",
            json!({ "id": { "type": "integer", "description": "The operation's id" } }),
            &["id"],
        ),
    ]
}

/// The tools offered: those that `allowed` permits, each saying what it needs.
#[must_use]
pub fn tools(allowed: Allowed) -> Vec<Value> {
    all_tools()
        .into_iter()
        .filter(|t| allowed.permits(t.needs))
        .map(|t| {
            json!({
                "name": t.name,
                "description": format!("{} (Needs: {}.)", t.what, t.needs.word()),
                "inputSchema": { "type": "object", "properties": t.properties, "required": t.required },
                "annotations": {
                    "readOnlyHint": t.needs == READ,
                    "destructiveHint": matches!(
                        t.name,
                        "kiln_worktree_remove" | "kiln_database_rollback" | "kiln_service_stop" | "kiln_undo"
                    ),
                },
            })
        })
        .collect()
}

/// A plain name for the command line: letters, digits, `.`, `-`, `_`, `:`, `/`, not starting
/// with `-`, so it can't become an option.
fn plain(value: &str) -> Result<&str, String> {
    if !value.is_empty()
        && !value.starts_with('-')
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '/'))
    {
        Ok(value)
    } else {
        Err(format!("{value:?} isn't a plain name"))
    }
}

/// A branch's name: a plain one, or with the few other signs branches have. Git checks the rest.
fn branch_name(value: &str) -> Result<&str, String> {
    let without: String = value
        .chars()
        .map(|c| if matches!(c, '+' | '@' | '#') { '_' } else { c })
        .collect();
    plain(&without)
        .map(|_| value)
        .map_err(|_| format!("{value:?} isn't a branch name Kiln takes from an assistant"))
}

/// A snapshot's file name, one of Kiln's, and the database it is of.
fn snapshot_name(value: &str) -> Result<(&str, &str), String> {
    crate::snapshot::parse(value)
        .filter(|n| crate::dump::strict_name(n.database).is_ok())
        .map(|n| (value, n.database))
        .ok_or_else(|| format!("{value:?} isn't a snapshot, as kiln_snapshots lists them"))
}

fn needed<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args[key]
        .as_str()
        .ok_or_else(|| format!("`{key}` is missing"))
}

/// The `kiln` arguments a tool call runs, or why not. What it may do isn't asked here.
fn command_for(name: &str, args: &Value) -> Result<Vec<String>, String> {
    let words = |words: &[&str]| -> Vec<String> { words.iter().map(|w| (*w).to_owned()).collect() };
    let on = |key: &str, default: bool| args[key].as_bool().unwrap_or(default);
    let mut command = match name {
        "kiln_sites" => words(&["sites"]),
        "kiln_services" => words(&["service", "list"]),
        "kiln_logs" => match args["source"].as_str() {
            Some(source) => {
                let lines = args["lines"].as_u64().unwrap_or(100).clamp(1, 2000);
                words(&["logs", plain(source)?, "--lines", &lines.to_string()])
            }
            None => words(&["logs"]),
        },
        "kiln_requests" => match args["site"].as_str() {
            Some(site) => words(&["requests", plain(site)?]),
            None => words(&["requests"]),
        },
        "kiln_queries" => {
            let site = plain(needed(args, "site")?)?;
            match args["request"].as_str() {
                Some(id) => words(&["queries", site, plain(id)?]),
                None => words(&["queries", site]),
            }
        }
        "kiln_history" => words(&["history"]),
        "kiln_doctor" => words(&["doctor"]),
        "kiln_worktrees" => words(&["git", "branches", plain(needed(args, "site")?)?]),
        "kiln_databases" => words(&["db", "list", plain(needed(args, "service")?)?]),
        "kiln_snapshots" => words(&["db", "snapshots", plain(needed(args, "service")?)?]),
        "kiln_worktree_add" => {
            let (site, branch) = (needed(args, "site")?, needed(args, "branch")?);
            let mut c = words(&["git", "worktree", "add", plain(site)?, branch_name(branch)?]);
            if on("new", true) {
                c.push("--new".into());
            }
            c.extend(["--db".to_owned(), wanted_database(args)?.to_owned()]);
            if !on("install", true) {
                c.push("--no-install".into());
            }
            c
        }
        "kiln_worktree_remove" => {
            let (site, branch) = (needed(args, "site")?, needed(args, "branch")?);
            let mut c = words(&[
                "git",
                "worktree",
                "remove",
                plain(site)?,
                branch_name(branch)?,
            ]);
            if on("delete_database", false) {
                c.push("--delete-database".into());
            }
            c
        }
        "kiln_database_create" | "kiln_database_snapshot" => {
            let database = needed(args, "database")?;
            crate::dump::strict_name(database)?;
            let action = name.trim_start_matches("kiln_database_");
            words(&["db", action, plain(needed(args, "service")?)?, database])
        }
        "kiln_database_rollback" => {
            let (snapshot, _) = snapshot_name(needed(args, "snapshot")?)?;
            let service = plain(needed(args, "service")?)?;
            words(&["--confirmed", "db", "rollback", service, snapshot])
        }
        "kiln_run_tests" => {
            let mut c = words(&["test", plain(needed(args, "site")?)?]);
            if let Some(filter) = args["filter"].as_str() {
                if filter.len() > 200 || filter.chars().any(char::is_control) {
                    return Err("`filter` is part of a test's name, on one line".into());
                }
                // One word with its option, so it can't become another.
                c.push(format!("--filter={filter}"));
            }
            c
        }
        "kiln_service_start" | "kiln_service_stop" | "kiln_service_restart" => {
            let action = name.trim_start_matches("kiln_service_");
            words(&["service", action, plain(needed(args, "name")?)?])
        }
        "kiln_undo" => {
            let id = args["id"].as_u64().ok_or("`id` (a number) is missing")?;
            words(&["--confirmed", "undo", &id.to_string()])
        }
        other => return Err(format!("no tool called {other}")),
    };
    command.insert(0, "--json".into());
    Ok(command)
}

/// The database a new worktree gets: one of its own unless asked otherwise.
fn wanted_database(args: &Value) -> Result<&str, String> {
    match args["database"].as_str() {
        None if args["database"].is_null() => Ok("empty"),
        Some(d @ ("empty" | "copy" | "shared")) => Ok(d),
        _ => Err("`database` is empty, copy or shared".into()),
    }
}

/// Whose a worktree or database is.
pub trait Whose {
    /// An assistant made `site`'s worktree on `branch`.
    fn worktree(&self, site: &str, branch: &str) -> bool;
    /// An assistant made the database, and it is still only assistants'.
    fn database(&self, service: &str, database: &str) -> bool;
}

/// What this call needs: more than its tool's least when it reaches what is the user's.
fn needs_for(tool: &Tool, args: &Value, whose: &dyn Whose) -> Needs {
    let arg = |key: &str| args[key].as_str().unwrap_or_default();
    let theirs = match tool.name {
        "kiln_worktree_add" => arg("database") == "shared",
        "kiln_worktree_remove" => !whose.worktree(arg("site"), arg("branch")),
        "kiln_database_rollback" => !snapshot_name(arg("snapshot"))
            .is_ok_and(|(_, database)| whose.database(arg("service"), database)),
        _ => false,
    };
    if theirs { CHANGE } else { tool.needs }
}

/// How a `kiln` command ended.
#[derive(Debug, Clone, Default)]
pub struct Ran {
    /// What the assistant is told.
    pub text: String,
    pub error: bool,
}

/// What a session needs of the PC: replaced in tests.
pub trait Host {
    fn allowed(&self) -> Allowed;
    fn whose(&self) -> &dyn Whose;
    /// Runs `kiln <args>`; `said` with what it said on the way, for a command whose answer
    /// that is. A client that gave a `token` hears how far it is meanwhile: some give up on a
    /// call that is silent for a minute.
    fn run(&mut self, args: &[String], said: bool, token: Option<&Value>) -> Ran;
    /// Writes a line to the log of what assistants changed.
    ///
    /// # Errors
    /// It can't be written; then nothing is changed either.
    fn record(&mut self, line: &str) -> Result<(), String>;
}

/// One assistant's connection.
#[derive(Debug, Default)]
pub struct Session {
    /// What it calls itself.
    client: String,
    calls: u32,
}

/// The program's name for the log: short, on one line, no signs that mean something there.
fn client_name(info: &Value) -> String {
    let part = |key: &str| -> String {
        info[key]
            .as_str()
            .unwrap_or_default()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
            .take(40)
            .collect()
    };
    match (part("name"), part("version")) {
        (name, _) if name.is_empty() => "unknown".to_owned(),
        (name, version) if version.is_empty() => name,
        (name, version) => format!("{name}/{version}"),
    }
}

/// The arguments as the log has them: checked names and switches. A test filter is free text,
/// so only that there is one.
fn logged_args(tool: &Tool, args: &Value) -> String {
    let mut shown = serde_json::Map::new();
    for (key, about) in tool.properties.as_object().into_iter().flatten() {
        let value = &args[key];
        // As the command took it: another type than the one it reads was passed over.
        let read = match about["type"].as_str() {
            Some("boolean") => value.as_bool().map(Value::from),
            Some("integer") => value.as_u64().map(Value::from),
            _ if key == "filter" => value.as_str().map(|_| "…".into()),
            _ => value.as_str().map(Value::from),
        };
        if let Some(read) = read {
            shown.insert(key.clone(), read);
        }
    }
    Value::Object(shown).to_string()
}

impl Session {
    fn call(
        &mut self,
        name: &str,
        args: &Value,
        token: Option<&Value>,
        host: &mut dyn Host,
    ) -> (String, bool) {
        let tools = all_tools();
        let Some(tool) = tools.iter().find(|t| t.name == name) else {
            return (format!("no tool called {name}"), true);
        };
        let command = match command_for(name, args) {
            Ok(command) => command,
            Err(e) => return (e, true),
        };
        if tool.needs == READ {
            let ran = host.run(&command, false, None);
            return (ran.text, ran.error);
        }
        self.calls += 1;
        let client = if self.client.is_empty() {
            "unknown"
        } else {
            &self.client
        };
        let what = format!(
            "{client} {}-{} {name} {}",
            std::process::id(),
            self.calls,
            logged_args(tool, args)
        );
        let needs = needs_for(tool, args, host.whose());
        let allowed = host.allowed();
        if !allowed.permits(needs) {
            let _ = host.record(&format!("{what} refused: needs {}", needs.word()));
            return (
                format!(
                    "{name}{} needs `{}`, which the user hasn't allowed. They can, with {} or in Kiln's Settings; don't try to do it another way. {}.",
                    if needs == tool.needs {
                        ""
                    } else {
                        " on something that is the user's"
                    },
                    needs.word(),
                    needs.how(),
                    allowed.words()
                ),
                true,
            );
        }
        // Before anything changes: what can't be recorded isn't done.
        if let Err(e) = host.record(&format!("{what} started")) {
            return (
                format!("nothing was changed, as Kiln can't record what assistants change: {e}"),
                true,
            );
        }
        let mut ran = host.run(&command, true, token);
        let end = if ran.error { "failed" } else { "done" };
        if let Err(e) = host.record(&format!("{what} {end}")) {
            let _ = write!(ran.text, "\nKiln couldn't record how it ended: {e}");
        }
        (ran.text, ran.error)
    }

    /// The answer to one JSON-RPC message, or `None` for a notification.
    pub fn handle(&mut self, message: &Value, host: &mut dyn Host) -> Option<Value> {
        let id = message.get("id")?.clone();
        let method = message["method"].as_str().unwrap_or_default();
        let result = match method {
            "initialize" => {
                self.client = client_name(&message["params"]["clientInfo"]);
                Ok(json!({
                    "protocolVersion": message["params"]["protocolVersion"].as_str().unwrap_or(PROTOCOL),
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "kiln", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": instructions(host.allowed()),
                }))
            }
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools(host.allowed()) })),
            "tools/call" => {
                let name = message["params"]["name"].as_str().unwrap_or_default();
                let token = message["params"]["_meta"].get("progressToken");
                let (text, error) = self.call(name, &message["params"]["arguments"], token, host);
                Ok(json!({ "content": [{ "type": "text", "text": text }], "isError": error }))
            }
            other => Err(json!({ "code": -32601, "message": format!("no method {other}") })),
        };
        Some(match result {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err(error) => json!({ "jsonrpc": "2.0", "id": id, "error": error }),
        })
    }
}

fn instructions(allowed: Allowed) -> String {
    let mut text = format!(
        "Kiln runs this PC's local sites (name.test: PHP, and Go, Rust, Python and Node apps) and their services. {}. The user sets this with `kiln mcp access read|isolate|change`; what you change is recorded.",
        allowed.words()
    );
    if allowed.access >= Access::Isolate {
        text.push_str(" To change code, make a worktree with kiln_worktree_add and work in the folder it gives you: the user's own checkout, site and database stay as they are. Remove it when the work is merged.");
    }
    text
}

/// The PC itself.
struct ThisPc;

impl Whose for ThisPc {
    fn worktree(&self, site: &str, branch: &str) -> bool {
        crate::mcp_made::is_assistants_worktree(site, branch)
    }

    fn database(&self, service: &str, database: &str) -> bool {
        crate::mcp_made::is_assistants(service, database)
    }
}

impl Host for ThisPc {
    fn allowed(&self) -> Allowed {
        Allowed::now()
    }

    fn whose(&self) -> &dyn Whose {
        self
    }

    fn run(&mut self, args: &[String], said: bool, token: Option<&Value>) -> Ran {
        run_kiln(args, said, token)
    }

    fn record(&mut self, line: &str) -> Result<(), String> {
        crate::mcp_log::write(line)
    }
}

/// How much of what a command said an assistant gets: the end, where a failure is.
const SAID_LINES: usize = 80;

/// Runs `kiln <args>`: its result's data as text, and with `said` the end of what it said; or
/// its error.
fn run_kiln(args: &[String], said: bool, token: Option<&Value>) -> Ran {
    let failed = |text: String| Ran { text, error: true };
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => return failed(e.to_string()),
    };
    let mut child = match Command::new(exe)
        .args(args)
        .env(crate::mcp_made::FOR_ASSISTANT, "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(e) => return failed(format!("cannot run kiln: {e}")),
    };
    let stderr = child.stderr.take().map(|mut from| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = from.read_to_end(&mut bytes);
            String::from_utf8_lossy(&bytes).into_owned()
        })
    });
    let mut stdout = String::new();
    let mut told = Told::default();
    if let Some(from) = child.stdout.take() {
        crate::out::each_line(from, &mut |line| {
            stdout.push_str(line);
            stdout.push('\n');
            if let Some(message) = token.and_then(|t| told.progress(t, line, Instant::now())) {
                // A client that is gone is noticed at the answer.
                let mut out = std::io::stdout().lock();
                let _ = writeln!(out, "{message}").and_then(|()| out.flush());
            }
        });
    }
    let _ = child.wait();
    let stderr = stderr.and_then(|t| t.join().ok()).unwrap_or_default();
    answer(&stdout, &stderr, said)
}

/// What a client was told of a call's progress.
#[derive(Default)]
struct Told {
    count: u64,
    last: Option<Instant>,
}

impl Told {
    /// The notification for a line `kiln --json` printed, at most one a second.
    fn progress(&mut self, token: &Value, line: &str, now: Instant) -> Option<Value> {
        let recent = |at: Instant| now.duration_since(at) < Duration::from_secs(1);
        if self.last.is_some_and(recent) {
            return None;
        }
        let event: Value = serde_json::from_str(line).ok()?;
        let text = match event["type"].as_str()? {
            "step" | "note" => event["text"].as_str()?,
            "progress" => event["label"].as_str()?,
            _ => return None,
        };
        self.last = Some(now);
        self.count += 1;
        Some(json!({
            "jsonrpc": "2.0",
            "method": "notifications/progress",
            "params": { "progressToken": token, "progress": self.count, "message": text },
        }))
    }
}

/// What `kiln --json` printed, as an assistant gets it.
fn answer(stdout: &str, stderr: &str, said: bool) -> Ran {
    let events: Vec<Value> = stdout
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let Some(last) = events
        .iter()
        .rev()
        .find(|v| v["type"] == "result" || v["type"] == "error")
    else {
        return Ran {
            text: format!("kiln gave no result:\n{stdout}{stderr}"),
            error: true,
        };
    };
    let data = last["data"].clone();
    let error = last["type"] == "error" || last["needs_confirmation"] == true;
    let mut parts = Vec::new();
    if said {
        let lines: Vec<&str> = events
            .iter()
            .filter(|v| v["type"] == "note" || v["type"] == "warning")
            .filter_map(|v| v["text"].as_str())
            .collect();
        parts.push(lines[lines.len().saturating_sub(SAID_LINES)..].join("\n"));
    }
    if error {
        parts.push(
            last["message"]
                .as_str()
                .unwrap_or("kiln stopped to ask the user")
                .to_owned(),
        );
    } else if !said || !data.is_null() {
        parts.push(serde_json::to_string_pretty(&data).unwrap_or_default());
    }
    parts.retain(|p| !p.is_empty());
    Ran {
        text: parts.join("\n\n"),
        error,
    }
}

/// `kiln mcp`: serves until standard input closes.
pub fn serve() -> Result<(), String> {
    eprintln!(
        "kiln mcp: serving on standard input and output. {} (`kiln mcp access`).",
        Allowed::now().words()
    );
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    let mut session = Session::default();
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        // A byte-order mark, as Windows PowerShell puts before what it pipes in UTF-8.
        let line = line.trim_start_matches('\u{feff}');
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(line) {
            // What is allowed is asked each time: less must hold for a session already open.
            Ok(message) => session.handle(&message, &mut ThisPc),
            Err(e) => Some(json!({
                "jsonrpc": "2.0", "id": null,
                "error": { "code": -32700, "message": format!("not JSON: {e}") },
            })),
        };
        if let Some(reply) = reply {
            writeln!(stdout, "{reply}").map_err(|e| e.to_string())?;
            stdout.flush().map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn set(pairs: &[(&str, &str)]) -> Result<(), String> {
    let mut store = crate::web::open_store()?;
    for (key, value) in pairs {
        store.set_setting(key, value).map_err(|e| e.to_string())?;
    }
    drop(store);
    say!(
        "{}. Restart the assistant's MCP connection to see its tools change.",
        Allowed::now().words()
    );
    Ok(())
}

/// `kiln mcp allow-changes on|off`: `on` allows the four tools it always did; `off` means what
/// it says, so it takes everything back.
pub fn set_allow_changes(on: bool) -> Result<(), String> {
    if on {
        set(&[(ALLOW_CHANGES_KEY, "on")])
    } else {
        set(&[(ALLOW_CHANGES_KEY, "off"), (ACCESS_KEY, "read")])
    }
}

/// `kiln mcp access [read|isolate|change]`. A level says everything that is allowed, so the
/// older switch goes off with it.
pub fn access(level: Option<&str>) -> Result<(), String> {
    if let Some(level) = level {
        return set(&[(ACCESS_KEY, level), (ALLOW_CHANGES_KEY, "off")]);
    }
    let now = Allowed::now();
    if crate::out::json() {
        crate::out::data(json!({ "access": now.access.word(), "allow_changes": now.services }));
        return Ok(());
    }
    say!("{} ({}).", now.words(), now.access.word());
    for t in all_tools() {
        say!(
            "  {} {:<24} needs {}",
            if now.permits(t.needs) { "yes" } else { "no " },
            t.name,
            t.needs.word()
        );
    }
    if let Some(log) = crate::mcp_log::path() {
        say!("What they change is recorded in {}.", log.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONLY_READ: Allowed = Allowed {
        access: Access::Read,
        services: false,
    };

    /// A PC where an assistant made the worktree `mine` and the database `mine`.
    struct Fake {
        allowed: Allowed,
        ran: Vec<String>,
        log: Vec<String>,
        answer: Ran,
        can_record: bool,
    }

    impl Fake {
        fn new(access: Access, services: bool) -> Self {
            Self {
                allowed: Allowed { access, services },
                ran: Vec::new(),
                log: Vec::new(),
                answer: Ran::default(),
                can_record: true,
            }
        }

        #[allow(clippy::needless_pass_by_value)] // json! at every call
        fn call(&mut self, name: &str, args: Value) -> (String, bool) {
            let mut session = Session {
                client: "ci/1".into(),
                calls: 0,
            };
            session.call(name, &args, None, self)
        }
    }

    impl Whose for Fake {
        fn worktree(&self, _: &str, branch: &str) -> bool {
            branch == "mine"
        }
        fn database(&self, _: &str, database: &str) -> bool {
            database == "mine"
        }
    }

    impl Host for Fake {
        fn allowed(&self) -> Allowed {
            self.allowed
        }
        fn whose(&self) -> &dyn Whose {
            self
        }
        fn run(&mut self, args: &[String], _: bool, _: Option<&Value>) -> Ran {
            self.ran.push(args.join(" "));
            self.answer.clone()
        }
        fn record(&mut self, line: &str) -> Result<(), String> {
            if !self.can_record {
                return Err("the disk is full".into());
            }
            self.log.push(line.to_owned());
            Ok(())
        }
    }

    fn names(allowed: Allowed) -> Vec<String> {
        tools(allowed)
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn it_introduces_itself_and_lists_reads_only_by_default() {
        let mut fake = Fake::new(Access::Read, false);
        let mut session = Session::default();
        let mut ask = |message: Value| session.handle(&message, &mut fake);
        let reply = ask(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","clientInfo":{"name":"claude code\n","version":"2.1"}}})).unwrap();
        assert_eq!(reply["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(reply["result"]["serverInfo"]["name"], "kiln");
        let said = reply["result"]["instructions"].as_str().unwrap();
        assert!(said.contains("can only read"), "{said}");
        let reply = ask(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).unwrap();
        for tool in reply["result"]["tools"].as_array().unwrap() {
            assert_eq!(tool["annotations"]["readOnlyHint"], true, "{tool}");
            assert!(
                tool["description"]
                    .as_str()
                    .unwrap()
                    .ends_with("(Needs: read.)")
            );
        }
        assert!(ask(json!({"jsonrpc":"2.0","method":"notifications/initialized"})).is_none());
        let reply = ask(json!({"jsonrpc":"2.0","id":7,"method":"resources/list"})).unwrap();
        assert_eq!(reply["error"]["code"], -32601);
        assert_eq!(session.client, "claudecode/2.1");
    }

    /// `allow-changes on` from before there were levels: the four tools it meant, and none of
    /// the new ones.
    #[test]
    fn the_older_switch_still_means_what_it_did() {
        let old = Allowed {
            access: Access::Read,
            services: true,
        };
        let more: Vec<String> = names(old)
            .into_iter()
            .filter(|n| !names(ONLY_READ).contains(n))
            .collect();
        assert_eq!(
            more,
            [
                "kiln_service_start",
                "kiln_service_stop",
                "kiln_service_restart",
                "kiln_undo"
            ]
        );
        let mut fake = Fake::new(Access::Read, true);
        assert!(!fake.call("kiln_undo", json!({"id": 12})).1);
        assert_eq!(fake.ran, ["--json --confirmed undo 12"]);
        let (said, error) = fake.call(
            "kiln_database_create",
            json!({"service": "m", "database": "d"}),
        );
        assert!(error && said.contains("kiln mcp access isolate"), "{said}");
        // Making things of one's own doesn't include the user's services.
        let isolate = names(Allowed {
            access: Access::Isolate,
            services: false,
        });
        assert!(isolate.contains(&"kiln_worktree_add".to_owned()));
        assert!(!isolate.contains(&"kiln_service_stop".to_owned()));
        let everything = Allowed {
            access: Access::Change,
            services: false,
        };
        assert_eq!(names(everything).len(), all_tools().len());
        assert_eq!(Access::parse("anything"), Access::Read);
    }

    #[test]
    fn every_change_is_refused_until_allowed_and_nothing_runs() {
        for t in all_tools().iter().filter(|t| t.needs != READ) {
            let mut fake = Fake::new(Access::Read, false);
            let args = json!({
                "site": "shop.test", "branch": "mine", "service": "mysql-9.7", "database": "mine",
                "snapshot": "mine--20261225-101500.sql", "name": "mysql-9.7", "id": 1,
            });
            let args = if t.name == "kiln_worktree_add" {
                json!({"site": "shop.test", "branch": "x"})
            } else {
                args
            };
            let (said, error) = fake.call(t.name, args);
            assert!(error && said.contains("kiln mcp "), "{}: {said}", t.name);
            assert_eq!(fake.ran, Vec::<String>::new(), "{}", t.name);
            assert_eq!(fake.log.len(), 1);
            assert!(fake.log[0].contains("refused: needs"), "{}", fake.log[0]);
        }
    }

    #[test]
    fn what_is_the_users_needs_more_than_what_an_assistant_made() {
        let cases = [
            (
                "kiln_worktree_add",
                json!({"site": "shop", "branch": "x"}),
                true,
            ),
            (
                "kiln_worktree_add",
                json!({"site": "shop", "branch": "x", "database": "copy"}),
                true,
            ),
            (
                "kiln_worktree_add",
                json!({"site": "shop", "branch": "x", "database": "shared"}),
                false,
            ),
            (
                "kiln_worktree_remove",
                json!({"site": "shop", "branch": "mine", "delete_database": true}),
                true,
            ),
            (
                "kiln_worktree_remove",
                json!({"site": "shop", "branch": "users"}),
                false,
            ),
            (
                "kiln_database_rollback",
                json!({"service": "m", "snapshot": "mine--20261225-101500.sql"}),
                true,
            ),
            (
                "kiln_database_rollback",
                json!({"service": "m", "snapshot": "shop--20261225-101500.sql"}),
                false,
            ),
            (
                "kiln_database_snapshot",
                json!({"service": "m", "database": "shop"}),
                true,
            ),
        ];
        for (name, args, isolate) in cases {
            let mut fake = Fake::new(Access::Isolate, false);
            let (said, error) = fake.call(name, args.clone());
            assert_eq!(!error, isolate, "{name} {args}: {said}");
            assert_eq!(fake.ran.len(), usize::from(isolate));
            let mut fake = Fake::new(Access::Change, false);
            assert!(!fake.call(name, args).1);
        }
    }

    #[test]
    fn tools_run_kiln_with_json_and_checked_arguments() {
        let mut fake = Fake::new(Access::Change, false);
        for (name, args) in [
            (
                "kiln_logs",
                json!({"source": "service:mysql-8.4", "lines": 5}),
            ),
            (
                "kiln_worktree_add",
                json!({"site": "shop", "branch": "fix/#12"}),
            ),
            (
                "kiln_worktree_add",
                json!({"site": "shop", "branch": "x", "new": false, "database": "copy", "install": false}),
            ),
            (
                "kiln_run_tests",
                json!({"site": "x.shop", "filter": "--help me"}),
            ),
            (
                "kiln_database_rollback",
                json!({"service": "m", "snapshot": "a--20261225-101500.sql"}),
            ),
        ] {
            assert!(!fake.call(name, args).1, "{name}");
        }
        assert_eq!(
            fake.ran,
            [
                "--json logs service:mysql-8.4 --lines 5",
                "--json git worktree add shop fix/#12 --new --db empty",
                "--json git worktree add shop x --db copy --no-install",
                "--json test x.shop --filter=--help me",
                "--json --confirmed db rollback m a--20261225-101500.sql",
            ]
        );
        // An argument can't become an option, a path or a statement.
        for (name, args) in [
            ("kiln_requests", json!({"site": "--all"})),
            (
                "kiln_worktree_add",
                json!({"site": "shop", "branch": "--force"}),
            ),
            (
                "kiln_worktree_add",
                json!({"site": "shop", "branch": "a b"}),
            ),
            (
                "kiln_worktree_add",
                json!({"site": "shop", "branch": "x", "database": "theirs"}),
            ),
            ("kiln_worktree_add", json!({"site": "shop"})),
            (
                "kiln_database_create",
                json!({"service": "m", "database": "a`; DROP"}),
            ),
            (
                "kiln_database_rollback",
                json!({"service": "m", "snapshot": "../a--20261225-101500.sql"}),
            ),
            ("kiln_run_tests", json!({"site": "x", "filter": "a\nb"})),
            ("kiln_nothing", json!({})),
        ] {
            assert!(fake.call(name, args.clone()).1, "{name} {args}");
        }
        assert_eq!(fake.ran.len(), 5);
    }

    #[test]
    fn a_change_is_recorded_before_and_after_or_not_made() {
        let mut fake = Fake::new(Access::Isolate, false);
        fake.call("kiln_worktree_add", json!({"site": "shop", "branch": "x"}));
        assert_eq!(fake.log.len(), 2);
        assert!(fake.log[0].starts_with("ci/1 ") && fake.log[0].ends_with(" started"));
        assert!(fake.log[1].contains(r#"kiln_worktree_add {"branch":"x","site":"shop"}"#));
        assert!(fake.log[1].ends_with(" done"), "{}", fake.log[1]);

        // A failure's words, and a test's filter, may hold anything: neither is written.
        fake.answer = Ran {
            text: "SQLSTATE password=hunter2".into(),
            error: true,
        };
        let (said, _) = fake.call("kiln_run_tests", json!({"site": "x", "filter": "hunter2"}));
        assert!(said.contains("hunter2"));
        fake.call(
            "kiln_database_create",
            json!({"service": "m", "database": "d"}),
        );
        assert!(fake.log.last().unwrap().ends_with(" failed"));
        assert!(!fake.log.join("\n").contains("hunter2"), "{:?}", fake.log);
        // Nor what a switch isn't.
        let odd = json!({"site": "x", "branch": "b", "new": "hunter2", "install": ["hunter2"]});
        fake.call("kiln_worktree_add", odd);
        assert!(!fake.log.join("\n").contains("hunter2"), "{:?}", fake.log);

        let ran = fake.ran.len();
        fake.can_record = false;
        let (said, error) = fake.call(
            "kiln_database_create",
            json!({"service": "m", "database": "d"}),
        );
        assert!(error && said.contains("nothing was changed"), "{said}");
        assert_eq!(fake.ran.len(), ran);
    }

    #[test]
    fn a_client_that_asks_is_told_how_far_a_call_is() {
        let (mut told, start) = (Told::default(), Instant::now());
        let mut at = |line: &str, ms: u64| {
            told.progress(&json!("t1"), line, start + Duration::from_millis(ms))
        };
        let step = r#"{"type":"step","text":"Checking out x"}"#;
        let first = at(step, 0).unwrap();
        assert_eq!(first["method"], "notifications/progress");
        assert_eq!(first["params"]["progressToken"], "t1");
        assert_eq!(first["params"]["message"], "Checking out x");
        assert!(at(step, 500).is_none(), "at most one a second");
        assert!(at(r#"{"type":"result","ok":true}"#, 1500).is_none());
        assert_eq!(at(step, 1600).unwrap()["params"]["progress"], 2);
    }

    #[test]
    fn an_assistant_gets_the_data_the_end_of_what_was_said_or_the_error() {
        let out = "{\"type\":\"note\",\"text\":\"one\"}\n{\"type\":\"result\",\"ok\":true,\"data\":{\"a\":1}}\n";
        assert_eq!(answer(out, "", false).text, "{\n  \"a\": 1\n}");
        assert!(answer(out, "", true).text.starts_with("one\n\n{"));
        let out = "{\"type\":\"note\",\"text\":\"1 failed\"}\n{\"type\":\"error\",\"message\":\"exit 1\",\"data\":{\"a\":1}}\n";
        let ran = answer(out, "", true);
        assert!(
            ran.error && ran.text == "1 failed\n\nexit 1",
            "{}",
            ran.text
        );
        let asks = "{\"type\":\"result\",\"ok\":false,\"needs_confirmation\":true}";
        assert!(answer(asks, "", true).error, "a question is not a success");
        assert!(answer("", "boom", false).text.contains("boom"));
    }
}
