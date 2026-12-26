//! One use of a database at a time (ADR 0116): what reads a database waits while Kiln fills it, and
//! a filling that was cut off is known afterwards.
//!
//! Two files for each database. Its lock, in `<state>/locks`, is held while it is filled or read,
//! and is let go however the program ends. The note, in Kiln's own folder, says that a filling was
//! begun, and is deleted when the database is whole: one without a program that holds the lock is
//! of a database that may lack a part.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// How long a filling waits for a dump that has begun. It holds up every other change meanwhile.
const FOR_READERS: Duration = Duration::from_secs(30);
/// How long `kiln shutdown` waits for a database to be whole. What is cut off can be put right.
const FOR_SHUTDOWN: Duration = Duration::from_mins(30);

/// `text` as a part of a file's name: nothing in it means anything to a file system. Capitals are
/// written out too, as Windows takes `Shop` and `shop` for one file and `PostgreSQL` for two databases.
fn part(text: &str) -> String {
    use std::fmt::Write;
    text.bytes().fold(String::new(), |mut out, byte| {
        if byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'.') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02x}");
        }
        out
    })
}

/// `-` is written as `%2d` in both parts, so this comes only between them.
fn key(instance: &str, database: &str) -> String {
    format!("{}--{}", part(instance), part(database))
}

fn locks() -> Result<PathBuf, String> {
    made(
        kiln_state::default_state_dir()
            .ok_or("cannot determine the state directory")?
            .join("locks"),
    )
}

fn notes() -> Result<PathBuf, String> {
    Ok(kiln_state::default_local_dir()
        .ok_or("cannot determine Kiln's data folder")?
        .join("loading"))
}

fn made(dir: PathBuf) -> Result<PathBuf, String> {
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    Ok(dir)
}

/// How long to wait for whoever else uses a database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wait {
    /// A filling ends, and a reader has nothing better to do.
    Long,
    UpTo(Duration),
    No,
}

/// The lock at `path`, alone or beside others; None when it isn't free within `wait`.
fn lock(path: &Path, alone: bool, wait: Wait, waiting: &str) -> Result<Option<File>, String> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    let began = Instant::now();
    let mut said = false;
    loop {
        match if alone {
            file.try_lock()
        } else {
            file.try_lock_shared()
        } {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(e)) => {
                return Err(format!("cannot lock {}: {e}", path.display()));
            }
        }
        let over = match wait {
            Wait::Long => false,
            Wait::UpTo(most) => began.elapsed() >= most,
            Wait::No => true,
        };
        if over {
            return Ok(None);
        }
        // A look at it, or two changes in a row, take a moment.
        if !said && began.elapsed() > Duration::from_millis(500) {
            said = true;
            say_err!("{waiting}");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A turn at a database, for as long as this lives. Of the server's lock every use of one
/// database has a share; what is about the whole server has it alone.
pub(crate) struct Turn {
    _server: File,
    _database: Option<File>,
}

fn server_lock(dir: &Path, instance: &str) -> PathBuf {
    dir.join(format!("server--{}.lock", part(instance)))
}

/// One lock for `Shop` and `shop`: on most servers they are one database, and where they are two, one
/// waits for the other.
fn database_lock(dir: &Path, instance: &str, database: &str) -> PathBuf {
    let database = database.to_lowercase();
    dir.join(format!("database--{}.lock", key(instance, &database)))
}

/// A turn to read `database`, or without one the whole server, once Kiln isn't filling it.
pub(crate) fn to_read(instance: &str, database: Option<&str>) -> Result<Turn, String> {
    turn_to_read(&locks()?, instance, database, Wait::Long)?
        .ok_or_else(|| format!("{instance} is in use"))
}

/// [`to_read`], for something that can come back later: None while the database is being filled.
pub(crate) fn to_read_now(instance: &str, database: &str) -> Result<Option<Turn>, String> {
    turn_to_read(&locks()?, instance, Some(database), Wait::No)
}

fn turn_to_read(
    dir: &Path,
    instance: &str,
    database: Option<&str>,
    wait: Wait,
) -> Result<Option<Turn>, String> {
    let waiting = format!("Waiting for a load into {instance} to finish…");
    let Some(server) = lock(
        &server_lock(dir, instance),
        database.is_none(),
        wait,
        &waiting,
    )?
    else {
        return Ok(None);
    };
    let Some(database) = database else {
        return Ok(Some(Turn {
            _server: server,
            _database: None,
        }));
    };
    let waiting = format!("Waiting for {database} on {instance}, which is being loaded…");
    Ok(lock(
        &database_lock(dir, instance, database),
        false,
        wait,
        &waiting,
    )?
    .map(|file| Turn {
        _server: server,
        _database: Some(file),
    }))
}

/// A turn to fill `database`, or without one what a dump of the whole server has in it.
///
/// # Errors
/// It is being read, and still is after half a minute: nothing was changed yet.
pub(crate) fn to_fill(instance: &str, database: Option<&str>) -> Result<Turn, String> {
    turn_to_fill(&locks()?, instance, database, FOR_READERS)
}

fn turn_to_fill(
    dir: &Path,
    instance: &str,
    database: Option<&str>,
    most: Duration,
) -> Result<Turn, String> {
    let what = database.map_or_else(
        || format!("a database on {instance}"),
        |d| format!("{d} on {instance}"),
    );
    let waiting = format!("Waiting for a dump, a snapshot or a copy of {what} to finish…");
    let busy = || {
        format!(
            "{what} is being read by a dump, a snapshot or a copy. Nothing was changed: try again when that has finished"
        )
    };
    let wait = Wait::UpTo(most);
    let server = lock(
        &server_lock(dir, instance),
        database.is_none(),
        wait,
        &waiting,
    )?
    .ok_or_else(busy)?;
    let database = database
        .map(|d| lock(&database_lock(dir, instance, d), true, wait, &waiting)?.ok_or_else(busy))
        .transpose()?;
    Ok(Turn {
        _server: server,
        _database: database,
    })
}

/// A filling that was begun and never finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Left {
    pub instance: String,
    pub database: String,
    /// What was filling it, e.g. `a rollback to shop--….sql`.
    pub what: String,
    /// The snapshot of what the database held before, if it held anything.
    pub before: Option<String>,
    /// When it began, as in a snapshot's name.
    pub began: String,
}

