//! `kiln db dump` and `kiln db restore` ([ADR 0049]): a database out of Kiln as a portable
//! `.sql` file, written by the service's own tool, and back in through its client.
//!
//! [ADR 0049]: ../../../docs/adr/0049-data-safety.md

use std::fs::File;
use std::io::{BufRead, BufReader, IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kiln_services::copy::Endpoint;

/// A database name as Kiln passes it: not empty, and not something a tool would read as an
/// option.
fn check_name(database: Option<&str>) -> Result<(), String> {
    match database {
        Some(name) if name.is_empty() || name.starts_with('-') => {
            Err(format!("`{name}` isn't a database name"))
        }
        _ => Ok(()),
    }
}

/// A database name Kiln puts into SQL itself (create, drop): letters, digits, `_`, `$`, `-`,
/// not starting with `$` or `-`, at most 64 (ADR 0068 §2). No quote can get in.
pub(crate) fn strict_name(database: &str) -> Result<(), String> {
    let ok = (1..=64).contains(&database.len())
        && !database.starts_with(['$', '-'])
        && database
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '-'));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "`{database}` can't be a database name here: use letters, digits, '_', '$' and '-' (at most 64)"
        ))
    }
}

/// `kiln db list <instance>`: its databases, their size, and (with --json) the sites whose
/// `.env` points at each (ADR 0068 §1).
pub fn list(name: &str) -> Result<(), String> {
    let (record, provider, dirs) = running(name)?;
    if record.kind == "redis" {
        return list_redis(&record, &dirs);
    }
    if record.kind == "mongodb" {
        let found = crate::migrate_mongo::open(&record, &dirs)?.has.databases;
        let found: Vec<_> = found.into_iter().map(|d| (d.name, d.bytes)).collect();
        say_databases(&record, &found, &|db| {
            crate::migrate::noted_unfinished(&record.name, db)
        });
        return Ok(());
    }
    let databases = provider
        .list_databases(&dirs, &record.ports)
        .ok_or_else(|| format!("{} has no databases to list", provider.display_name()))??;
    let server = Endpoint {
        provider,
        dirs: &dirs,
        ports: &record.ports,
    };
    say_databases(&record, &databases, &|db| {
        crate::migrate::unfinished(&record, &server, &dirs, db)
    });
    Ok(())
}

/// Lists `databases`; `unfinished` says of one whether it is a copy of Kiln's that never finished.
fn say_databases(
    record: &kiln_state::ServiceRecord,
    databases: &[(String, u64)],
    unfinished: &dyn Fn(&str) -> bool,
) {
    let name = record.name.as_str();
    let users = crate::service::database_users(record);
    if crate::out::json() {
        crate::out::data(serde_json::json!({
            "databases": databases.iter().map(|(db, bytes)| serde_json::json!({
                "name": db,
                "bytes": bytes,
                "used_by": users.get(db).cloned().unwrap_or_default(),
                // A copy that never finished: the next one of its name replaces it (ADR 0097).
                "unfinished": unfinished(db),
            })).collect::<Vec<_>>(),
            // Loads that were cut off, also of a database that isn't there now (ADR 0116).
            "left": crate::loading::left_on(name).iter().map(crate::loading::Left::json).collect::<Vec<_>>(),
        }));
        return;
    }
    if databases.is_empty() {
        say!("{name} has no databases of its own yet.");
    }
    for (db, bytes) in databases {
        let sites = users.get(db).map(|s| format!("  used by {}", s.join(", ")));
        say!(
            "{db}  {}{}",
            crate::uninstall::mb(*bytes),
            sites.unwrap_or_default()
        );
    }
    for left in crate::loading::left_on(name) {
        say!("{}. {}.", left.says(), left.way_out());
    }
}

/// Redis's numbered databases, those with something in them (ADR 0113): the keys of each, as how
/// much they take isn't kept anywhere.
fn list_redis(
    record: &kiln_state::ServiceRecord,
    dirs: &kiln_services::InstanceDirs,
) -> Result<(), String> {
    let all = crate::migrate_redis::open(record, dirs)?.databases()?;
    let users = crate::service::database_users(record);
    if crate::out::json() {
        crate::out::data(serde_json::json!({
            "databases": all.iter().map(|(number, keys)| {
                let number = number.to_string();
                serde_json::json!({
                    "bytes": 0,
                    "keys": keys,
                    "used_by": users.get(&number).cloned().unwrap_or_default(),
                    "unfinished": crate::migrate::noted_unfinished(&record.name, &number),
                    "name": number,
                })
            }).collect::<Vec<_>>(),
        }));
        return Ok(());
    }
    if all.is_empty() {
        say!("{} has no keys yet.", record.name);
    }
    for (number, keys) in &all {
        let sites = users.get(&number.to_string());
        let sites = sites.map(|s| format!("  used by {}", s.join(", ")));
        say!(
            "database {number}  {keys} key(s){}",
            sites.unwrap_or_default()
        );
    }
    Ok(())
}

