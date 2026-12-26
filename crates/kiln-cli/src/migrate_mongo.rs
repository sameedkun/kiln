//! `kiln migrate databases` between `MongoDB` servers ([ADR 0113]), as between the SQL ones: the
//! source's data is dumped into a folder, the folder is loaded into a database that isn't there,
//! and that one is dumped again and compared, document by document. The programs are `MongoDB`'s
//! own, which Kiln downloads for the first copy.
//!
//! [ADR 0113]: ../../../docs/adr/0113-redis-mongodb-and-sqlite.md

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use kiln_migrate::plan::{Database, Fit, Target, target};
use kiln_services::mongo_copy::{self as tools, Contents, Listed, Look};
use kiln_services::{InstanceDirs, Launch};
use kiln_state::ServiceRecord;

use crate::migrate::{Item, Note, Outcome, What};

/// A server, and what it said it has.
pub struct Server {
    pub name: String,
    dirs: InstanceDirs,
    port: u16,
    pub has: Look,
}

/// What the server on `port` says it is and has.
///
/// # Errors
/// It doesn't answer, or refuses the login.
pub fn look(port: u16, dirs: &InstanceDirs) -> Result<Look, String> {
    let address = tools::address(port, dirs.auth.as_ref());
    tools::read_look(&ask(&tools::look(dirs, &address))?)
}

/// Asks the server of `record` what it is and has.
///
/// # Errors
/// It doesn't answer Kiln, in words that name it.
pub fn open(record: &ServiceRecord, dirs: &InstanceDirs) -> Result<Server, String> {
    let port = *record
        .ports
        .values()
        .next()
        .ok_or_else(|| format!("{} has no port", record.name))?;
    let has = look(port, dirs).map_err(|e| format!("{} doesn't answer Kiln: {e}", record.name))?;
    if has.router {
        return Err(format!(
            "{} leads to a sharded cluster, which Kiln doesn't copy",
            record.name
        ));
    }
    Ok(Server {
        name: record.name.clone(),
        dirs: dirs.clone(),
        port,
        has,
    })
}

impl Server {
    pub fn is(&self) -> String {
        format!("MongoDB {}", self.has.version)
    }

    fn look_again(&self) -> Result<Look, String> {
        look(self.port, &self.dirs)
    }

    /// How much the database called `name` has.
    fn held(&self, name: &str) -> Result<String, String> {
        let address = tools::address(self.port, self.dirs.auth.as_ref());
        tools::read_held(&ask(&tools::held(&self.dirs, &address, name))?)
    }

    /// Drops the database called `name` if it still has as much as it `held`, and says whether.
    fn drop_database(&self, name: &str, held: &str) -> Result<bool, String> {
        let address = tools::address(self.port, self.dirs.auth.as_ref());
        tools::dropped(&ask(&tools::drop_database(
            &self.dirs, &address, name, held,
        )?)?)
    }
}

/// What a copy of `from` can't tell, for its report: its dump reads one document after the other.
pub fn unwatched(from: &Server) -> String {
    format!(
        "Kiln can't tell whether something wrote to {} meanwhile; if something did, copy it again",
        from.name
    )
}

/// Whether databases can go from one to the other at all.
pub fn fit(from: &Server, to: &Server) -> Result<Fit, String> {
    let mut fit = Fit {
        blockers: Vec::new(),
        notes: vec![format!(
            "stop what writes to {} first: MongoDB's tools read it one document after the other, and Kiln can't tell whether something changed meanwhile",
            from.name
        )],
    };
    let (Some(a), Some(b)) = (from.has.number(), to.has.number()) else {
        return Err(format!(
            "Kiln can't tell the versions of {} and {}",
            from.name, to.name
        ));
    };
    if a < tools::OLDEST {
        let (major, minor) = tools::OLDEST;
        return Err(format!(
            "{} is {}, and MongoDB's own tools read {major}.{minor} and newer",
            from.name,
            from.is()
        ));
    }
    if b < a {
        fit.notes.push(format!(
            "{} is older than {}: a database that uses something newer won't load, and then nothing is kept of the copy",
            to.is(),
            from.is()
        ));
    }
    if !tools::installed(&crate::service::services_dir()?) {
        fit.notes.push(
            "MongoDB's own tools for this (46 MB, Apache-2.0) are downloaded from MongoDB first"
                .to_owned(),
        );
    }
    Ok(fit)
}

