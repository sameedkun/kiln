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
    address: String,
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
    let address = tools::address(port, dirs.auth.as_ref());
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
        address,
        has,
    })
}

impl Server {
    pub fn is(&self) -> String {
        format!("MongoDB {}", self.has.version)
    }

    fn look_again(&self) -> Result<Look, String> {
        tools::read_look(&ask(&tools::look(&self.dirs, &self.address))?)
    }

    fn drop_database(&self, name: &str) -> Result<(), String> {
        let out = ask(&tools::drop_database(&self.dirs, &self.address, name))?;
        if tools::dropped(&out) {
            Ok(())
        } else {
            Err("the server didn't say that it is gone".to_owned())
        }
    }
}

/// Whether databases can go from one to the other at all.
pub fn fit(from: &Server, to: &Server) -> Result<Fit, String> {
    let mut fit = Fit::default();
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
            let target = target(
                dest.has.has(&to).is_some(),
                Note::path(dir, &dest.name, &to).exists(),
            );
            why.extend(tools::check_source_name(&d.name).err());
            why.extend(same_file(&d.collections));
            if to.contains('$') {
                why.push(format!(
                    "a MongoDB database can't be called {to}, with a $: copy it under another name (--as)"
                ));
            } else if let Err(e) = crate::dump::strict_name(&to) {
                why.push(format!("{e}, and copy it under another name (--as)"));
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

/// A file or folder that is gone again at the end, whatever that is.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        if self.0.is_dir() {
            let _ = std::fs::remove_dir_all(&self.0);
        } else {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}

/// The file that tells the tools where a server is, with its password.
fn address_file(dir: &Path, stamp: &str, server: &Server) -> Result<Scratch, String> {
    use std::io::Write;
    let path = dir.join(format!("{}--{stamp}.address", server.name));
    let cannot = |e: std::io::Error| format!("cannot write {}: {e}", path.display());
    let mut file = std::fs::File::create_new(&path).map_err(cannot)?;
    let scratch = Scratch(path.clone());
    file.write_all(tools::config(&server.address).as_bytes())
        .map_err(cannot)?;
    Ok(scratch)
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
    let stamp = format!(
        "{}-{}",
        crate::snapshot::stamp_of(time::OffsetDateTime::now_utc()),
        std::process::id()
    );
    let (theirs, ours) = (
        address_file(dir, &stamp, source)?,
        address_file(dir, &stamp, dest)?,
    );
    let mut loaded_from = Scratch(dir.join(format!("{}--{to}--{stamp}.dump", dest.name)));
    let bytes = item.database.bytes;

    // Before anything is made: a source that can't be dumped changes nothing.
    let label = format!("Reading {name}");
    item.begins("reading", &label);
    let folder = loaded_from.0.clone();
    run(
        &tools::dump(&services, &theirs.0, name, &folder),
        &mut || {
            show(&label, size_of(&folder.join(name)), bytes);
        },
    )?;
    let loaded = tools::read(&folder, name, &mut |_| crate::stop::check())?;
    let unseen = tools::unseen(&item.database.tables, &loaded);

    let note = Note::take(dir, &dest.name, to)?;
    // Asked again now, by the server itself: one made since the plan isn't Kiln's to fill.
    let there = dest.look_again()?;
    if let Some(there) = there.has(to) {
        if item.target != Target::Unfinished {
            note.done();
            return Err(format!(
                "{} got a database called {to} in the meantime; Kiln left it alone",
                dest.name
            ));
        }
        // Someone may have used it since.
        let kept = dir
            .join("kept")
            .join(format!("{}--{to}--{stamp}", dest.name));
        run(
            &tools::dump(&services, &ours.0, &there.name, &kept),
            &mut || {},
        )
        .map_err(|e| format!("cannot keep what is in the unfinished {to}: {e}"))?;
        say!("Kept what was in the unfinished {to}: {}.", kept.display());
        dest.drop_database(&there.name)?;
    }

    let label = format!("Loading {to}");
    item.begins("loading", &label);
    let restore = tools::restore(&services, &ours.0, &folder, name, to);
    if let Err(e) = run(&restore, &mut || {}) {
        return Err(undo(dest, to, note, &e));
    }
    // From here on the database is whole, whatever the comparison says.
    note.done();

    let label = format!("Checking {to}");
    item.begins("checking", &label);
    let copied = read_back(&services, &ours.0, to, dir, &stamp, &label, bytes);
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

/// The dump stays: it explains a difference, or was asked for.
fn keep(scratch: &mut Scratch) -> PathBuf {
    std::mem::take(&mut scratch.0)
}

/// Dumps the copy and reads that.
fn read_back(
    services: &Path,
    config: &Path,
    to: &str,
    dir: &Path,
    stamp: &str,
    label: &str,
    bytes: u64,
) -> Result<Contents, String> {
    let again = Scratch(dir.join(format!("{to}--{stamp}.check")));
    run(&tools::dump(services, config, to, &again.0), &mut || {
        show(label, size_of(&again.0.join(to)), bytes);
    })?;
    tools::read(&again.0, to, &mut |_| crate::stop::check())
}

/// Takes away the database Kiln made for a copy that failed; the error, for the user. If it can't,
/// the note stays, and the next try replaces it.
fn undo(dest: &Server, database: &str, note: Note, error: &str) -> String {
    let why = if crate::stop::asked() {
        crate::stop::WHY
    } else {
        error
    };
    match dest.drop_database(database) {
        Ok(()) => {
            note.done();
            format!("{why}\nNothing of it was kept on {}.", dest.name)
        }
        Err(e) => format!(
            "{why}\nAn unfinished {database} is left on {}, as it couldn't be removed: {e}. Copying it again replaces it.",
            dest.name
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

/// Runs one of the tools to its end, `every` second or so; a stop ends it.
fn run(launch: &Launch, every: &mut dyn FnMut()) -> Result<(), String> {
    let mut child = crate::migrate::start(launch, Stdio::null(), Stdio::null())?;
    let errors = crate::migrate::errors_of(&mut child);
    let mut turns = 0_u32;
    while child.try_wait().map_err(|e| e.to_string())?.is_none() {
        std::thread::sleep(Duration::from_millis(50));
        if let Err(why) = crate::stop::check() {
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
        let (file, folder) = (dir.path().join("a"), dir.path().join("b"));
        std::fs::write(&file, "").unwrap();
        std::fs::create_dir(&folder).unwrap();
        drop(Scratch(file.clone()));
        let mut kept = Scratch(folder.clone());
        assert_eq!(keep(&mut kept), folder);
        drop(kept);
        assert!(!file.exists() && folder.is_dir());
        drop(Scratch(folder.clone()));
        assert!(!folder.exists());
    }
}