/// `kiln db create <instance> <database>`.
pub fn create(name: &str, database: &str) -> Result<(), String> {
    strict_name(database)?;
    let (record, provider, dirs) = running(name)?;
    match provider.create_database(&dirs, &record.ports, database) {
        Some(Ok(true)) => {
            say!("Created the database {database} on {name}.");
            let made = crate::worktree_db::Database {
                on: name.to_owned(),
                name: database.to_owned(),
            };
            crate::mcp_made::note(&mut crate::web::open_store()?, None, Some(&made))
        }
        Some(Ok(false)) => Err(format!("{name} already has a database called {database}")),
        Some(Err(e)) => Err(format!("cannot make the database {database}: {e}")),
        None => Err(format!("{} has no databases", provider.display_name())),
    }
}

/// `kiln db drop <instance> <database>`: after asking, as it can't be undone.
pub fn drop(name: &str, database: &str) -> Result<(), String> {
    strict_name(database)?;
    let (record, provider, dirs) = running(name)?;
    let found = provider
        .list_databases(&dirs, &record.ports)
        .ok_or_else(|| format!("{} has no databases", provider.display_name()))??;
    let Some((_, bytes)) = found.iter().find(|(db, _)| db == database) else {
        return Err(format!("{name} has no database called {database}"));
    };
    let users = crate::service::database_users(&record);
    if let Some(sites) = users.get(database) {
        say!("{database} is used by {}.", sites.join(", "));
    }
    say!(
        "This deletes {database} on {name} ({}) and everything in it. It can't be undone; \
         `kiln db dump {name} {database}` keeps a copy first.",
        crate::uninstall::mb(*bytes)
    );
    if !crate::out::confirm(&format!("Delete the database {database}?")) {
        say!("Nothing was changed.");
        return Ok(());
    }
    // A snapshot first (ADR 0086): if it can't be kept, nothing is dropped.
    if let Some(Err(e)) = crate::snapshot::auto(name, database, crate::snapshot::Reason::BeforeDrop)
    {
        return Err(format!(
            "couldn't keep a snapshot of {database} first, so nothing was deleted: {e}"
        ));
    }
    provider
        .drop_database(&dirs, &record.ports, database)
        .ok_or_else(|| format!("{} has no databases", provider.display_name()))?
        .map_err(|e| format!("cannot delete {database}: {e}"))?;
    crate::loading::forget(name, Some(database));
    crate::migrate::forget(name, database);
    crate::worktree_db::forget(name, Some(database))?;
    say!("Deleted the database {database} on {name}.");
    Ok(())
}