impl Left {
    fn of(note: &Value) -> Option<Self> {
        let word = |key: &str| note[key].as_str().map(str::to_owned);
        Some(Self {
            instance: word("instance")?,
            database: word("database")?,
            what: word("what")?,
            before: word("before"),
            began: word("began")?,
        })
    }

    pub(crate) fn json(&self) -> Value {
        json!({
            "instance": self.instance,
            "database": self.database,
            "what": self.what,
            "before": self.before,
            "began": self.began,
        })
    }

    /// What is wrong, in one sentence without its end.
    pub(crate) fn says(&self) -> String {
        format!(
            "{} on {} may be only partly there: {} never finished",
            self.database, self.instance, self.what
        )
    }

    /// How to put it right.
    pub(crate) fn way_out(&self) -> String {
        let (on, name) = (&self.instance, &self.database);
        match &self.before {
            Some(before) => format!(
                "What it held before: `kiln db rollback {on} {before}`. If it is right as it is, `kiln db keep {on} {before}` keeps that snapshot and ends this message"
            ),
            None => format!("Load it again, or delete it: `kiln db drop {on} {name}`"),
        }
    }
}

/// A database that is being filled: its turn, and the note that stays if this program ends before
/// [`Filling::done`].
pub(crate) struct Filling {
    note: PathBuf,
    turn: Turn,
}

/// Begins to fill `database`. `before` is the snapshot of what it holds now. If an earlier filling was
/// cut off, the snapshot from before that one stays the one to go back to: this one has only a part.
pub(crate) fn begin(
    instance: &str,
    database: &str,
    what: &str,
    before: Option<&Path>,
) -> Result<Filling, String> {
    let turn = to_fill(instance, Some(database))?;
    let left = Left {
        instance: instance.to_owned(),
        database: database.to_owned(),
        what: what.to_owned(),
        before: before
            .and_then(Path::file_name)
            .map(|f| f.to_string_lossy().into_owned()),
        began: crate::snapshot::stamp_of(time::OffsetDateTime::now_utc()),
    };
    let note = write(&made(notes()?)?, left, exact(instance))?;
    Ok(Filling { note, turn })
}

/// Whether `Shop` and `shop` are two databases on `instance`.
fn exact(instance: &str) -> bool {
    crate::web::open_store()
        .and_then(|store| crate::service::record_of(&store, instance))
        .is_ok_and(|record| record.kind == "postgres")
}

