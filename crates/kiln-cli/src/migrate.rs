//! `kiln migrate` ([ADR 0097]): the database servers other tools run on this PC, and copying
//! databases from one of them into one of Kiln's.
//!
//! A copy is dumped by the source's own tool to a file, loaded into a database Kiln has just
//! made, then dumped again and compared, row by row. The source is only ever read. A database
//! that is already there is never written to; the one exception is Kiln's own copy that never
//! finished, which a [`Note`] tells apart.
//!
//! [ADR 0097]: ../../../docs/adr/0097-copying-databases.md

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufReader, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use kiln_migrate::Engine;
use kiln_migrate::contents::{self, Contents};
use kiln_migrate::plan::{self, Database, Fit, Server, Target};
use kiln_migrate::rewrite::{Changes, Portable};
use kiln_services::copy::{Defaults, Endpoint};
use kiln_services::{InstanceDirs, Launch, ServiceProvider};
use kiln_state::ServiceRecord;
use serde_json::{Value, json};

use crate::uninstall::mb;

/// Kiln's folder for dumps on their way and notes of unfinished copies.
fn folder() -> Result<PathBuf, String> {
    let dir = kiln_state::default_local_dir()
        .ok_or("cannot determine Kiln's data folder")?
        .join("migrations");
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    Ok(dir)
}

/// A server and how Kiln's tools reach it.
struct Side {
    record: ServiceRecord,
    provider: &'static dyn ServiceProvider,
    dirs: InstanceDirs,
}

impl Side {
    fn open(name: &str) -> Result<Self, String> {
        let (record, provider, dirs) = crate::dump::running(name)?;
        Ok(Self {
            record,
            provider,
            dirs,
        })
    }

    fn endpoint(&self) -> Endpoint<'_> {
        Endpoint {
            provider: self.provider,
            dirs: &self.dirs,
            ports: &self.record.ports,
        }
    }

    fn name(&self) -> &str {
        &self.record.name
    }

    fn server(&self) -> Result<Server, String> {
        self.endpoint().server().map_err(|e| {
            format!(
                "{} doesn't answer Kiln: {e}{}",
                self.name(),
                crate::external::login_hint(&e)
            )
        })
    }

    /// What tells `database` from another one of that name.
    fn mark(&self, database: &str) -> Option<String> {
        mark_of(&self.record, &self.endpoint(), &self.dirs, database)
    }
}

/// [`Endpoint::mark`], with the data folder where Kiln has it.
fn mark_of(
    record: &ServiceRecord,
    server: &Endpoint<'_>,
    dirs: &InstanceDirs,
    database: &str,
) -> Option<String> {
    let data = (record.version != crate::external::VERSION).then_some(dirs.data.as_path());
    server.mark(database, data)
}

/// Refuses a copy from a server to itself under two names (I-181): Kiln would write into the
/// one it promised to leave alone, and find it "the same". Each comes with its name and what it
/// answered when asked which server it is.
fn apart(
    source: (&str, Result<String, String>),
    dest: (&str, Result<String, String>),
) -> Result<(), String> {
    let identity = |(name, answer): (&str, Result<String, String>)| {
        answer
            .and_then(|a| {
                if a.is_empty() {
                    Err("it didn't say which server it is".to_owned())
                } else {
                    Ok(a)
                }
            })
            .map_err(|e| {
                format!("Kiln can't tell which server {name} is, so nothing is copied: {e}")
            })
    };
    let (from, to) = (source.0, dest.0);
    if identity(source)? == identity(dest)? {
        return Err(format!(
            "{from} and {to} are the same server under two names: nothing to copy"
        ));
    }
    Ok(())
}

/// The file that says Kiln started making a database as a copy and hasn't finished. It is
/// locked for as long as that `kiln` runs, so another one can tell "being copied" from "left
/// behind". It holds the database's mark: one of that name made since is someone else's (I-184).
/// Redis's and `MongoDB`'s have none, and are told by what is in them (ADR 0113).
pub(crate) struct Note {
    path: PathBuf,
    /// Held for its lock, which also keeps it from being read by its path meanwhile.
    file: File,
    /// The mark of the database it is about: the one left behind, then the one this `kiln` made.
    mark: Option<String>,
}

impl Note {
    pub(crate) fn path(dir: &Path, to: &str, database: &str) -> PathBuf {
        dir.join(format!("{to}--{}.unfinished", database.to_lowercase()))
    }

    /// # Errors
    /// Another `kiln` is copying into this database now.
    pub(crate) fn take(dir: &Path, to: &str, database: &str) -> Result<Self, String> {
        let path = Self::path(dir, to, database);
        let mut file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        // One that only looks at the note has it for a moment.
        let locked = (0..10).any(|_| {
            file.try_lock().is_ok() || {
                std::thread::sleep(Duration::from_millis(30));
                false
            }
        });
        if !locked {
            return Err(format!("another copy into {database} on {to} is running"));
        }
        let mark = marked(&mut file);
        Ok(Self { path, file, mark })
    }

    /// Notes that `database`, just made, is the one this is about.
    fn made(&mut self, mark: Option<String>) -> Result<(), String> {
        let write = |file: &mut File| {
            file.set_len(0)?;
            file.rewind()?;
            file.write_all(mark.as_deref().unwrap_or_default().as_bytes())?;
            file.sync_all()
        };
        let written = write(&mut self.file);
        self.mark = mark;
        written.map_err(|e| format!("cannot write {}: {e}", self.path.display()))
    }

    /// What the note at `path` says.
    fn read(path: &Path) -> Noted {
        let mut file = match File::options().read(true).write(true).open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Noted::Nothing,
            Err(_) => return Noted::Unclear,
        };
        // Shared: two that only look aren't in each other's way.
        if file.try_lock_shared().is_err() {
            return Noted::Running;
        }
        match marked(&mut file) {
            Some(mark) => Noted::Of(mark),
            None => Noted::Unclear,
        }
    }

    /// Whether a copy into `database` was begun and not finished, for the kinds whose databases have
    /// no mark: what is in it then says whether it still is Kiln's.
    ///
    /// # Errors
    /// Another `kiln` is copying into it now.
    pub(crate) fn begun(dir: &Path, to: &str, database: &str) -> Result<bool, String> {
        match Self::read(&Self::path(dir, to, database)) {
            Noted::Nothing => Ok(false),
            Noted::Of(_) | Noted::Unclear => Ok(true),
            Noted::Running => Err(format!("another copy into {database} on {to} is running")),
        }
    }

    /// The database is whole, or gone: nothing is left unfinished.
    pub(crate) fn done(self) {
        let _ = self.file.unlock();
        drop(self.file);
        let _ = std::fs::remove_file(&self.path);
    }
}

/// The mark in a note; None when it has none, as one of Kiln 0.1.6.
fn marked(note: &mut File) -> Option<String> {
    let mut mark = String::new();
    note.read_to_string(&mut mark).ok()?;
    (!mark.is_empty()).then_some(mark)
}

/// What is known of an unfinished copy of a name.
#[derive(Debug, PartialEq, Eq)]
enum Noted {
    Nothing,
    /// Another `kiln` is making it now.
    Running,
    /// It was the database with this mark.
    Of(String),
    /// There was one, but not which.
    Unclear,
}