/// `<instance>-<database or all>-<date and time>.sql`, in the current folder.
fn default_output(instance: &str, database: Option<&str>) -> Result<PathBuf, String> {
    let now = time::OffsetDateTime::now_utc();
    let stamp = format!(
        "{}{:02}{:02}-{:02}{:02}{:02}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    );
    Ok(std::env::current_dir()
        .map_err(|e| e.to_string())?
        .join(format!(
            "{instance}-{}-{stamp}.sql",
            database.unwrap_or("all")
        )))
}

/// Whether `line` still belongs to a dump's header, before its first table or database.
fn is_header(line: &[u8]) -> bool {
    let body: [&[u8]; 5] = [
        b"CREATE ",
        b"DROP ",
        b"INSERT ",
        b"USE ",
        b"-- Table structure",
    ];
    !body.iter().any(|with| line.starts_with(with))
}

/// `dump` without the `GTID_PURGED` statement in its header (I-112): snapshots MySQL 9.7's tool
/// wrote before Kiln told it to leave that out couldn't be loaded back into their own server.
fn without_gtids(dump: impl Read + Send + 'static) -> std::io::Result<Box<dyn Read + Send>> {
    let mut dump = BufReader::new(dump);
    let mut header = Vec::new();
    let mut skipping = false;
    loop {
        let mut line = Vec::new();
        if dump.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        skipping |= line.starts_with(b"SET @@GLOBAL.GTID_PURGED=");
        if skipping {
            // The list of numbers may go on over several lines.
            skipping = !line.trim_ascii_end().ends_with(b";");
            continue;
        }
        let more = is_header(&line);
        header.extend_from_slice(&line);
        if !more {
            break;
        }
    }
    Ok(Box::new(std::io::Cursor::new(header).chain(dump)))
}

/// Runs `launch`'s program with `input` on its standard input, without a console window; on
/// failure, the error is the last lines it printed.
fn run(
    launch: &kiln_services::Launch,
    input: Option<Box<dyn Read + Send>>,
    stdout: Stdio,
) -> Result<String, String> {
    let mut command = Command::new(&launch.program);
    command
        .args(&launch.args)
        .envs(&launch.env)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(stdout)
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let cannot = |e: std::io::Error| format!("cannot run {}: {e}", launch.program.display());
    let mut child = command.spawn().map_err(cannot)?;
    let feeding = input
        .zip(child.stdin.take())
        .map(|(mut from, mut to)| std::thread::spawn(move || std::io::copy(&mut from, &mut to)));
    let output = child.wait_with_output().map_err(cannot)?;
    let fed = feeding.map(std::thread::JoinHandle::join);
    let errors = String::from_utf8_lossy(&output.stderr);
    if output.status.success() {
        // The program took a file that stopped short for a whole one.
        return match fed {
            Some(Ok(Err(e))) => Err(format!("the file couldn't be read to its end: {e}")),
            Some(Err(_)) => Err("the file couldn't be read to its end".into()),
            Some(Ok(Ok(_))) | None => Ok(errors.into_owned()),
        };
    }
    let tail: Vec<&str> = errors.lines().filter(|l| !l.trim().is_empty()).collect();
    Err(format!(
        "{} failed ({}):\n{}",
        launch
            .program
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned()),
        output.status,
        tail[tail.len().saturating_sub(6)..].join("\n")
    ))
}

/// The instance, its provider and folders, for a running instance.
pub(crate) fn running(
    name: &str,
) -> Result<
    (
        kiln_state::ServiceRecord,
        &'static dyn kiln_services::ServiceProvider,
        kiln_services::InstanceDirs,
    ),
    String,
> {
    let record = crate::service::record_of(&crate::web::open_store()?, name)?;
    let provider = crate::service::provider_of(&record.kind)?;
    if !record.enabled {
        return Err(format!(
            "{name} is stopped: `kiln service start {name}` first"
        ));
    }
    let dirs = crate::service::dirs_of(&record)?;
    on_its_port(&record, provider, &dirs)?;
    Ok((record, provider, dirs))
}

/// Refuses to go on when the program on an instance's port isn't that instance (I-181): a server of
/// another tool that took the port while Kiln's was off has databases of its own under the same
/// names, and the other way round for an attached one. Nobody there is for its client to say.
pub(crate) fn on_its_port(
    record: &kiln_state::ServiceRecord,
    provider: &'static dyn kiln_services::ServiceProvider,
    dirs: &kiln_services::InstanceDirs,
) -> Result<(), String> {
    let port = provider
        .ports()
        .first()
        .and_then(|role| record.ports.get(role.role));
    let Some((&port, holder)) =
        port.and_then(|p| Some((p, crate::coexist::Listeners::now().holder(*p)?)))
    else {
        return Ok(());
    };
    let name = &record.name;
    let kilns = crate::service::is_ours(&holder);
    if record.version == crate::external::VERSION {
        // One of Kiln's services, not merely its program: that can be run by hand on data of its own.
        let service = if kilns {
            crate::web::open_store()?
                .services()
                .map_err(|e| e.to_string())?
                .into_iter()
                .find(|s| s.enabled && s.ports.values().any(|&p| p == port))
        } else {
            None
        };
        return service.map_or(Ok(()), |s| {
            Err(format!(
                "port {port}, where {name} was, is Kiln's own {}'s now: give that another one with `kiln service port`, or start {name} on another port, then `kiln service detach {name}` and attach it again",
                s.name
            ))
        });
    }
    // Its programs may be in a folder that is a link to another.
    let from_its_folder = || {
        let bin = std::fs::canonicalize(&dirs.bin).ok()?;
        let image = std::fs::canonicalize(holder.image.as_ref()?).ok()?;
        Some(image.starts_with(bin))
    };
    // PostgreSQL writes which process serves a data folder into it.
    let on_its_data = || {
        let text = std::fs::read_to_string(dirs.data.join("postmaster.pid")).ok()?;
        Some(text.lines().next()?.trim().parse::<u32>().ok()? == holder.pid)
    };
    if kilns || from_its_folder() == Some(true) || on_its_data() == Some(true) {
        return Ok(());
    }
    Err(format!(
        "port {port} is {}'s, not {name}'s, so Kiln leaves it alone: stop that program and `kiln service start {name}`, or move {name} with `kiln service port`",
        holder.image.as_ref().map_or_else(
            || format!("PID {}", holder.pid),
            |i| i.display().to_string()
        )
    ))
}