/// What is known of each database before anything is made.
pub fn plan(
    (source, dest): (&Server, &Server),
    names: &[String],
    rename: &BTreeMap<String, String>,
    dir: &Path,
) -> Result<Vec<Item>, String> {
    let there: Vec<&Listed> = source.has.databases.iter().collect();
    for name in names.iter().chain(rename.keys()) {
        if !there.iter().any(|d| d.name == *name) {
            return Err(format!("{} has no database called {name}", source.name));
        }
    }
    let mut given = BTreeSet::new();
    Ok(there
        .into_iter()
        .filter(|d| names.is_empty() || names.contains(&d.name))
        .map(|d| {
            let to = rename.get(&d.name).unwrap_or(&d.name).to_owned();
            let mut why = Vec::new();
            let begun = Note::begun(dir, &dest.name, &to);
            let target = target(dest.has.has(&to).is_some(), begun == Ok(true));
            why.extend(tools::check_source_name(&d.name).err());
            why.extend(same_file(&d.collections));
            if to.contains('$') {
                why.push(format!(
                    "a MongoDB database can't be called {to}, with a $: copy it under another name (--as)"
                ));
            } else if let Err(e) = crate::dump::strict_name(&to) {
                why.push(format!("{e}, and copy it under another name (--as)"));
            } else if tools::is_its_own(&to) {
                why.push(format!(
                    "{to} is one of MongoDB's own databases: copy it under another name (--as)"
                ));
            } else if let Err(e) = begun {
                why.push(e);
            } else if target == Target::Taken {
                why.push(format!(
                    "{} already has a database called {to}, which Kiln won't replace: copy it under another name (--as), or drop that one first",
                    dest.name
                ));
            } else if why.is_empty() && !given.insert(to.to_lowercase()) {
                why.push(format!(
                    "another of these databases is to be called {to} too: copy it under another name (--as)"
                ));
            }
            Item {
                database: Database {
                    name: d.name.clone(),
                    bytes: d.bytes,
                    tables: d.collections.clone(),
                    ..Database::default()
                },
                defaults: kiln_services::copy::Defaults::default(),
                what: What::Collections(d.collections.len()),
                to,
                target,
                fit: Fit {
                    blockers: why,
                    notes: Vec::new(),
                },
            }
        })
        .collect())
}

/// Two collections whose dumps would be one file on Windows.
fn same_file(collections: &[String]) -> Option<String> {
    let mut seen = BTreeSet::new();
    let twice = collections
        .iter()
        .find(|c| !seen.insert(c.to_lowercase()))?;
    Some(format!(
        "it has two collections called {} that differ only in capitals, which MongoDB's tools can't write beside each other on Windows",
        twice.to_lowercase()
    ))
}

/// Has the tools ready, after the question.
fn have_tools() -> Result<PathBuf, String> {
    let services = crate::service::services_dir()?;
    if !tools::installed(&services) {
        let archive = crate::service::download(&tools::TOOLS)?;
        kiln_services::install_into_folder(
            &tools::TOOLS,
            &archive,
            &tools::tools_folder(&services),
        )
        .map_err(|e| e.to_string())?;
        say!(
            "Verified {} (SHA-256 matches the pinned release) and installed it.",
            tools::TOOLS.archive
        );
    }
    Ok(services)
}

/// A folder that is gone again at the end, whatever that is.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What a folder of a copy on its way ends with. One that is kept has no such end.
const ON_ITS_WAY: &str = ".part";

/// This copy's mark on its folders, and a file that is locked for as long as it runs. The folders of
/// a copy whose `kiln` was ended have none that is, and are cleared away by the next.
struct Running {
    stamp: String,
    path: PathBuf,
    file: std::fs::File,
}

impl Running {
    fn begin(dir: &Path) -> Result<Self, String> {
        clear_leftovers(dir);
        let stamp = format!(
            "{}-{}",
            crate::snapshot::stamp_of(time::OffsetDateTime::now_utc()),
            std::process::id()
        );
        let path = dir.join(format!("{stamp}.running"));
        let cannot = |e: std::io::Error| format!("cannot write {}: {e}", path.display());
        let file = std::fs::File::create(&path).map_err(cannot)?;
        file.lock().map_err(cannot)?;
        Ok(Self { stamp, path, file })
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.file.unlock();
        let _ = std::fs::remove_file(&self.path);
    }
}