/// A service is gone from Kiln: one made later under its name has no unfinished copies, and
/// `PostgreSQL` numbers its databases from the start again.
pub(crate) fn forget_service(to: &str) {
    let Ok(dir) = folder() else { return };
    let begins = format!("{to}--");
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(&begins) && name.strip_suffix(".unfinished").is_some() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// A database is gone from Kiln's `to`: if it was a copy that never finished, the next one of
/// that name isn't.
pub(crate) fn forget(to: &str, database: &str) {
    if let Ok(dir) = folder() {
        let _ = std::fs::remove_file(Note::path(&dir, to, database));
    }
}

/// Whether `database` on Kiln's `to` is a copy of Kiln's that never finished, for the app: the next
/// copy of that name replaces it, so it isn't in the way.
pub(crate) fn unfinished(
    record: &ServiceRecord,
    server: &Endpoint<'_>,
    dirs: &InstanceDirs,
    database: &str,
) -> bool {
    let Ok(dir) = folder() else { return false };
    match Note::read(&Note::path(&dir, &record.name, database)) {
        Noted::Nothing | Noted::Unclear => false,
        Noted::Running => true,
        Noted::Of(mark) => mark_of(record, server, dirs, database) == Some(mark),
    }
}

/// [`unfinished`], for the kinds whose databases have no mark: there is a note, and the copy looks at
/// what is there before it goes on.
pub(crate) fn noted_unfinished(to: &str, database: &str) -> bool {
    folder().is_ok_and(|dir| Note::read(&Note::path(&dir, to, database)) != Noted::Nothing)
}

/// The names `--as` gives the copies: `--as <name>` for the one database named, or
/// `--as <database>=<name>`, as often as needed.
fn renames(names: &[String], given: &[String]) -> Result<BTreeMap<String, String>, String> {
    let mut all = BTreeMap::new();
    for text in given {
        // The copy's name can't have a `=` in it, so the last one ends the database's.
        let (database, name) = match (text.rsplit_once('='), names) {
            (Some((database, name)), _) => (database, name),
            (None, [one]) => (one.as_str(), text.as_str()),
            (None, _) => {
                return Err(format!(
                    "--as {text} names the copy of one database: name that database too, or write --as <database>={text}"
                ));
            }
        };
        if !names.is_empty() && !names.iter().any(|n| n == database) {
            return Err(format!(
                "--as {text}: {database} isn't one of the databases to copy"
            ));
        }
        if all.insert(database.to_owned(), name.to_owned()).is_some() {
            return Err(format!("--as gives {database} two names"));
        }
    }
    Ok(all)
}

/// How much is in a database, in what its kind of server keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum What {
    Tables(usize),
    /// Redis.
    Keys(u64),
    /// `MongoDB`.
    Collections(usize),
}

impl What {
    fn words(self) -> String {
        match self {
            Self::Tables(n) => format!("{n} table(s)"),
            Self::Keys(n) => format!("{n} key(s)"),
            Self::Collections(n) => format!("{n} collection(s)"),
        }
    }
}

/// One database to copy, and what was found out about it.
pub(crate) struct Item {
    pub database: Database,
    pub defaults: Defaults,
    pub what: What,
    /// Its name on the destination.
    pub to: String,
    pub target: Target,
    pub fit: Fit,
}

impl Item {
    /// Its name as people read it: a number alone says too little.
    fn called(&self) -> String {
        match self.what {
            What::Tables(_) | What::Collections(_) => self.database.name.clone(),
            What::Keys(_) => format!("database {}", self.database.name),
        }
    }

    /// Where its copy is, for the app: `waiting`, `reading`, `loading`, `checking`, then what
    /// [`say_outcome`] reports.
    fn reached(&self, state: &str) {
        crate::out::item(&json!({
            "database": self.database.name,
            "to": self.to,
            "bytes": self.database.bytes,
            "state": state,
        }));
    }

    /// A step of its copy begins: the state for the app's row, the words for its log.
    pub(crate) fn begins(&self, state: &str, words: &str) {
        self.reached(state);
        crate::out::step(words);
    }

    /// What the plan says of it, for the app.
    fn plan(&self) -> Value {
        let state = if !self.fit.blockers.is_empty() {
            "blocked"
        } else if self.target == Target::Unfinished {
            "replaces"
        } else {
            "ready"
        };
        let mut plan = json!({
            "database": self.database.name,
            "to": self.to,
            "bytes": self.database.bytes,
            "tables": self.database.tables.len(),
            "state": state,
            "why": self.fit.blockers,
            "notes": self.fit.notes,
        });
        match self.what {
            What::Tables(_) => {}
            What::Keys(n) => plan["keys"] = n.into(),
            What::Collections(n) => {
                plan["tables"] = 0.into();
                plan["collections"] = n.into();
            }
        }
        plan
    }

    /// The report of one that can't be copied.
    fn skipped(&self) -> Value {
        self.left_out(&self.fit.blockers)
    }

    /// The report of one that wasn't tried.
    fn left_out(&self, why: &[String]) -> Value {
        json!({"database": self.database.name, "to": self.to, "state": "skipped", "why": why})
    }
}