/// The notes in `dir` about `database`, whether it is being filled or not.
fn about(dir: &Path, instance: &str, database: &str, exact: bool) -> Vec<(PathBuf, Left)> {
    let same = |other: &str| other == database || !exact && other.eq_ignore_ascii_case(database);
    let mut all = read_all(dir);
    all.retain(|(_, l)| l.instance == instance && same(&l.database));
    all
}

fn read_all(dir: &Path) -> Vec<(PathBuf, Left)> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter_map(|p| read(&p).map(|left| (p, left)))
        .collect()
}

/// Writes the note, on the disk before anything is changed.
fn write(dir: &Path, mut left: Left, exact: bool) -> Result<PathBuf, String> {
    use std::io::Write;
    let path = dir.join(format!("{}.json", key(&left.instance, &left.database)));
    let earlier = about(dir, &left.instance, &left.database, exact);
    if let Some(before) = earlier.iter().find_map(|(_, l)| l.before.clone()) {
        left.before = Some(before);
    }
    // Under another name first: half a note would say nothing.
    let new = path.with_extension("new");
    let put = || {
        let mut file = File::create(&new)?;
        file.write_all(left.json().to_string().as_bytes())?;
        file.sync_all()?;
        drop(file);
        kiln_sys::rename_replace(&new, &path)
    };
    put().map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    for (other, _) in earlier.iter().filter(|(p, _)| *p != path) {
        let _ = std::fs::remove_file(other);
    }
    Ok(path)
}

impl Filling {
    /// The database is whole.
    pub(crate) fn done(self) {
        let _ = std::fs::remove_file(&self.note);
        drop(self.turn);
    }
}

fn read(path: &Path) -> Option<Left> {
    Left::of(&serde_json::from_slice(&std::fs::read(path).ok()?).ok()?)
}

/// Whether `database` was left half-way, by a filling that isn't running any more.
pub(crate) fn left(instance: &str, database: &str) -> Option<Left> {
    let (notes, locks) = (notes().ok()?, locks().ok()?);
    // Nearly always: nothing more to ask.
    if read_all(&notes).is_empty() {
        return None;
    }
    about(&notes, instance, database, exact(instance))
        .into_iter()
        .map(|(_, left)| left)
        .find(|left| !is_filled(&locks, left))
}

/// Refuses a copy out of a database that was left half-way: it would be taken for the whole.
pub(crate) fn whole(instance: &str, database: &str) -> Result<(), String> {
    match left(instance, database) {
        None => Ok(()),
        Some(left) => Err(format!(
            "{}, so nothing is copied from it. {}",
            left.says(),
            left.way_out()
        )),
    }
}

/// Every database that was left half-way.
pub(crate) fn all_left() -> Vec<Left> {
    match (notes(), locks()) {
        (Ok(notes), Ok(locks)) => with_notes(&notes, &locks, false),
        _ => Vec::new(),
    }
}

/// The databases with a note that are being filled now, or those that aren't.
fn with_notes(notes: &Path, locks: &Path, running: bool) -> Vec<Left> {
    let mut all: Vec<Left> = read_all(notes)
        .into_iter()
        .map(|(_, left)| left)
        .filter(|l| is_filled(locks, l) == running)
        .collect();
    all.sort_by(|a, b| (&a.instance, &a.database).cmp(&(&b.instance, &b.database)));
    all
}

/// Whether a program is filling it now.
fn is_filled(locks: &Path, left: &Left) -> bool {
    let path = database_lock(locks, &left.instance, &left.database);
    matches!(lock(&path, false, Wait::No, ""), Ok(None))
}