/// What a dump of `database` by the server's own tool doesn't keep as it is, for the user, or that
/// Kiln couldn't find out (I-180). None when it keeps everything.
pub(crate) fn rounds(server: &Endpoint<'_>, database: &str) -> Option<Rounds> {
    if !matches!(server.provider.kind(), "mysql" | "mariadb") {
        return None;
    }
    match server.rounded(database) {
        Ok(columns) => kiln_migrate::plan::rounded(&columns).map(|what| Rounds {
            text: format!("{what} are rounded in a dump and a snapshot"),
            known: true,
        }),
        Err(e) => Some(Rounds {
            text: format!(
                "Kiln couldn't check whether FLOAT values are rounded in a dump and a snapshot ({e})"
            ),
            known: false,
        }),
    }
}

pub(crate) struct Rounds {
    /// A sentence without its end.
    pub text: String,
    /// They are rounded; otherwise nobody could tell.
    pub known: bool,
}

impl Rounds {
    /// For the question before a database gives way to a file, with a snapshot kept.
    pub(crate) fn before(&self) -> String {
        let then = if self.known {
            "won't all come back as they are now"
        } else {
            "may not all come back as they are now"
        };
        format!("Note: {}. From the snapshot they {then}.", self.text)
    }
}

/// Says which events a dump lacks, if any.
fn say_left_out(warned: &str, provider: &dyn kiln_services::ServiceProvider) {
    let events = left_out(warned);
    if !events.is_empty() {
        crate::out::warning(&format!(
            "{}'s dump tool can't write an event with `;;` in it, and left out {} and every event after it. Keep those yourself.",
            provider.display_name(),
            events.join(", ")
        ));
    }
}

/// The events `mysqldump` left out, from what it warned about while it ended well: it can't write
/// one with `;;` in it, and says so only there.
fn left_out(warned: &str) -> Vec<&str> {
    warned
        .lines()
        .filter_map(|l| l.split_once("Can't create delimiter for event"))
        .map(|(_, event)| event.trim().trim_matches(['\'', '`']))
        .collect()
}

/// [`rounds`], of a database on the instance `name`.
pub(crate) fn rounds_on(name: &str, database: &str) -> Option<Rounds> {
    let (record, provider, dirs) = running(name).ok()?;
    let server = Endpoint {
        provider,
        dirs: &dirs,
        ports: &record.ports,
    };
    rounds(&server, database)
}

/// How to call a database that was put back from the snapshot taken a moment before.
pub(crate) fn as_before(rounds: Option<&Rounds>) -> &'static str {
    match rounds {
        None => "is as it was before",
        Some(r) if r.known => {
            "is back from the snapshot of a moment ago, but for its rounded FLOAT values"
        }
        Some(_) => "is back from the snapshot of a moment ago; FLOAT values may be rounded",
    }
}

/// `kiln db dump <instance> [database] [--output <file>]`.
pub fn dump(name: &str, database: Option<&str>, output: Option<PathBuf>) -> Result<(), String> {
    check_name(database)?;
    running(name)?;
    let output = match output {
        Some(path) => path,
        None => default_output(name, database)?,
    };
    // Said before a wait, and before minutes of dumping.
    if output.exists() {
        return Err(format!(
            "cannot write {}: it is there already",
            output.display()
        ));
    }
    let turn = crate::loading::to_read(name, database)?;
    dump_in(&turn, name, database, output, None).map(|_| ())
}