/// How a copy ended.
pub(crate) enum Outcome {
    /// What is the same on both sides, and how many of each: tables and rows.
    Verified(Vec<(&'static str, u64)>),
    /// Loaded without an error, but not the same when compared; the file it came from, if there
    /// was one.
    Different(Vec<String>, Option<PathBuf>),
    Failed(String),
}

/// The two servers of a copy, and how it is done between them.
enum Pair {
    /// Through a dump that the source's own tool writes.
    Sql(Box<(Side, Side)>, Server),
    /// Key by key.
    Redis(Box<(crate::migrate_redis::Server, crate::migrate_redis::Server)>),
    /// Through a dump in a folder, by `MongoDB`'s own tools.
    Mongo(Box<(crate::migrate_mongo::Server, crate::migrate_mongo::Server)>),
}

/// The two servers as people read them, and what is known of the pair.
struct Between {
    source: String,
    destination: String,
    fit: Fit,
}

impl Pair {
    /// # Errors
    /// One doesn't answer, or nothing can go from one to the other.
    fn open(from: &str, to: &str) -> Result<(Self, Between), String> {
        let (mut source, dest) = (Side::open(from)?, Side::open(to)?);
        let kinds = (source.record.kind.as_str(), dest.record.kind.as_str());
        if kinds == ("redis", "redis") {
            use crate::migrate_redis::{name_of, open};
            let mut theirs = open(&source.record, &source.dirs)?;
            let ours = open(&dest.record, &dest.dirs)?;
            apart((from, Ok(theirs.run.clone())), (to, Ok(ours.run.clone())))?;
            let mut fit = Fit::default();
            let functions = theirs.functions();
            if functions > 0 {
                fit.notes.push(format!(
                    "its {functions} function librar(ies) belong to the server and aren't copied"
                ));
            }
            let between = Between {
                source: name_of(&theirs),
                destination: name_of(&ours),
                fit,
            };
            return Ok((Self::Redis(Box::new((theirs, ours))), between));
        }
        if kinds == ("mongodb", "mongodb") {
            use crate::migrate_mongo::{fit, open};
            let theirs = open(&source.record, &source.dirs)?;
            let ours = open(&dest.record, &dest.dirs)?;
            apart(
                (from, Ok(theirs.has.run.clone())),
                (to, Ok(ours.has.run.clone())),
            )?;
            let between = Between {
                source: theirs.is(),
                destination: ours.is(),
                fit: fit(&theirs, &ours)?,
            };
            return Ok((Self::Mongo(Box::new((theirs, ours))), between));
        }
        let not_sql = |kind| matches!(kind, "redis" | "mongodb");
        if not_sql(kinds.0) || not_sql(kinds.1) {
            return Err(format!(
                "{} and {} don't read each other's databases",
                source.provider.display_name(),
                dest.provider.display_name()
            ));
        }
        let (source_is, dest_is) = (source.server()?, dest.server()?);
        apart(
            (from, source.endpoint().identity()),
            (to, dest.endpoint().identity()),
        )?;
        let fit = plan::servers(&source_is, &dest_is);
        if let Some(why) = fit.blockers.first() {
            return Err(why.clone());
        }
        if source.record.kind == "postgres" {
            // pg_dump reads its own version and older ones, and its file loads into its own
            // version: the destination's fits both.
            source.dirs.bin.clone_from(&dest.dirs.bin);
        }
        let between = Between {
            source: source_is.name(),
            destination: dest_is.name(),
            fit,
        };
        Ok((Self::Sql(Box::new((source, dest)), dest_is), between))
    }

    fn plan(
        &mut self,
        servers: (&str, &str),
        names: &[String],
        rename: &BTreeMap<String, String>,
        dir: &Path,
    ) -> Result<Vec<Item>, String> {
        match self {
            Self::Sql(sides, dest_is) => {
                plan_items(&sides.0, &sides.1, dest_is, names, rename, dir)
            }
            Self::Redis(all) => {
                let (source, dest) = &mut **all;
                crate::migrate_redis::plan((source, dest), servers, names, rename, dir)
            }
            Self::Mongo(two) => crate::migrate_mongo::plan((&two.0, &two.1), names, rename, dir),
        }
    }

    /// Copies one database: how it ended, and what is worth knowing of the copy. Redis changes
    /// nothing on the way that would have to be said.
    fn copy(
        &mut self,
        item: &Item,
        (dir, to): (&Path, &str),
        keep_dump: bool,
    ) -> (Outcome, Vec<String>) {
        let mut notes = Vec::new();
        let ended = match self {
            Self::Sql(sides, _) => return copy(&sides.0, &sides.1, item, dir, keep_dump),
            Self::Redis(all) => {
                let (source, dest) = &mut **all;
                crate::migrate_redis::copy((source, dest), item, (to, dir))
            }
            Self::Mongo(two) => {
                let ended = crate::migrate_mongo::copy(&two.0, &two.1, item, dir, keep_dump);
                if ended.is_ok() {
                    notes.push(crate::migrate_mongo::unwatched(&two.0));
                }
                ended
            }
        };
        (ended.unwrap_or_else(Outcome::Failed), notes)
    }
}

/// `kiln migrate databases <from> <to> [database…] [--as [database=]<name>]`.
pub fn databases(
    from: &str,
    to: &str,
    names: &[String],
    rename: &[String],
    keep_dumps: bool,
    yes: bool,
) -> Result<(), String> {
    if from == to {
        return Err("the two servers are the same one".into());
    }
    crate::external::refuse(to, "copy databases into")?;
    let rename = renames(names, rename)?;
    let (mut pair, between) = Pair::open(from, to)?;

    let dir = folder()?;
    let items = pair.plan((from, to), names, &rename, &dir)?;
    if items.is_empty() {
        say!("{from} has no databases to copy.");
        return Ok(());
    }
    show_plan(from, to, &between, &items);
    // The plan is the answer when it stops here: at the question, or with nothing to copy.
    crate::out::data(json!({
        "from": from,
        "to": to,
        "source": between.source,
        "destination": between.destination,
        "notes": between.fit.notes,
        "databases": items.iter().map(Item::plan).collect::<Vec<_>>(),
    }));
    let (ready, blocked): (Vec<Item>, Vec<Item>) =
        items.into_iter().partition(|i| i.fit.blockers.is_empty());
    if ready.is_empty() {
        return Err("none of them can be copied as it is".into());
    }
    let question = match ready.as_slice() {
        [one] => format!("Copy {} into {to}?", one.called()),
        many => format!("Copy these {} databases into {to}?", many.len()),
    };
    if !yes && !crate::apply::confirm(&question) {
        say!("Nothing was changed.");
        return Ok(());
    }

    crate::stop::listen();
    let users = crate::service::record_of(&crate::web::open_store()?, from)
        .map(|record| crate::service::database_users(&record))
        .unwrap_or_default();
    let mut report = Vec::new();
    let mut unwell = 0;
    for item in &ready {
        item.reached("waiting");
    }
    for item in &blocked {
        crate::out::item(&item.skipped());
    }
    for item in &ready {
        if crate::stop::asked() {
            unwell += 1;
            let left = item.left_out(&[crate::stop::WHY.to_owned()]);
            crate::out::item(&left);
            report.push(left);
            continue;
        }
        let (outcome, notes) = pair.copy(item, (&dir, to), keep_dumps);
        if !matches!(outcome, Outcome::Verified(_)) {
            unwell += 1;
        }
        let sites = users.get(&item.database.name).cloned().unwrap_or_default();
        let mut ended = say_outcome(item, (from, to), &outcome, &sites);
        for note in &notes {
            say!("  Note: {note}.");
        }
        ended["notes"] = json!(notes);
        crate::out::item(&ended);
        report.push(ended);
    }
    // One the user named and Kiln couldn't copy is a failure; one of "all of them" was said.
    if !names.is_empty() {
        unwell += blocked.len();
    }
    report.extend(blocked.iter().map(Item::skipped));
    crate::out::data(json!({"from": from, "to": to, "databases": report}));
    if crate::stop::asked() {
        return Err(format!(
            "stopped, as you asked: what was copied before stays, and {from} is as it was"
        ));
    }
    if unwell > 0 {
        return Err(format!(
            "{unwell} of {} not copied and verified; {from} is as it was",
            ready.len() + if names.is_empty() { 0 } else { blocked.len() }
        ));
    }
    say!("{from} is as it was: Kiln only read from it.");
    Ok(())
}

/// Why a copy can't have a name that `dest` has a database of, by the note there is of one.
fn why_taken(noted: &Noted, dest: &str, to: &str) -> String {
    match noted {
        Noted::Running => format!("another copy into {to} on {dest} is running"),
        Noted::Nothing => format!(
            "{dest} already has a database called {to}, which Kiln won't replace: copy it under another name (--as), or drop that one first"
        ),
        Noted::Of(_) | Noted::Unclear => format!(
            "{dest} already has a database called {to}. A copy of that name was once cut off, but Kiln can't tell that this is it, so it won't replace it: copy it under another name (--as), or `kiln db drop {dest} {to}` if you don't need it"
        ),
    }
}

/// What is known of each database before anything is made.
fn plan_items(
    source: &Side,
    dest: &Side,
    dest_is: &Server,
    names: &[String],
    rename: &BTreeMap<String, String>,
    dir: &Path,
) -> Result<Vec<Item>, String> {
    let list = |side: &Side| {
        side.provider
            .list_databases(&side.dirs, &side.record.ports)
            .ok_or_else(|| format!("{} has no databases", side.provider.display_name()))?
            .map(|all| all.into_iter().map(|(name, _)| name).collect::<Vec<_>>())
    };
    let there = list(source)?;
    if let Some(unknown) = names.iter().find(|n| !there.contains(n)) {
        return Err(format!(
            "{} has no database called {unknown} (see `kiln db list {}`)",
            source.name(),
            source.name()
        ));
    }
    if let Some(unknown) = rename.keys().find(|n| !there.contains(n)) {
        return Err(format!(
            "--as names {unknown}, which {} doesn't have",
            source.name()
        ));
    }
    let taken: BTreeSet<String> = list(dest)?.iter().map(|n| n.to_lowercase()).collect();
    let wanted = if names.is_empty() { &there } else { names };

    let mut items = Vec::new();
    // The names given out so far: servers here don't tell `Shop` from `shop`.
    let mut given = BTreeSet::new();
    for name in wanted {
        let to = rename.get(name).unwrap_or(name).to_owned();
        let (mut database, defaults) = match source.endpoint().database(name) {
            Ok(found) => found,
            Err(e) => {
                items.push(Item {
                    database: Database {
                        name: name.clone(),
                        ..Database::default()
                    },
                    defaults: Defaults::default(),
                    what: What::Tables(0),
                    to,
                    target: Target::Free,
                    fit: Fit {
                        blockers: vec![e],
                        notes: Vec::new(),
                    },
                });
                continue;
            }
        };
        let missing = dest.endpoint().lacks(&database.needs)?;
        let unchecked = match source.endpoint().rounded(name) {
            Ok(rounded) => {
                database.rounded = rounded;
                None
            }
            Err(e) => Some(e),
        };
        let mut fit = plan::database(&database, &missing, dest_is);
        if let Some(e) = unchecked {
            fit.notes.push(format!(
                "Kiln couldn't check whether its FLOAT values will be rounded: {e}"
            ));
        }
        let is_there = taken.contains(&to.to_lowercase());
        let noted = if is_there {
            Note::read(&Note::path(dir, dest.name(), &to))
        } else {
            Noted::Nothing
        };
        let same = matches!(&noted, Noted::Of(mark) if dest.mark(&to).as_ref() == Some(mark));
        let target = plan::target(is_there, same);
        if let Err(e) = crate::dump::strict_name(&to) {
            fit.blockers
                .push(format!("{e}, and copy it under another name (--as)"));
        } else if target == Target::Taken {
            fit.blockers.push(why_taken(&noted, dest.name(), &to));
        } else if fit.blockers.is_empty() && !given.insert(to.to_lowercase()) {
            fit.blockers.push(format!(
                "another of these databases is to be called {to} too: copy it under another name (--as)"
            ));
        }
        items.push(Item {
            what: What::Tables(database.tables.len()),
            database,
            defaults,
            to,
            target,
            fit,
        });
    }
    Ok(items)
}

fn show_plan(from: &str, to: &str, between: &Between, items: &[Item]) {
    let after = |i: &Item| {
        if let Some(why) = i.fit.blockers.first() {
            return format!("not copied: {why}");
        }
        let mut text = format!("{}, {}", mb(i.database.bytes), i.what.words());
        if i.to != i.database.name {
            text = format!("{text}, as {}", i.to);
        }
        if i.target == Target::Unfinished && !matches!(i.what, What::Keys(_)) {
            text.push_str("; replaces Kiln's own copy that never finished");
        }
        for note in &i.fit.notes {
            text = format!("{text}; note: {note}");
        }
        text
    };
    let summary = format!(
        "Copy databases from {from} ({}, left as it is) into {to} ({}):",
        between.source, between.destination
    );
    if crate::out::json() {
        crate::out::preview(&kiln_ops::Preview {
            summary,
            changes: items
                .iter()
                .map(|i| kiln_ops::Change {
                    target: i.database.name.clone(),
                    before: None,
                    after: Some(after(i)),
                })
                .collect(),
        });
    } else {
        say!("{summary}");
        for i in items {
            say!("  {}: {}", i.called(), after(i));
        }
    }
    for note in &between.fit.notes {
        say!("Note: {note}.");
    }
}

/// Copies one database: how it ended, and what is worth knowing of the copy.
fn copy(
    source: &Side,
    dest: &Side,
    item: &Item,
    dir: &Path,
    keep_dump: bool,
) -> (Outcome, Vec<String>) {
    let mut notes = Vec::new();
    let file = dir.join(format!(
        "{}--{}--{}.sql",
        dest.name(),
        item.to,
        crate::snapshot::stamp_of(time::OffsetDateTime::now_utc())
    ));
    let outcome = copy_through(source, dest, item, dir, &file, &mut notes)
        .unwrap_or_else(|e| Outcome::Failed(e.trim_end().to_owned()));
    // The dump explains a difference. After a failure it's of no use: a retry makes its own.
    if !keep_dump && !matches!(outcome, Outcome::Different(..)) {
        let _ = std::fs::remove_file(&file);
    }
    (outcome, notes)
}

/// Takes away Kiln's own unfinished copy that `note` is about, after a snapshot of it: someone may
/// have used it since.
fn clear_unfinished(dest: &Side, database: &str, note: Note) -> Result<Note, String> {
    // Asked again, now that no other `kiln` can change it.
    let now = dest.mark(database);
    if now.is_none() {
        return Err(format!(
            "Kiln can't tell whether {} on {} is still the unfinished copy, so it left it alone",
            database,
            dest.name()
        ));
    }
    if note.mark != now {
        note.done();
        return Err(format!(
            "{} on {} isn't the unfinished copy it was a moment ago; Kiln left it alone",
            database,
            dest.name()
        ));
    }
    let kept = crate::snapshot::before_replacing(dest.name(), database).map_err(|e| {
        format!(
            "{} on {} is Kiln's own copy that never finished, but no snapshot of it could be kept, so it wasn't replaced: `kiln db drop` it if you don't need it.\n{e}",
            database,
            dest.name()
        )
    })?;
    say!(
        "Kept what was in the unfinished {}: {}.",
        database,
        kept.display()
    );
    drop_copy(dest, database)?;
    Ok(note)
}

fn copy_through(
    source: &Side,
    dest: &Side,
    item: &Item,
    dir: &Path,
    file: &Path,
    notes: &mut Vec<String>,
) -> Result<Outcome, String> {
    let name = &item.database.name;
    let (from, to) = (source.endpoint(), dest.endpoint());
    let engine = kiln_migrate::Engine::of_kind(&source.record.kind).ok_or("not a database")?;
    let dest_engine = kiln_migrate::Engine::of_kind(&dest.record.kind).ok_or("not a database")?;

    // Before anything is made: a source that can't be dumped changes nothing. Neither does one of
    // Kiln's own that lacks a part.
    let reading = crate::loading::to_read(source.name(), Some(name))?;
    crate::loading::whole(source.name(), name)?;
    item.begins("reading", &format!("Reading {name}"));
    dump_to(&from.dump(name)?, file, name, item.database.bytes)?;
    let unreadable = |e: std::io::Error| format!("cannot read {}: {e}", file.display());
    let open = || File::open(file).map(|f| BufReader::with_capacity(1 << 20, Heeding(f)));
    drop(reading);
    let loaded = contents::read(engine, open().map_err(unreadable)?);
    crate::stop::check()?;
    let loaded = loaded.map_err(unreadable)?;
    if !loaded.complete {
        return Err(format!("the dump of {name} ended early"));
    }
    // Again now: one written since the plan is in the dump too.
    let rounding = said_rounded(&item.database.rounded, from.rounded(name));

    // Those of the dump: the source can have got another one since the plan.
    let known = tables_of(loaded.tables.keys());
    let mut note = Note::take(dir, dest.name(), &item.to)?;
    if item.target == Target::Unfinished {
        note = clear_unfinished(dest, &item.to, note)?;
    }
    // Nothing reads it before it is whole. That it was cut off, the note above says.
    let _filling = match crate::loading::to_fill_with_a_copy(dest.name(), &item.to) {
        Ok(turn) => turn,
        Err(e) => {
            note.done();
            return Err(e);
        }
    };
    // Asked again now, by the server itself: one made since the plan isn't Kiln's to fill.
    match to.make(&item.to) {
        Ok(true) => {
            let begun = note.made(dest.mark(&item.to));
            if let Err(e) = begun.and_then(|()| to.set_defaults(&item.to, &item.defaults)) {
                return Err(undo(dest, (&item.to, &known), note, &e));
            }
        }
        Ok(false) => {
            note.done();
            return Err(format!(
                "{} got a database called {} in the meantime; Kiln left it alone",
                dest.name(),
                item.to
            ));
        }
        // Nothing was made: what has that name, if anything, is someone else's (I-185).
        Err(e) => {
            note.done();
            return Err(e);
        }
    }
    let label = format!("Loading {}", item.to);
    item.begins("loading", &label);
    let total = std::fs::metadata(file).map_or(0, |m| m.len());
    let dump = Counted::new(open().map_err(unreadable)?, &label, total);
    let result = to.load(&item.to).and_then(|client| {
        if engine.is_mysql_like() {
            let mut asked = BTreeMap::new();
            let has = |collation: &str| {
                *asked
                    .entry(collation.to_owned())
                    .or_insert_with(|| to.takes_collation(collation))
            };
            let mut portable = Portable::new(BufReader::with_capacity(1 << 20, dump), has);
            if to
                .server()
                .is_ok_and(|s| s.engine == Engine::Mysql && s.major >= 8)
            {
                portable = portable.without_old_modes();
            }
            feed(&client, &mut portable)?;
            Ok(portable.changes())
        } else {
            feed(&client, &mut { dump })?;
            Ok(Changes::default())
        }
    });
    let changes = match result {
        Ok(changes) => changes,
        // What broke off is the stop's doing, whichever program said it first.
        Err(_) if crate::stop::asked() => {
            return Err(undo(dest, (&item.to, &known), note, crate::stop::WHY));
        }
        Err(e) => return Err(undo(dest, (&item.to, &known), note, &e)),
    };
    // From here on the database is whole, whatever the comparison says.
    note.done();
    if let Some(left) = crate::loading::left(dest.name(), &item.to) {
        if let Err(e) = crate::loading::keep_snapshots(&left) {
            notes.push(e);
        }
        crate::loading::forget(dest.name(), Some(&item.to));
    }
    notes.extend(what_changed(&changes, source.name(), dest.name()));

    Ok(compare(dest, dest_engine, item, (&loaded, rounding), file))
}

/// What a dump rounded, for the list of differences: what the plan found and what is found after
/// the dump, together. None when both found nothing.
fn said_rounded(
    planned: &BTreeMap<String, u64>,
    now: Result<BTreeMap<String, u64>, String>,
) -> Option<String> {
    let now = match now {
        Ok(now) => now,
        Err(e) => {
            return Some(format!(
                "Kiln couldn't check whether FLOAT values were rounded: {e}"
            ));
        }
    };
    let mut all = planned.clone();
    for (column, count) in now {
        let most = all.entry(column).or_default();
        *most = (*most).max(count);
    }
    plan::rounded(&all).map(|what| {
        format!(
            "{what} were rounded: the server's own dump tool doesn't write more. If six digits are enough, use the copy as it is; if not, make those columns DOUBLE and copy again"
        )
    })
}

/// What a copy's views, triggers and routines are now that they weren't, for the user.
fn what_changed(changes: &Changes, source: &str, dest: &str) -> Vec<String> {
    let mut notes = Vec::new();
    if changes.collations > 0 {
        notes.push(format!(
            "some views, triggers, routines or events compared text by a collation {dest} lacks; in the copy they use the same character set's unicode_ci"
        ));
    }
    if changes.definers > 0 {
        notes.push(format!(
            "{} view(s), trigger(s), routine(s) or event(s) ran as an account of {source}; in the copy they run as root",
            changes.definers
        ));
    }
    if changes.modes > 0 {
        notes.push(format!(
            "{} trigger(s), routine(s) or event(s) were made with the mode NO_AUTO_CREATE_USER, which {dest} no longer has or needs",
            changes.modes
        ));
    }
    notes
}

/// Reads a copy back from its server, and compares it with what was `loaded` into it, which is in
/// `file`.
fn compare(
    dest: &Side,
    engine: Engine,
    item: &Item,
    (loaded, rounding): (&Contents, Option<String>),
    file: &Path,
) -> Outcome {
    let to = dest.endpoint();
    let total = std::fs::metadata(file).map_or(0, |m| m.len());
    let label = format!("Checking {}", item.to);
    item.begins("checking", &label);
    let copied = to
        .dump(&item.to)
        .and_then(|launch| read_dump(&launch, engine, &label, total));
    match copied {
        Ok(copied) => {
            let mut differences = contents::differences(loaded, &copied);
            // Both were read the same way: what Kiln didn't see in one it didn't in the other.
            // The server's own list says whether it saw every table.
            differences.extend(contents::unseen(&item.database.tables, loaded));
            // Nor does it show in two dumps that both rounded a value (I-180). Said first.
            if let Some(what) = rounding {
                let rest = if differences.is_empty() {
                    ". Everything else is the same"
                } else {
                    ""
                };
                differences.insert(0, format!("{what}{rest}"));
            }
            if differences.is_empty() {
                Outcome::Verified(vec![
                    ("tables", copied.tables.len() as u64),
                    ("rows", copied.rows()),
                ])
            } else {
                Outcome::Different(differences, Some(file.to_owned()))
            }
        }
        Err(_) if crate::stop::asked() => Outcome::Different(
            vec![format!(
                "it wasn't compared with the original: {}",
                crate::stop::WHY
            )],
            Some(file.to_owned()),
        ),
        Err(e) => Outcome::Different(
            vec![format!("Kiln couldn't read the copy back: {e}")],
            Some(file.to_owned()),
        ),
    }
}

fn drop_copy(dest: &Side, database: &str) -> Result<(), String> {
    dest.provider
        .drop_database(&dest.dirs, &dest.record.ports, database)
        .ok_or_else(|| format!("{} has no databases", dest.provider.display_name()))?
}

/// Tables' names to compare: a dump of `PostgreSQL`'s has them in quotes where they need some, its
/// list doesn't, and servers here change capitals.
fn tables_of<'a>(names: impl IntoIterator<Item = &'a String>) -> BTreeSet<String> {
    let bare = |n: &String| n.replace(['"', '`'], "").to_lowercase();
    names.into_iter().map(bare).collect()
}

/// Why a copy that failed isn't taken away, by whether it has tables the original doesn't: only when
/// it is known to have none may it go.
fn why_kept(others: Result<bool, String>, dest: &str, database: &str) -> Option<String> {
    match others {
        Ok(false) => None,
        Ok(true) => Some(format!(
            "Something else made tables in {database} on {dest} meanwhile, so Kiln left it there, unfinished. Copying it again keeps a snapshot of it, and makes it anew."
        )),
        Err(e) => Some(format!(
            "An unfinished {database} is left on {dest}: Kiln couldn't tell what is in it now, so it removed nothing: {e}. Copying it again replaces it."
        )),
    }
}

/// Takes away the database Kiln made for a copy that failed; the error, for the user. If it
/// can't, the note stays, and the next try replaces it. So does one that isn't what Kiln made any
/// more, that has a table the original doesn't have, or of which neither can be told.
fn undo(
    dest: &Side,
    (database, known): (&str, &BTreeSet<String>),
    note: Note,
    error: &str,
) -> String {
    let now = dest.mark(database);
    if note.mark.is_some() && note.mark != now {
        return if now.is_some() {
            note.done();
            format!(
                "{error}\n{database} on {} isn't the one Kiln made for the copy any more, so Kiln left it alone.",
                dest.name()
            )
        } else {
            // The note stays: when the server answers again, the next copy finds it by its mark.
            format!(
                "{error}\nAn unfinished {database} may be left on {}: Kiln couldn't tell what is there now, so it removed nothing. Copying it again replaces it.",
                dest.name()
            )
        };
    }
    let others = dest
        .endpoint()
        .database(database)
        .map(|(found, _)| !tables_of(&found.tables).is_subset(known));
    if let Some(why) = why_kept(others, dest.name(), database) {
        return format!("{error}\n{why}");
    }
    match drop_copy(dest, database) {
        Ok(()) => {
            note.done();
            format!("{error}\nNothing of it was kept on {}.", dest.name())
        }
        Err(e) => format!(
            "{error}\nAn unfinished {database} is left on {}, as it couldn't be removed: {e}. Copying it again replaces it.",
            dest.name()
        ),
    }
}

/// The command that points a site at the copy.
fn switch(item: &Item, to: &str) -> String {
    let same = item.to == item.database.name;
    match item.what {
        _ if same => format!("`kiln env use {to}`"),
        What::Tables(_) => format!("`kiln env use {to} --database {}`", item.to),
        What::Collections(_) => format!(
            "`kiln env use {to}`, and {} for its database's name,",
            item.to
        ),
        What::Keys(_) => format!(
            "`kiln env use {to}`, and {} instead of {} for its REDIS_DB or REDIS_CACHE_DB,",
            item.to, item.database.name
        ),
    }
}

/// Says how a database's copy ended, and returns it for the report.
fn say_outcome(
    item: &Item,
    (from, to): (&str, &str),
    outcome: &Outcome,
    sites: &[String],
) -> Value {
    let name = item.called();
    let mut report = json!({"database": item.database.name, "to": item.to, "sites": sites});
    match outcome {
        Outcome::Verified(found) => {
            // Keys whose time was up are no part of what is the same.
            let same: Vec<String> = found
                .iter()
                .filter(|(what, _)| *what != "expired")
                .map(|(what, n)| format!("{n} {}(s)", what.trim_end_matches('s')))
                .collect();
            say!(
                "{name}: copied and verified: {}, the same on both sides.",
                same.join(", ")
            );
            report["state"] = "verified".into();
            for (what, n) in found {
                report[*what] = (*n).into();
                if *what == "expired" && *n > 0 {
                    say!("  {n} more expired meanwhile, as they would have in {from}.");
                }
            }
            for site in sites {
                // Its .env has one address for every number it uses: this one alone isn't enough.
                let when = match item.what {
                    What::Keys(_) => "once every database it uses there is copied, ",
                    _ => "",
                };
                say!(
                    "  {site} still uses the original: {when}{} in its folder switches it.",
                    switch(item, to)
                );
            }
        }
        Outcome::Different(differences, dump) => {
            say!("{name}: copied, but NOT verified:");
            for d in differences.iter().take(10) {
                say!("  - {d}");
            }
            if differences.len() > 10 {
                say!("  … and {} more", differences.len() - 10);
            }
            match dump {
                Some(dump) => say!(
                    "  The copy is kept as {} on {to}, and what was loaded into it as {}.",
                    item.to,
                    dump.display()
                ),
                None => say!("  The copy is kept as {} on {to}.", item.to),
            }
            report["state"] = "copied".into();
            report["differences"] = json!(differences);
            report["dump"] = json!(dump);
        }
        Outcome::Failed(why) => {
            crate::out::warning(&format!("{name}: not copied: {why}"));
            report["state"] = "failed".into();
            report["why"] = why.as_str().into();
        }
    }
    report
}

pub(crate) fn start(launch: &Launch, stdin: Stdio, stdout: Stdio) -> Result<Child, String> {
    let mut command = Command::new(&launch.program);
    command
        .args(&launch.args)
        .envs(&launch.env)
        .stdin(stdin)
        .stdout(stdout)
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
        .spawn()
        .map_err(|e| format!("cannot run {}: {e}", launch.program.display()))
}

/// Reads a program's errors as it runs, so that a full pipe never stops it.
pub(crate) fn errors_of(child: &mut Child) -> std::thread::JoinHandle<String> {
    let stderr = child.stderr.take();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut stderr) = stderr {
            let _ = stderr.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// Waits for the program to end well; its last errors otherwise.
pub(crate) fn ended(
    mut child: Child,
    launch: &Launch,
    errors: std::thread::JoinHandle<String>,
) -> Result<(), String> {
    let status = child.wait().map_err(|e| e.to_string())?;
    let errors = errors.join().unwrap_or_default();
    if status.success() {
        return Ok(());
    }
    let tail: Vec<&str> = errors.lines().filter(|l| !l.trim().is_empty()).collect();
    Err(format!(
        "{} failed ({status}):\n{}",
        launch
            .program
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned()),
        tail[tail.len().saturating_sub(6)..].join("\n")
    ))
}

/// Runs a dump tool into `file`, showing how far it is against the database's own size.
fn dump_to(launch: &Launch, file: &Path, name: &str, bytes: u64) -> Result<(), String> {
    let cannot = |e: std::io::Error| format!("cannot write {}: {e}", file.display());
    let out = File::create_new(file).map_err(cannot)?;
    let mut child = start(launch, Stdio::null(), Stdio::from(out))?;
    let errors = errors_of(&mut child);
    let label = format!("Reading {name}");
    let mut last = 0;
    // At most about one line per 2%, as a download's.
    let every = (bytes / 50).max(4_194_304);
    while child.try_wait().map_err(|e| e.to_string())?.is_none() {
        std::thread::sleep(Duration::from_millis(100));
        if let Err(why) = crate::stop::check() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(why);
        }
        let now = std::fs::metadata(file).map_or(0, |m| m.len());
        if crate::out::json() && now >= last + every {
            last = now;
            // A dump and the space its tables take only roughly match.
            crate::out::progress(&label, now.min(bytes), Some(bytes.max(1)));
        }
    }
    ended(child, launch, errors)
}