/// Waits until no database is being filled, or the time is over: for what stops the servers.
pub(crate) fn wait_for_all() {
    let (Ok(notes), Ok(locks)) = (notes(), locks()) else {
        return;
    };
    let began = Instant::now();
    let mut said = Vec::new();
    loop {
        let running = with_notes(&notes, &locks, true);
        if running.is_empty() {
            return;
        }
        if began.elapsed() > FOR_SHUTDOWN {
            crate::out::warning("It is still being loaded after half an hour; stopping anyway.");
            return;
        }
        for one in running {
            let name = (one.instance.clone(), one.database.clone());
            if !said.contains(&name) {
                say!(
                    "Waiting for {} on {}: {} is running.",
                    one.database,
                    one.instance,
                    one.what
                );
                said.push(name);
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The database is gone, or the user has said that it is right as it is.
pub(crate) fn forget(instance: &str, database: &str) {
    let Ok(dir) = notes() else { return };
    for (path, _) in about(&dir, instance, database, exact(instance)) {
        let _ = std::fs::remove_file(path);
    }
}

/// The service is gone from Kiln.
pub(crate) fn forget_service(instance: &str) {
    let Ok(dir) = notes() else { return };
    for (path, left) in read_all(&dir) {
        if left.instance == instance {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOON: Duration = Duration::from_millis(100);

    fn left_of(database: &str, before: Option<&str>) -> Left {
        Left {
            instance: "mysql-9.7".into(),
            database: database.into(),
            what: "a rollback to x.sql".into(),
            before: before.map(str::to_owned),
            began: "20261226-120000".into(),
        }
    }

    #[test]
    fn readers_share_a_database_and_a_filling_has_it_alone() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let read = |db| turn_to_read(dir, "mysql-9.7", db, Wait::No).unwrap();
        let fill = |db| turn_to_fill(dir, "mysql-9.7", db, SOON);

        let first = read(Some("shop")).expect("a reader");
        let second = read(Some("Shop")).expect("another beside it");
        let busy = fill(Some("shop")).err().expect("it is being read");
        assert!(busy.contains("Nothing was changed"), "{busy}");
        assert!(fill(None).is_err(), "nor the whole server");
        let other = fill(Some("blog")).expect("another database");
        drop((first, second));

        let filling = fill(Some("shop")).expect("free now");
        assert!(read(Some("shop")).is_none());
        assert!(
            read(None).is_none(),
            "a dump of the whole server has it too"
        );
        assert!(read(Some("blog")).is_none(), "that one is still filled");
        assert!(read(Some("news")).is_some());
        assert!(
            turn_to_read(dir, "mariadb-11.8", Some("shop"), Wait::No)
                .unwrap()
                .is_some(),
            "another server"
        );
        drop((filling, other));
        let whole = read(None).expect("the whole server");
        assert!(fill(Some("shop")).is_err());
        drop(whole);
        assert!(fill(Some("shop")).is_ok());
    }

    #[test]
    fn a_note_without_a_program_behind_it_is_of_a_filling_that_was_cut_off() {
        let (notes, locks) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (notes, locks) = (notes.path(), locks.path());
        let good = left_of("Shop", Some("shop--20261226-115900--before-rollback.sql"));
        let turn = turn_to_fill(locks, "mysql-9.7", Some("Shop"), SOON).unwrap();
        write(notes, good.clone(), false).unwrap();
        assert_eq!(with_notes(notes, locks, true), std::slice::from_ref(&good));
        assert_eq!(with_notes(notes, locks, false), []);
        drop(turn);
        assert_eq!(with_notes(notes, locks, false), std::slice::from_ref(&good));
        assert!(good.way_out().contains("kiln db rollback mysql-9.7 shop--"));

        // The next one is cut off too: what it found there was only a part.
        write(notes, left_of("shop", Some("a-part.sql")), false).unwrap();
        let left = with_notes(notes, locks, false);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].before, good.before);
        // Where capitals make another database, it has a note of its own.
        write(notes, left_of("SHOP", None), true).unwrap();
        assert_eq!(with_notes(notes, locks, false).len(), 2);
        assert_eq!(about(notes, "mysql-9.7", "SHOP", true).len(), 1);
        assert_eq!(about(notes, "mysql-9.7", "sHOP", false).len(), 2);
        // Half a note, or somebody else's file, says nothing.
        std::fs::write(notes.join("x.json"), "{\"inst").unwrap();
        assert_eq!(with_notes(notes, locks, false).len(), 2);
    }

    #[test]
    fn any_name_is_a_file_name_of_its_own() {
        let names = [
            "shop", "Shop", "my-blog", "a--b", "a/b\\c:d", "läden", "100%", "a b",
        ];
        let mut seen = std::collections::BTreeSet::new();
        for name in names {
            let part = part(name);
            assert!(!part.contains(['/', '\\', ':', ' ', '-']), "{part}");
            assert!(seen.insert(part));
        }
        assert_ne!(key("a--b", "c"), key("a", "b--c"));
    }
}