fn clear_leftovers(dir: &Path) {
    let runs = |stamp: &str| {
        let path = dir.join(format!("{stamp}.running"));
        match std::fs::File::open(&path) {
            Ok(file) => file.try_lock().is_err(),
            Err(e) => e.kind() != std::io::ErrorKind::NotFound,
        }
    };
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let part = name.strip_suffix(ON_ITS_WAY);
        if let Some((_, stamp)) = part.and_then(|n| n.rsplit_once("--"))
            && !runs(stamp)
        {
            let _ = std::fs::remove_dir_all(entry.path());
        } else if let Some(stamp) = name.strip_suffix(".running")
            && !runs(stamp)
        {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// The tools, and a server they speak to.
struct Tools<'a> {
    services: &'a Path,
    server: &'a Server,
}

impl Tools<'_> {
    fn address(&self) -> String {
        tools::open_address(self.server.port, self.server.dirs.auth.as_ref())
    }

    fn password(&self) -> Option<&str> {
        let auth = self.server.dirs.auth.as_ref()?;
        (!auth.user.is_empty()).then_some(auth.password.as_str())
    }

    fn dump(
        &self,
        database: &str,
        into: &Path,
        stops: bool,
        every: &mut dyn FnMut(),
    ) -> Result<(), String> {
        let launch = tools::dump(self.services, &self.address(), database, into);
        run(&launch, self.password(), stops, every)
    }

    fn restore(&self, from: &Path, database: &str, to: &str) -> Result<(), String> {
        let launch = tools::restore(self.services, &self.address(), from, database, to);
        run(&launch, self.password(), true, &mut || {})
    }
}

/// Copies one database.
pub fn copy(
    source: &Server,
    dest: &Server,
    item: &Item,
    dir: &Path,
    keep_dump: bool,
) -> Result<Outcome, String> {
    let services = have_tools()?;
    let (name, to) = (&item.database.name, &item.to);
    let running = Running::begin(dir)?;
    let stamp = running.stamp.as_str();
    let (theirs, ours) = (
        Tools {
            services: &services,
            server: source,
        },
        Tools {
            services: &services,
            server: dest,
        },
    );
    let mut loaded_from = Scratch(dir.join(format!("{}--{to}--{stamp}{ON_ITS_WAY}", dest.name)));
    let bytes = item.database.bytes;

    // Before anything is made: a source that can't be dumped changes nothing.
    let label = format!("Reading {name}");
    item.begins("reading", &label);
    let folder = loaded_from.0.clone();
    theirs.dump(name, &folder, true, &mut || {
        show(&label, size_of(&folder.join(name)), bytes);
    })?;
    let loaded = tools::read(&folder, name, &mut |_| crate::stop::check())?;
    let unseen = tools::unseen(&item.database.tables, &loaded);

    let note = Note::take(dir, &dest.name, to)?;
    let part = Scratch(dir.join(format!("part--{to}--{stamp}{ON_ITS_WAY}")));
    if let Err(why) = make_room(&ours, item, (&folder, name), &part.0) {
        // Kiln has made nothing: a note would call the next database of that name its own.
        if item.target != Target::Unfinished {
            note.done();
        }
        return Err(why);
    }

    let label = format!("Loading {to}");
    item.begins("loading", &label);
    if let Err(e) = ours.restore(&folder, name, to) {
        return Err(undo(&ours, (&folder, name), (&part.0, to), note, &e));
    }
    // From here on the database is whole, whatever the comparison says.
    note.done();

    let label = format!("Checking {to}");
    item.begins("checking", &label);
    let copied = read_back(&ours, to, dir, stamp, &label, bytes);
    let mut differences = match copied {
        Ok(copied) => {
            let differences = tools::differences(&loaded, &copied);
            if differences.is_empty() && unseen.is_empty() {
                if keep_dump {
                    say!(
                        "What was loaded into {to} is in {}.",
                        keep(&mut loaded_from).display()
                    );
                }
                return Ok(Outcome::Verified(vec![
                    ("collections", copied.0.len() as u64),
                    ("documents", copied.documents()),
                ]));
            }
            differences
        }
        Err(_) if crate::stop::asked() => vec![format!(
            "it wasn't compared with the original: {}",
            crate::stop::WHY
        )],
        Err(e) => vec![format!("Kiln couldn't read the copy back: {e}")],
    };
    differences.extend(unseen);
    Ok(Outcome::Different(
        differences,
        Some(keep(&mut loaded_from)),
    ))
}