/// Runs a client with `dump` on its standard input.
fn feed(client: &Launch, dump: &mut impl Read) -> Result<(), String> {
    let mut child = start(client, Stdio::piped(), Stdio::null())?;
    let errors = errors_of(&mut child);
    let fed = child
        .stdin
        .take()
        .map_or(Ok(0), |mut to| std::io::copy(dump, &mut to));
    // The client's own error first: it is why the pipe broke.
    ended(child, client, errors)?;
    fed.map(|_| ())
        .map_err(|e| format!("the dump couldn't be read to its end: {e}"))
}

/// Runs a dump tool and reads what it writes, without keeping it; `about` is how long it should
/// be, to show how far it is.
fn read_dump(
    launch: &Launch,
    engine: kiln_migrate::Engine,
    label: &str,
    about: u64,
) -> Result<Contents, String> {
    let mut child = start(launch, Stdio::null(), Stdio::piped())?;
    let errors = errors_of(&mut child);
    let mut reader = contents::Reader::new(engine);
    let read = child.stdout.take().map_or(Ok(0), |out| {
        let out = Counted::new(out, label, about);
        std::io::copy(&mut BufReader::with_capacity(1 << 20, out), &mut reader)
    });
    let _ = reader.flush();
    ended(child, launch, errors)?;
    read.map_err(|e| e.to_string())?;
    let contents = reader.finish();
    if contents.complete {
        Ok(contents)
    } else {
        Err("its dump ended early".into())
    }
}