/// [`dump`], in a turn the caller has. Where `output` is taken by the time it is written, `next` gives another
/// name, if there may be one; the answer is the name it has. The file has
/// its name once it is whole and on the disk: half a dump that a snapshot's name stood on would be
/// loaded one day, and a database is dropped on the strength of it.
pub(crate) fn dump_in(
    _turn: &crate::loading::Turn,
    name: &str,
    database: Option<&str>,
    mut output: PathBuf,
    next: Option<&dyn Fn() -> PathBuf>,
) -> Result<PathBuf, String> {
    let (record, provider, dirs) = running(name)?;
    for left in crate::loading::left_on(name).iter().filter(|l| {
        let of = l.database.as_deref();
        database.is_none()
            || of.is_none()
            || of
                .zip(database)
                .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
    }) {
        crate::out::warning(&format!("{}. {}.", left.says(), left.way_out()));
    }
    let launch = provider
        .dump(&dirs, &record.ports, database)
        .ok_or_else(|| {
            format!(
                "{} has no dump tool in Kiln; its data is in {}, and `kiln uninstall --keep-data` keeps it",
                provider.display_name(),
                dirs.data.display()
            )
        })?;
    let shown = output.display().to_string();
    let cannot = |e: std::io::Error| format!("cannot write {shown}: {e}");
    let mut part = output.clone().into_os_string();
    part.push(format!(".{}.part", std::process::id()));
    let part = PathBuf::from(part);
    let file = File::create_new(&part).map_err(cannot)?;
    // Kept, not opened again after: a virus scanner can be in it by then.
    let ours = file.try_clone().map_err(cannot)?;
    let written = run(&launch, None, Stdio::from(file)).and_then(|warned| {
        ours.sync_all().map_err(cannot)?;
        // Never over an existing file: it may be an earlier dump.
        while !named(&part, &output).map_err(cannot)? {
            let Some(next) = next else {
                return Err(cannot(std::io::ErrorKind::AlreadyExists.into()));
            };
            std::thread::sleep(std::time::Duration::from_millis(100));
            output = next();
        }
        // Its name as well.
        ours.sync_all().map_err(cannot)?;
        Ok(warned)
    });
    std::mem::drop(ours);
    let warned = written.inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })?;
    let size = std::fs::metadata(&output).map_or(0, |m| m.len());
    say!(
        "Wrote {} ({}) with {}'s own dump tool.",
        output.display(),
        crate::uninstall::mb(size),
        provider.display_name()
    );
    let server = Endpoint {
        provider,
        dirs: &dirs,
        ports: &record.ports,
    };
    if let Some(rounds) = database.and_then(|d| rounds(&server, d)) {
        let why = if rounds.known {
            ": that tool writes six digits"
        } else {
            ""
        };
        say!("Note: {}{why}.", rounds.text);
    }
    say_left_out(&warned, provider);
    say!(
        "`kiln db restore {name} {}{}` loads it back.",
        output.display(),
        database.map(|d| format!(" {d}")).unwrap_or_default()
    );
    Ok(output)
}