/// Sees that nothing has the copy's name, as the server says it now: one made since the plan isn't
/// Kiln's to fill. Kiln's own that never finished is dropped, if it is a part of what was read into
/// `loaded` and nothing else.
fn make_room(
    ours: &Tools<'_>,
    item: &Item,
    loaded: (&Path, &str),
    part: &Path,
) -> Result<(), String> {
    let (dest, to) = (ours.server, &item.to);
    let there = dest.look_again()?;
    let Some(there) = there.has(to) else {
        return Ok(());
    };
    if item.target != Target::Unfinished {
        return Err(format!(
            "{} got a database called {to} in the meantime; Kiln left it alone",
            dest.name
        ));
    }
    if clear_part(ours, loaded, (part, &there.name))? {
        return Ok(());
    }
    Err(format!(
        "a copy into {to} on {0} never finished, and something in it isn't in the original as it is now: something else may use it. Copy it under another name (--as), or drop that one first: `kiln db {0} {to}`, then `db.dropDatabase()`",
        dest.name
    ))
}

/// Drops a database that is a part of what was read into `loaded`, and says whether it did: not one
/// that has anything else in it. `part` is a folder for a dump of it, and its name.
///
/// # Errors
/// That can't be told, or it couldn't be dropped.
fn clear_part(
    ours: &Tools<'_>,
    loaded: (&Path, &str),
    part: (&Path, &str),
) -> Result<bool, String> {
    let (dest, database) = (ours.server, part.1);
    // What a tool that was ended had sent can still arrive after the drop, and makes it again.
    for _ in 0..3 {
        let _ = std::fs::remove_dir_all(part.0);
        // Before the dump: whatever comes after it is seen in one or the other.
        let held = dest.held(database)?;
        ours.dump(database, part.0, false, &mut || {})?;
        if tools::has_others(loaded.0, loaded.1, part.0, database)? {
            return Ok(false);
        }
        let dropped = dest.drop_database(database, &held)?;
        std::thread::sleep(Duration::from_millis(300));
        if dropped && dest.look_again()?.has(database).is_none() {
            return Ok(true);
        }
    }
    Err("something is written to it all the time".to_owned())
}

/// The dump stays, under a name that says so: it explains a difference, or was asked for.
fn keep(scratch: &mut Scratch) -> PathBuf {
    let from = std::mem::take(&mut scratch.0);
    let name = from.to_string_lossy();
    let to = PathBuf::from(name.trim_end_matches(ON_ITS_WAY));
    match kiln_sys::rename_replace(&from, &to) {
        Ok(()) => to,
        Err(_) => from,
    }
}

/// Dumps the copy and reads that.
fn read_back(
    ours: &Tools<'_>,
    to: &str,
    dir: &Path,
    stamp: &str,
    label: &str,
    bytes: u64,
) -> Result<Contents, String> {
    let again = Scratch(dir.join(format!("{to}--{stamp}{ON_ITS_WAY}")));
    ours.dump(to, &again.0, true, &mut || {
        show(label, size_of(&again.0.join(to)), bytes);
    })?;
    tools::read(&again.0, to, &mut |_| crate::stop::check())
}

/// Takes away the database Kiln made for a copy that failed; the error, for the user. It is looked
/// through first, in `part`: an app may have put something into it meanwhile, and then, or if that
/// can't be told, it stays. So does the note.
fn undo(
    ours: &Tools<'_>,
    loaded: (&Path, &str),
    part: (&Path, &str),
    note: Note,
    error: &str,
) -> String {
    let (dest, database) = (ours.server, part.1);
    let why = if crate::stop::asked() {
        crate::stop::WHY
    } else {
        error
    };
    match clear_part(ours, loaded, part) {
        Ok(true) => {
            note.done();
            format!("{why}\nNothing of it was kept on {}.", dest.name)
        }
        Ok(false) => format!(
            "{why}\nSomething else wrote into {database} on {} meanwhile, so Kiln left it there, unfinished.",
            dest.name
        ),
        Err(e) => format!(
            "{why}\nAn unfinished {database} is left on {}, as it couldn't be removed: {e}. Copying it again replaces it, if nothing else has used it. To remove it yourself: `kiln db {} {database}`, then `db.dropDatabase()`.",
            dest.name, dest.name
        ),
    }
}