/// A file whose reading ends once a stop is asked for: a big dump takes minutes to go through.
struct Heeding<R>(R);

impl<R: Read> Read for Heeding<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        crate::stop::check().map_err(std::io::Error::other)?;
        self.0.read(buf)
    }
}

/// A file being read, with its progress shown.
struct Counted<'a, R> {
    from: R,
    done: u64,
    total: u64,
    show: Box<dyn FnMut(u64, Option<u64>) + Send + 'a>,
}

impl<'a, R> Counted<'a, R> {
    fn new(from: R, label: &'a str, total: u64) -> Self {
        Self {
            from,
            done: 0,
            total,
            show: if crate::out::json() {
                Box::new(crate::php::progress_printer(label))
            } else {
                Box::new(|_, _| {})
            },
        }
    }
}

impl<R: Read> Read for Counted<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        crate::stop::check().map_err(std::io::Error::other)?;
        let n = self.from.read(buf)?;
        self.done += n as u64;
        // The total can be another dump's size, near this one's: never more than all of it.
        (self.show)(self.done.min(self.total), Some(self.total));
        Ok(n)
    }
}

/// A database server on this PC that Kiln doesn't run.
struct Found {
    kind: Option<&'static str>,
    port: u16,
    /// What it says it is before anyone logs in (`MySQL`, `MariaDB`).
    version: Option<String>,
    program: String,
    image: Option<PathBuf>,
    attached: Option<String>,
}