/// A database replaced by `file` (a snapshot rolled back, ADR 0079): dropped, made empty,
/// then loaded. The caller has asked.
pub(crate) fn replace(
    _filling: &crate::loading::Filling,
    name: &str,
    database: &str,
    file: &Path,
) -> Result<(), String> {
    strict_name(database)?;
    let (record, provider, dirs) = running(name)?;
    // Readable before anything is dropped.
    File::open(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let mark = crate::worktree_db::mark(&crate::worktree_db::Database {
        on: name.to_owned(),
        name: database.to_owned(),
    });
    provider
        .drop_database(&dirs, &record.ports, database)
        .ok_or_else(|| format!("{} has no databases", provider.display_name()))?
        .map_err(|e| format!("cannot empty {database}: {e}"))?;
    let loaded = load(name, file, Some(database));
    // Made again by Kiln, it is still whose it was.
    crate::worktree_db::replaced(name, database, mark.as_deref())?;
    loaded
}

/// `from` copied into `to`, a database just made on the same server, through `file`, which is
/// gone again afterwards (ADR 0098). `from` is only read.
pub(crate) fn copy_within(
    server: &kiln_services::copy::Endpoint<'_>,
    from: &str,
    to: &str,
    file: &Path,
) -> Result<(), String> {
    let cannot = |e: std::io::Error| format!("cannot write {}: {e}", file.display());
    let through = || {
        let out = File::create_new(file).map_err(cannot)?;
        let warned = run(&server.dump(from)?, None, Stdio::from(out))?;
        say_left_out(&warned, server.provider);
        let dump = File::open(file).map_err(cannot)?;
        let input: Box<dyn Read + Send> = if matches!(server.provider.kind(), "mysql" | "mariadb") {
            // Under another name, it must not reach the database that has its own (I-123).
            Box::new(kiln_migrate::rewrite::Portable::renamed(BufReader::new(
                dump,
            )))
        } else {
            Box::new(dump)
        };
        run(&server.load(to)?, Some(input), Stdio::null()).map(|_| ())
    };
    let result = through();
    let _ = std::fs::remove_file(file);
    result
}

/// What a dump would be loaded over: `database` if it holds anything, or without one, every
/// database the server has.
fn in_the_way(name: &str, database: Option<&str>) -> Result<Vec<String>, String> {
    let (record, provider, dirs) = running(name)?;
    let Some(all) = provider.list_databases(&dirs, &record.ports) else {
        return Ok(Vec::new());
    };
    // Of the size, only MySQL's and MariaDB's zero says "empty": a new PostgreSQL database
    // already takes 7 MB.
    Ok(all?
        .into_iter()
        .filter(|(db, bytes)| database.is_none_or(|d| d.eq_ignore_ascii_case(db)) && *bytes > 0)
        .map(|(db, _)| db)
        .collect())
}

/// Whether the server has `database`, or can't say.
pub(crate) fn has(name: &str, database: &str) -> bool {
    let listed = running(name)
        .ok()
        .and_then(|(record, provider, dirs)| provider.list_databases(&dirs, &record.ports)?.ok());
    let exact = crate::loading::exact(name);
    listed.is_none_or(|all| {
        all.iter()
            .any(|(db, _)| db == database || !exact && db.eq_ignore_ascii_case(database))
    })
}

/// `kiln db restore <instance> <file> [database] [--yes]`: into `database` (made if missing),
/// or into the server for a dump of every database.
///
/// A dump drops each table it holds before it makes it, so loading one over a database asks
/// first and keeps a snapshot, which goes back if the file doesn't load (I-116).
pub fn restore(name: &str, file: &Path, database: Option<&str>, yes: bool) -> Result<(), String> {
    check_name(database)?;
    // Readable before anything is asked.
    File::open(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    if database.is_none() {
        refuse_existing(name, file)?;
    }
    let over = in_the_way(name, database)?;
    // A preview event, not only words: without one the app takes it that nothing changes.
    if crate::out::json() {
        crate::out::preview(&kiln_ops::Preview {
            summary: format!("Load {} into {name}", file.display()),
            changes: vec![kiln_ops::Change {
                target: database.unwrap_or("every database in the file").to_owned(),
                before: (!over.is_empty()).then(|| format!("what {} holds now", over.join(", "))),
                after: Some("each table in the file, as the file has it".into()),
            }],
        });
    }
    match (database, over.is_empty()) {
        (_, true) => {}
        (Some(db), false) => say!(
            "{db} on {name} already holds data. Loading {} replaces every table the file has. Kiln keeps a snapshot of {db} first.",
            file.display()
        ),
        (None, false) => say!(
            "{name} has {}. Loading {} replaces those the file has, and Kiln keeps no snapshot of them.",
            over.join(", "),
            file.display()
        ),
    }
    let rounded = database
        .filter(|_| !over.is_empty())
        .and_then(|db| rounds_on(name, db));
    if let Some(rounded) = &rounded {
        say!("{}", rounded.before());
    }
    // With --json always, new database or not: a preview (ADR 0053 §4) must change nothing.
    if !yes && (crate::out::json() || !over.is_empty()) {
        if !crate::out::json() && !std::io::stdin().is_terminal() {
            return Err(
                "nothing was loaded: pass --yes to load over a database without being asked".into(),
            );
        }
        if !crate::apply::confirm("Load it?") {
            say!("Nothing was changed.");
            return Ok(());
        }
    }
    let what = format!("the loading of {}", file.display());
    let Some(db) = database else {
        let filling = crate::loading::begin(name, None, &what, None)?;
        // What a dump that didn't load has changed on the server, nobody can tell.
        load(name, file, None)?;
        filling.done();
        return Ok(());
    };
    if over.is_empty() {
        let new = !has(name, db);
        let filling = crate::loading::begin(name, Some(db), &what, None)?;
        let loaded = load(name, file, database);
        match &loaded {
            Ok(()) if new => filling.replaced()?,
            Ok(()) => over_a_part(filling, db),
            // What is there now is a part, unless nothing was made.
            Err(_) if has(name, db) => {}
            Err(_) => {
                filling.put_back();
            }
        }
        return loaded;
    }
    let before = crate::snapshot::before_restore(name, db).map_err(|e| {
        format!("couldn't keep a snapshot of {db} first, so nothing was loaded: {e}")
    })?;
    say!("Kept a snapshot of {db} first: {}.", before.display());
    let filling = crate::loading::begin(name, Some(db), &what, Some(&before))?;
    let Err(e) = load(name, file, database) else {
        over_a_part(filling, db);
        return Ok(());
    };
    Err(match replace(&filling, name, db, &before) {
        Ok(()) => {
            filling.put_back();
            format!(
                "{} couldn't be loaded, so {db} {}: {e}",
                file.display(),
                as_before(rounded.as_ref())
            )
        }
        Err(again) => format!(
            "{} couldn't be loaded, and {db} couldn't be put back either; what it held is in {}: {e}\n{again}",
            file.display(),
            before.display()
        ),
    })
}

/// A file was loaded over a database: it replaces the tables it has. If the database was only a part
/// before, others may still be missing.
fn over_a_part(filling: crate::loading::Filling, database: &str) {
    if filling.put_back() {
        crate::out::warning(&format!(
            "{database} may still lack tables this file doesn't have, as an earlier load of it was cut off: `kiln db list` says what to do."
        ));
    }
}

/// `part` gets the name `to`, if nothing has it.
fn named(part: &Path, to: &Path) -> std::io::Result<bool> {
    // Another name for the same file is made only where there is none, whoever comes in between.
    match std::fs::hard_link(part, to) {
        Ok(()) => {
            let _ = std::fs::remove_file(part);
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        // Not every file system has them, such as a USB stick's.
        Err(_) if to.try_exists()? => Ok(false),
        Err(_) => kiln_sys::rename_replace(part, to).map(|()| true),
    }
}

/// Whether the dump in `file` ends as the dump tools end one that is whole.
pub(crate) fn ends_well(file: &Path) -> std::io::Result<bool> {
    use std::io::{Seek, SeekFrom};
    let mut dump = File::open(file)?;
    let end = dump.metadata()?.len();
    dump.seek(SeekFrom::Start(end.saturating_sub(4096)))?;
    let mut tail = Vec::new();
    dump.read_to_end(&mut tail)?;
    Ok(tail.split(|b| *b == b'\n').any(|line| {
        line.starts_with(b"-- Dump completed")
            || line.starts_with(b"-- PostgreSQL database dump complete")
    }))
}

/// A dump of a whole `PostgreSQL` makes each of its databases and replaces none: it would stop at the
/// first one the server has, with the ones before it made.
fn refuse_existing(name: &str, file: &Path) -> Result<(), String> {
    let (record, provider, dirs) = running(name)?;
    if record.kind != "postgres" {
        return Ok(());
    }
    let there = provider
        .list_databases(&dirs, &record.ports)
        .unwrap_or(Ok(Vec::new()))?;
    let made: Vec<Vec<u8>> = there
        .iter()
        .flat_map(|(db, _)| {
            [
                format!("CREATE DATABASE {db} "),
                format!("CREATE DATABASE \"{}\" ", db.replace('"', "\"\"")),
            ]
        })
        .map(String::into_bytes)
        .collect();
    let mut dump = BufReader::new(
        File::open(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?,
    );
    let mut line = Vec::new();
    let mut both = Vec::new();
    while dump
        .read_until(b'\n', &mut line)
        .map_err(|e| format!("cannot read {}: {e}", file.display()))?
        > 0
    {
        if let Some(at) = made.iter().position(|m| line.starts_with(m)) {
            both.push(there[at / 2].0.clone());
        }
        line.clear();
    }
    if both.is_empty() {
        return Ok(());
    }
    Err(format!(
        "{name} has {} already, and a dump of a whole PostgreSQL replaces no database. Nothing was loaded. Delete it first (`kiln db drop {name} {}`, which keeps a snapshot), or load the file into a server without it",
        both.join(", "),
        both[0]
    ))
}

/// A dump of a whole `PostgreSQL` without the statement that makes `user`: every server has the one it
/// was set up with, and Kiln stops at the first error (I-197). What the dump gives that user stays.
fn without_own_role(
    dump: impl Read + Send + 'static,
    user: &str,
) -> std::io::Result<Box<dyn Read + Send>> {
    let mut dump = BufReader::new(dump);
    let mut header = Vec::new();
    let own = [
        format!("CREATE ROLE {user};"),
        format!("CREATE ROLE \"{user}\";"),
    ];
    loop {
        let mut line = Vec::new();
        if dump.read_until(b'\n', &mut line)? == 0 || line.starts_with(b"\\connect") {
            header.extend(line);
            break;
        }
        if !own.iter().any(|o| line.trim_ascii_end() == o.as_bytes()) {
            header.extend(line);
        }
    }
    Ok(Box::new(std::io::Cursor::new(header).chain(dump)))
}

/// Loads `file`, over what is there: the caller has asked and kept what was there.
fn load(name: &str, file: &Path, database: Option<&str>) -> Result<(), String> {
    let (record, provider, dirs) = running(name)?;
    let unreadable = |e: std::io::Error| format!("cannot read {}: {e}", file.display());
    let input = File::open(file).map_err(unreadable)?;
    let input: Box<dyn Read + Send> = if matches!(provider.kind(), "mysql" | "mariadb") {
        let input = without_gtids(input).map_err(unreadable)?;
        // Loaded under another name, it must not change the database that has its own (I-123).
        Box::new(kiln_migrate::rewrite::Portable::renamed(BufReader::new(
            input,
        )))
    } else if database.is_none() {
        without_own_role(input, dirs.user_or("postgres")).map_err(unreadable)?
    } else {
        Box::new(input)
    };
    let launch = provider
        .restore(&dirs, &record.ports, database)
        .ok_or_else(|| format!("{} has no restore in Kiln", provider.display_name()))?;
    if let Some(db) = database {
        match provider.create_database(&dirs, &record.ports, db) {
            Some(Ok(true)) => say!("Created the database {db} on {name}."),
            Some(Ok(false)) | None => {}
            Some(Err(e)) => return Err(format!("cannot make the database {db}: {e}")),
        }
    }
    run(&launch, Some(input), Stdio::null())?;
    say!(
        "Loaded {} into {name}{}.",
        file.display(),
        database.map(|d| format!(" ({d})")).unwrap_or_default()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_postgres_dump_loads_without_the_user_every_server_has() {
        let dump = "CREATE ROLE app;\r\nCREATE ROLE postgres;\r\nALTER ROLE postgres WITH LOGIN;\r\n\\connect shop\r\nCREATE ROLE postgres;\r\n";
        let mut out = String::new();
        without_own_role(dump.as_bytes(), "postgres")
            .unwrap()
            .read_to_string(&mut out)
            .unwrap();
        assert_eq!(
            out,
            dump.replacen("CREATE ROLE postgres;\r\n", "", 1),
            "the one in a database's data stays"
        );
    }

    #[test]
    fn a_dump_loads_without_the_transaction_numbers_of_the_server_it_came_from() {
        let clean = |dump: &'static str| {
            let mut out = String::new();
            without_gtids(dump.as_bytes())
                .unwrap()
                .read_to_string(&mut out)
                .unwrap();
            out
        };
        // As MySQL 9.7's mysqldump writes it, with a second server's numbers on a line more.
        let head = "-- MySQL dump\nSET @@SESSION.SQL_LOG_BIN= 0;\n";
        let gtids = "SET @@GLOBAL.GTID_PURGED=/*!80000 '+'*/ 'add529f5-fd56:1-369,\nbee529f5-fd56:1-2';\r\n";
        let body = "\nDROP TABLE IF EXISTS `t`;\nINSERT INTO `t` VALUES ('\nSET @@GLOBAL.GTID_PURGED=kept');\n";
        let dump: &'static str = Box::leak(format!("{head}{gtids}{body}").into_boxed_str());
        assert_eq!(clean(dump), format!("{head}{body}"));
        // Nothing to leave out, no newline at the end, nothing at all: as they are.
        assert_eq!(clean("CREATE TABLE t (v int);"), "CREATE TABLE t (v int);");
        assert_eq!(clean(""), "");
    }

    #[test]
    fn names_put_into_sql_are_strict() {
        assert!(strict_name("shop").is_ok());
        assert!(strict_name("shop_test-2").is_ok());
        assert!(strict_name("").is_err());
        assert!(strict_name("-x").is_err());
        assert!(strict_name("a`; DROP").is_err());
        assert!(strict_name("a\"b").is_err());
        assert!(strict_name(&"a".repeat(65)).is_err());
    }

    #[test]
    fn names_that_look_like_options_are_refused() {
        assert!(check_name(None).is_ok());
        assert!(check_name(Some("shop")).is_ok());
        assert!(check_name(Some("--all-databases")).is_err());
        assert!(check_name(Some("")).is_err());
    }

    #[test]
    fn a_dump_is_named_after_the_instance_and_database() {
        let path = default_output("mysql-8.4", Some("shop")).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("mysql-8.4-shop-2"), "{name}");
        assert_eq!(path.extension().and_then(|e| e.to_str()), Some("sql"));
        let all = default_output("postgres-18", None).unwrap();
        assert!(all.to_string_lossy().contains("postgres-18-all-"));
    }
}