fn show(label: &str, done: u64, about: u64) {
    if crate::out::json() {
        crate::out::progress(label, done.min(about), Some(about.max(1)));
    }
}

/// The bytes of the files in a folder.
fn size_of(folder: &Path) -> u64 {
    std::fs::read_dir(folder).map_or(0, |all| {
        all.filter_map(|e| Some(e.ok()?.metadata().ok()?.len()))
            .sum()
    })
}

/// Runs the shell and gives back what it printed.
fn ask(launch: &Launch) -> Result<String, String> {
    use std::io::Read;
    if !launch.program.is_file() {
        return Err(format!("{} isn't there", launch.program.display()));
    }
    let mut child = crate::migrate::start(launch, Stdio::null(), Stdio::piped())?;
    let errors = crate::migrate::errors_of(&mut child);
    let mut bytes = Vec::new();
    if let Some(mut out) = child.stdout.take() {
        out.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    }
    crate::migrate::ended(child, launch, errors)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Runs one of the tools to its end, with its password on its standard input, `every` second or so;
/// a stop ends it if it `stops`.
fn run(
    launch: &Launch,
    password: Option<&str>,
    stops: bool,
    every: &mut dyn FnMut(),
) -> Result<(), String> {
    use std::io::Write;
    let mut child = crate::migrate::start(launch, Stdio::piped(), Stdio::null())?;
    // It reads a folder, not a pipe of Kiln's: it would go on filling a database without Kiln.
    #[cfg(windows)]
    let _tied = kiln_sys::win::KillOnCloseJob::new()
        .and_then(|job| job.assign(&child).map(|()| job))
        .ok();
    if let (Some(mut to), Some(password)) = (child.stdin.take(), password) {
        // One that ended already says why itself.
        let _ = writeln!(to, "{password}");
    }
    let errors = crate::migrate::errors_of(&mut child);
    let mut turns = 0_u32;
    while child.try_wait().map_err(|e| e.to_string())?.is_none() {
        std::thread::sleep(Duration::from_millis(50));
        if stops && let Err(why) = crate::stop::check() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(why);
        }
        turns += 1;
        if turns.is_multiple_of(20) {
            every();
        }
    }
    crate::migrate::ended(child, launch, errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collections_that_would_be_one_file_are_refused() {
        let names = |all: &[&str]| all.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        assert_eq!(same_file(&names(&["users", "posts"])), None);
        assert!(
            same_file(&names(&["users", "Users"]))
                .unwrap()
                .contains("users")
        );
    }

    #[test]
    fn a_scratch_is_gone_unless_it_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("ours--shop--1.part");
        std::fs::create_dir(&folder).unwrap();
        let mut kept = Scratch(folder.clone());
        let stays = keep(&mut kept);
        drop(kept);
        assert_eq!(stays, dir.path().join("ours--shop--1"));
        assert!(stays.is_dir() && !folder.exists());
        drop(Scratch(stays.clone()));
        assert!(!stays.exists());
    }

    #[test]
    fn only_what_no_copy_is_working_on_is_cleared_away() {
        let dir = tempfile::tempdir().unwrap();
        let running = Running::begin(dir.path()).unwrap();
        let mine = dir
            .path()
            .join(format!("ours--shop--{}.part", running.stamp));
        let left = dir.path().join("ours--a--b--20260101-000000-1.part");
        let kept = dir.path().join("ours--shop--20260101-000000-1");
        for folder in [&mine, &left, &kept] {
            std::fs::create_dir(folder).unwrap();
        }
        std::fs::write(dir.path().join("20260101-000000-1.running"), "").unwrap();
        std::fs::write(dir.path().join("ours--shop.unfinished"), "").unwrap();
        clear_leftovers(dir.path());
        assert!(mine.is_dir() && kept.is_dir() && !left.exists());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 4);
        drop(running);
        clear_leftovers(dir.path());
        assert!(!mine.exists() && kept.is_dir());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