/// Which kind of database server a program is, from its file name. Kiln's own have other names.
fn kind_of_program(image: &Path) -> Option<&'static str> {
    match image
        .file_stem()?
        .to_string_lossy()
        .to_ascii_lowercase()
        .as_str()
    {
        "mysqld" => Some("mysql"),
        "mariadbd" => Some("mariadb"),
        "postgres" => Some("postgres"),
        // Memurai is Redis for Windows by another name.
        "redis-server" | "valkey-server" | "memurai" => Some("redis"),
        "mongod" => Some("mongodb"),
        _ => None,
    }
}

/// The version in `MySQL`'s and `MariaDB`'s greeting, which they send to anyone who connects.
fn greeting(bytes: &[u8]) -> Option<String> {
    // Three bytes of length, one of sequence, then protocol 10 and the version up to a zero.
    let rest = bytes.get(4..)?.strip_prefix(&[10])?;
    let end = rest.iter().position(|b| *b == 0)?;
    let version = std::str::from_utf8(&rest[..end]).ok()?;
    version
        .starts_with(|c: char| c.is_ascii_digit())
        .then(|| version.strip_prefix("5.5.5-").unwrap_or(version).to_owned())
}

/// Which version a server says it is before anyone logs in.
fn version_on(kind: Option<&str>, port: u16) -> Option<String> {
    match kind {
        Some("postgres" | "mongodb") => None,
        // It answers this to anyone too, unless it wants a password.
        Some("redis") => kiln_services::redis_copy::Server::open(port, "", "")
            .ok()
            .map(|s| s.version),
        _ => greeting_on(port),
    }
}

fn greeting_on(port: u16) -> Option<String> {
    let wait = Duration::from_millis(800);
    let mut stream =
        std::net::TcpStream::connect_timeout(&(std::net::Ipv4Addr::LOCALHOST, port).into(), wait)
            .ok()?;
    stream.set_read_timeout(Some(wait)).ok()?;
    let mut bytes = [0_u8; 256];
    let n = stream.read(&mut bytes).ok()?;
    greeting(&bytes[..n])
}

/// The programs that run containers, and what asks them for a list.
const CONTAINERS: [(&str, &str); 2] = [("Docker", "docker"), ("Podman", "podman")];

/// How long one may take to answer. Docker's waits for its engine when that is just starting.
const CONTAINER_WAIT: Duration = Duration::from_secs(6);

/// The database servers in containers, with whose they are: none where neither program is
/// installed, or its engine isn't running.
fn containers() -> Vec<(&'static str, kiln_migrate::containers::Container)> {
    let path = std::env::var("PATH").unwrap_or_default();
    // Both at once: one whose engine is away can take its time.
    let asked: Vec<_> = CONTAINERS
        .iter()
        .filter_map(|(name, program)| Some((*name, crate::apply::which_on(&path, program)?)))
        .map(|(name, exe)| (name, std::thread::spawn(move || list_containers(&exe))))
        .collect();
    asked
        .into_iter()
        .flat_map(|(name, list)| {
            let text = list.join().ok().flatten().unwrap_or_default();
            kiln_migrate::containers::read(&text)
                .into_iter()
                .map(move |c| (name, c))
        })
        .collect()
}

fn list_containers(exe: &Path) -> Option<String> {
    let mut command = Command::new(exe);
    command
        .args(["ps", "--all", "--format", kiln_migrate::containers::FORMAT])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().ok()?;
    let mut out = child.stdout.take()?;
    let text = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = out.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    });
    let began = std::time::Instant::now();
    while child.try_wait().ok()?.is_none() {
        if began.elapsed() > CONTAINER_WAIT {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    text.join().ok()
}

/// The ports programs on this PC reach something at that isn't one of Kiln's servers: Docker can
/// publish one that Kiln's has on 127.0.0.1, and Kiln's is reached (I-181).
fn listening() -> Result<BTreeSet<u16>, String> {
    let listeners = crate::coexist::Listeners::now();
    let mut all: BTreeSet<u16> = listeners
        .all()
        .iter()
        .filter(|(addr, _)| addr.ip().is_loopback() || addr.ip().is_unspecified())
        .map(|(addr, _)| addr.port())
        .collect();
    let services = crate::web::open_store()?.services();
    for record in services.map_err(|e| e.to_string())? {
        let is_there = || {
            let provider = crate::service::provider_of(&record.kind).ok()?;
            let dirs = crate::service::dirs_of(&record).ok()?;
            crate::dump::on_its_port(&record, provider, &dirs).ok()
        };
        if record.enabled && is_there().is_some() {
            all.retain(|port| !record.ports.values().any(|p| p == port));
        }
    }
    Ok(all)
}

/// `docker` may talk to an engine on another PC, whose ports aren't this one's: a login sent there
/// would go to whatever has that port here. Only one that something here listens on counts.
fn only_here(
    containers: &mut [(&'static str, kiln_migrate::containers::Container)],
    listening: &BTreeSet<u16>,
) {
    for (_, c) in containers {
        c.port = c.port.filter(|port| listening.contains(port));
    }
}

/// Names the servers that run in containers, and adds those that nothing but their list tells:
/// Docker answers on any port, and only the usual ones say what is behind.
fn name_containers(
    found: &mut Vec<Found>,
    containers: &[(&'static str, kiln_migrate::containers::Container)],
    attached_as: impl Fn(u16) -> Option<String>,
) {
    for (whose, c) in containers.iter().filter(|(_, c)| c.running) {
        let Some(port) = c.port else { continue };
        let program = format!("the container {:?} ({whose})", c.name);
        if let Some(there) = found.iter_mut().find(|f| f.port == port) {
            // A server of its own on the port isn't the container's.
            if there.image.as_deref().and_then(kind_of_program).is_none() {
                there.program = program;
                there.kind = there.kind.or(Some(c.engine.kind()));
            }
            continue;
        }
        found.push(Found {
            kind: Some(c.engine.kind()),
            port,
            version: version_on(Some(c.engine.kind()), port),
            program,
            image: None,
            attached: attached_as(port),
        });
    }
    found.sort_by_key(|f| f.port);
}

/// The database servers listening on this PC, other than Kiln's.
fn servers(
    containers: &[(&'static str, kiln_migrate::containers::Container)],
) -> Result<Vec<Found>, String> {
    let store = crate::web::open_store()?;
    let attached = crate::external::all(&store);
    let attached_as = |port| {
        attached
            .iter()
            .find(|(_, e)| e.port == port)
            .map(|(name, _)| name.clone())
    };
    let listeners = crate::coexist::Listeners::now();
    let mut found: Vec<Found> = Vec::new();
    for (addr, pid) in listeners.all() {
        let port = addr.port();
        if !(addr.ip().is_loopback() || addr.ip().is_unspecified())
            || found.iter().any(|f| f.port == port)
        {
            continue;
        }
        // Another program may have the port on another address: what Kiln would read is what it
        // reaches (I-181), and its own servers have names that aren't in the list.
        let holder = listeners
            .holder(port)
            .unwrap_or_else(|| crate::coexist::holder(*pid));
        let kind = holder.image.as_deref().and_then(kind_of_program);
        // Docker and WSL answer for what runs inside them: only the usual ports say what that is.
        let usual = match port {
            3306 => Some("mysql"),
            5432 => Some("postgres"),
            6379 => Some("redis"),
            27017 => Some("mongodb"),
            _ => None,
        };
        let relayed = usual.is_some()
            && holder.image.as_deref().is_some_and(|i| {
                let name = i.to_string_lossy().to_ascii_lowercase();
                name.contains("docker") || name.contains("wslrelay")
            });
        if kind.is_none() && !relayed {
            continue;
        }
        let version = version_on(kind.or(usual), port);
        // MySQL's other ports (its X protocol, its admin port) don't greet that way.
        if matches!(kind, Some("mysql" | "mariadb")) && version.is_none() && port != 3306 {
            continue;
        }
        let kind = match (kind.or(usual), &version) {
            (Some("mysql" | "mariadb"), Some(v)) => {
                if v.to_ascii_lowercase().contains("mariadb") {
                    Some("mariadb")
                } else {
                    Some("mysql")
                }
            }
            // Docker on MySQL's port, which didn't greet: which of the two it is isn't known.
            (Some("mysql"), None) => kind,
            (kind, _) => kind,
        };
        found.push(Found {
            kind,
            port,
            version,
            program: holder.describe(),
            image: holder.image,
            attached: attached_as(port),
        });
    }
    name_containers(&mut found, containers, attached_as);
    Ok(found)
}

/// What `DBngin` manages here, and what couldn't be read of it.
fn dbngin(
    tools: &[(kiln_coexist::Tool, PathBuf)],
) -> (Vec<kiln_coexist::dbngin::Server>, Option<String>) {
    let Some((_, folder)) = tools.iter().find(|(t, _)| *t == kiln_coexist::Tool::Dbngin) else {
        return (Vec::new(), None);
    };
    match kiln_coexist::dbngin::servers(folder) {
        Ok(servers) => (servers, None),
        Err(e) => (Vec::new(), Some(e)),
    }
}

fn containers_json(
    containers: &[(&'static str, kiln_migrate::containers::Container)],
) -> Vec<Value> {
    containers
        .iter()
        .map(|(whose, c)| {
            json!({
                "name": c.name,
                "in": whose,
                "kind": c.engine.kind(),
                "image": c.image,
                "running": c.running,
                "paused": c.paused,
                "port": c.port,
            })
        })
        .collect()
}

/// The containers that can't be copied from as they are, and what to do about it.
fn say_unreachable(containers: &[(&'static str, kiln_migrate::containers::Container)]) {
    for (whose, c) in containers {
        let what = format!("{} (the container {:?}, {whose})", c.engine.name(), c.name);
        let program = whose.to_lowercase();
        if c.paused {
            say!(
                "  {what} is paused: `{program} unpause {}` to copy from it",
                c.name
            );
        } else if !c.running {
            say!(
                "  {what} is stopped: `{program} start {}` to copy from it",
                c.name
            );
        } else if c.port.is_none() {
            say!(
                "  {what} can't be reached from this PC: publish it here, on a port nothing else has, to copy from it"
            );
        }
    }
}

fn say_installed(tools: &[(kiln_coexist::Tool, PathBuf)]) {
    if !tools.is_empty() {
        say!("Installed here:");
        for (tool, dir) in tools {
            let sites = if *tool == kiln_coexist::Tool::Herd {
                ": `kiln migrate sites` brings its sites over"
            } else {
                ""
            };
            say!("  {} in {}{sites}", tool.name(), dir.display());
        }
    }
}

/// The PC's own services of a kind Kiln copies from that aren't running.
fn stopped_services() -> Vec<kiln_coexist::SystemService> {
    let kinds = [
        "MySQL",
        "MariaDB",
        "PostgreSQL",
        "Redis",
        "Memurai",
        "MongoDB",
    ];
    crate::coexist::system_services()
        .into_iter()
        .filter(|s| !s.running && kinds.contains(&s.kind))
        .collect()
}

/// `kiln migrate scan`: what other tools run here, read-only.
pub fn scan() -> Result<(), String> {
    let mut containers = containers();
    only_here(&mut containers, &listening()?);
    let servers = servers(&containers)?;
    let stopped = stopped_services();
    let tools = kiln_coexist::installed_here();
    let (dbngins, dbngin_error) = dbngin(&tools);
    // By its programs too: another tool's server may have taken the port of a stopped one.
    let runs = |s: &kiln_coexist::dbngin::Server| {
        servers.iter().any(|f| {
            f.port == s.port
                && f.image
                    .as_deref()
                    .is_some_and(|i| i.starts_with(&s.programs))
        })
    };
    if crate::out::json() {
        crate::out::data(json!({
            "servers": servers.iter().map(|f| json!({
                "kind": f.kind,
                "port": f.port,
                "version": f.version,
                "program": f.program,
                "attached": f.attached,
            })).collect::<Vec<_>>(),
            "dbngin": dbngins.iter().map(|s| json!({
                "name": s.name,
                "engine": s.engine,
                "kind": s.kind(),
                "version": s.version,
                "port": s.port,
                "running": runs(s),
            })).collect::<Vec<_>>(),
            "dbngin_error": dbngin_error,
            "containers": containers_json(&containers),
            "stopped": stopped.iter().map(|s| json!({"name": s.name, "kind": s.kind})).collect::<Vec<_>>(),
            "tools": tools.iter().map(|(t, dir)| json!({"name": t.name(), "folder": dir})).collect::<Vec<_>>(),
        }));
        return Ok(());
    }
    if servers.is_empty() {
        say!("No database server but Kiln's is running on this PC.");
    } else {
        say!("Database servers running on this PC that aren't Kiln's:");
    }
    for f in &servers {
        let kind = f
            .kind
            .and_then(kiln_services::provider)
            .map_or("a database", ServiceProvider::display_name);
        let version = f
            .version
            .as_ref()
            .map(|v| format!(" {v}"))
            .unwrap_or_default();
        say!("  {kind}{version} on port {}: {}", f.port, f.program);
        match (&f.attached, f.kind) {
            (Some(name), _) => say!(
                "    attached as {name}: `kiln migrate databases {name} <one of Kiln's>` copies its databases"
            ),
            (None, Some(kind)) => {
                say!(
                    "    `kiln service attach {kind} --port {}` lets Kiln read it",
                    f.port
                );
            }
            (None, None) => {}
        }
    }
    for s in &stopped {
        say!(
            "  {} (the Windows service {}) is stopped: start it to copy from it",
            s.kind,
            s.name
        );
    }
    for s in dbngins.iter().filter(|s| s.kind().is_some() && !runs(s)) {
        say!(
            "  {} {} (DBngin's {:?}, port {}) is stopped: start it in DBngin to copy from it",
            s.kind()
                .and_then(kiln_services::provider)
                .map_or("a database", ServiceProvider::display_name),
            s.version,
            s.name,
            s.port
        );
    }
    say_unreachable(&containers);
    if let Some(e) = &dbngin_error {
        say!("DBngin is installed, but {e}. Its running servers are listed above all the same.");
    }
    say_installed(&tools);
    say!("If a server is missing (Herd's, or one in WSL), start it in its own app and scan again.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_is_the_same_in_a_dump_and_in_the_servers_list() {
        let names =
            |all: &[&str]| tables_of(&all.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>());
        let dumped = names(&["public.\"My Table\"", "public.users", "Shop"]);
        assert!(names(&["public.My Table", "shop"]).is_subset(&dumped));
        assert!(!names(&["public.own"]).is_subset(&dumped));
    }

    #[test]
    fn a_failed_copy_only_goes_when_nothing_else_is_known_to_be_in_it() {
        let why = |others| why_kept(others, "mysql-9.7", "shop");
        assert_eq!(why(Ok(false)), None);
        assert!(
            why(Ok(true))
                .unwrap()
                .contains("Something else made tables")
        );
        let unknown = why(Err("gone".into())).unwrap();
        assert!(unknown.contains("removed nothing: gone"), "{unknown}");
    }

    /// The same answer twice is one server, and no answer is none to go on with (I-181).
    #[test]
    fn two_servers_are_only_apart_when_both_say_who_they_are() {
        let is = |answer: &str| Ok(answer.to_owned());
        assert_eq!(apart(("old", is("a")), ("new", is("b"))), Ok(()));
        let why = |a, b| apart(("old", a), ("new", b)).unwrap_err();
        assert!(why(is("a"), is("a")).contains("old and new are the same server"));
        assert!(why(is("a"), is("")).contains("can't tell which server new is"));
        assert!(why(Err("gone".into()), is("b")).contains("can't tell which server old is"));
    }

    /// One written between the plan and the dump counts too (I-180).
    #[test]
    fn what_was_rounded_is_what_either_look_found() {
        let found = |all: &[(&str, u64)]| -> BTreeMap<String, u64> {
            all.iter().map(|(c, n)| ((*c).to_owned(), *n)).collect()
        };
        assert_eq!(said_rounded(&found(&[]), Ok(found(&[]))), None);
        let both = said_rounded(&found(&[("a.x", 2)]), Ok(found(&[("a.x", 1), ("b.y", 3)])));
        assert!(
            both.unwrap()
                .starts_with("5 value(s) with more than six digits in FLOAT columns (a.x, b.y)")
        );
        let unknown = said_rounded(&found(&[]), Err("gone".into()));
        assert!(unknown.unwrap().contains("couldn't check"));
    }

    #[test]
    fn a_containers_name_replaces_dockers_and_never_a_servers_own() {
        let server = |port, image: Option<&str>| Found {
            kind: image.map(|_| "mysql"),
            port,
            version: None,
            program: "something".into(),
            image: image.map(PathBuf::from),
            attached: None,
        };
        let container = |name: &str, engine, running, port| {
            let c = kiln_migrate::containers::Container {
                name: name.into(),
                image: "x".into(),
                engine,
                running,
                paused: false,
                port,
            };
            ("Docker", c)
        };
        let mut found = vec![
            server(1, Some("com.docker.backend.exe")),
            server(2, Some("mysqld.exe")),
        ];
        found[0].kind = None;
        let all = [
            container("shop-db", Engine::Postgres, true, Some(1)),
            container("theirs", Engine::Mysql, true, Some(2)),
            container("more", Engine::Postgres, true, Some(3)),
            container("hidden", Engine::Mysql, true, None),
            container("old", Engine::Mysql, false, Some(4)),
        ];
        name_containers(&mut found, &all, |port| (port == 3).then(|| "mine".into()));
        // An engine on another PC: its ports are nobody's here.
        let mut far = all.clone();
        only_here(&mut far, &BTreeSet::from([2]));
        let ports: Vec<_> = far.iter().map(|(_, c)| c.port).collect();
        assert_eq!(ports, [None, Some(2), None, None, None]);
        let seen: Vec<_> = found
            .iter()
            .map(|f| (f.port, f.kind, f.program.as_str(), f.attached.as_deref()))
            .collect();
        assert_eq!(
            seen,
            [
                (
                    1,
                    Some("postgres"),
                    "the container \"shop-db\" (Docker)",
                    None
                ),
                (2, Some("mysql"), "something", None),
                (
                    3,
                    Some("postgres"),
                    "the container \"more\" (Docker)",
                    Some("mine")
                ),
            ]
        );
    }

    #[test]
    fn a_servers_greeting_names_its_version() {
        let greet = |version: &str| {
            let mut bytes = vec![74, 0, 0, 0, 10];
            bytes.extend_from_slice(version.as_bytes());
            bytes.extend_from_slice(&[0, 8, 0, 0, 0]);
            bytes
        };
        assert_eq!(greeting(&greet("8.0.36")).as_deref(), Some("8.0.36"));
        assert_eq!(
            greeting(&greet("5.5.5-10.4.32-MariaDB")).as_deref(),
            Some("10.4.32-MariaDB")
        );
        // "Host is blocked", MySQL's X protocol, and nothing at all.
        assert_eq!(greeting(&[70, 0, 0, 0, 255, 106, 4]), None);
        assert_eq!(greeting(&[5, 0, 0, 0, 11, 8, 5, 26, 0]), None);
        assert_eq!(greeting(&[]), None);
    }

    #[test]
    fn only_other_tools_database_programs_count() {
        let kind = |name: &str| kind_of_program(&Path::new("bin").join(name));
        assert_eq!(kind("mysqld.exe"), Some("mysql"));
        assert_eq!(kind("postgres"), Some("postgres"));
        assert_eq!(kind("kiln-mysqld.exe"), None);
        assert_eq!(kind("nginx.exe"), None);
    }

    #[test]
    fn a_copys_name_goes_with_its_database() {
        let words = |all: &[&str]| all.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        let given = |names: &[&str], renamed: &[&str]| renames(&words(names), &words(renamed));
        let one = BTreeMap::from([("shop".to_owned(), "shop2".to_owned())]);
        assert_eq!(given(&["shop"], &["shop2"]), Ok(one.clone()));
        assert_eq!(given(&["shop", "blog"], &["shop=shop2"]), Ok(one.clone()));
        assert_eq!(given(&[], &["shop=shop2"]), Ok(one));
        assert_eq!(given(&["shop"], &[]), Ok(BTreeMap::new()));
        // A database may have a `=` in its name; a copy may not.
        assert_eq!(
            given(&["a=b"], &["a=b=c"]),
            Ok(BTreeMap::from([("a=b".to_owned(), "c".to_owned())]))
        );
        assert!(given(&["shop", "blog"], &["shop2"]).is_err());
        assert!(given(&[], &["shop2"]).is_err());
        assert!(given(&["shop"], &["blog=b2"]).is_err());
        assert!(given(&["shop"], &["shop=a", "shop=b"]).is_err());
    }

    #[test]
    fn a_note_marks_a_copy_until_it_is_done_and_keeps_others_out_meanwhile() {
        let dir = tempfile::tempdir().unwrap();
        let path = Note::path(dir.path(), "mysql-9.7", "Shop");
        assert!(!path.exists());
        let note = Note::take(dir.path(), "mysql-9.7", "Shop").unwrap();
        assert!(path.exists());
        assert!(Note::take(dir.path(), "mysql-9.7", "shop").is_err());
        // Its kiln was killed: the lock goes with it, the note stays.
        drop(note);
        assert!(path.exists());
        assert_eq!(Note::begun(dir.path(), "mysql-9.7", "shop"), Ok(true));
        let note = Note::take(dir.path(), "mysql-9.7", "shop").unwrap();
        let running = Note::begun(dir.path(), "mysql-9.7", "shop").unwrap_err();
        assert!(running.contains("is running"), "{running}");
        note.done();
        assert!(!path.exists());
        assert_eq!(Note::begun(dir.path(), "mysql-9.7", "shop"), Ok(false));
    }
}
