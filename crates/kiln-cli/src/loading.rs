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
pub(crate) const FOR_SHUTDOWN: Duration = Duration::from_mins(10);
/// A file's name can have 255 characters, and ours have two names in them.
const LONGEST_PART: usize = 90;

/// `text` as a part of a file's name: nothing in it means anything to a file system. Capitals are
/// written out too, as Windows takes `Shop` and `shop` for one file and `PostgreSQL` for two databases.
fn part(text: &str) -> String {
    use std::fmt::Write;
    let out = text.bytes().fold(String::new(), |mut out, byte| {
        if byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'.') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02x}");
        }
        out
    });
    if out.len() <= LONGEST_PART {
        return out;
    }
    let sum = kiln_pki::sha256_fingerprint(text.as_bytes())
        .replace(':', "")
        .to_lowercase();
    format!("{}%{}", &out[..40], &sum[..40])
}

/// `-` is written as `%2d` in both parts, so this comes only between them.
fn key(instance: &str, database: Option<&str>) -> String {
    format!(
        "{}--{}",
        part(instance),
        database.map_or(String::new(), part)
    )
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
        // A copy the user stops is waiting here as well.
        crate::stop::check()?;
        // A look at it, or two changes in a row, take a moment.
        if !said && began.elapsed() > Duration::from_millis(500) {
            said = true;
            say_err!("{waiting}");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A turn at a database, for as long as this lives. A server has two locks: `server`, which only a
/// load of the whole server has alone, and `filling`, which every load has a share of, so that a dump
/// of the whole server can wait for them all without keeping other readers out.
pub(crate) struct Turn {
    _held: Vec<File>,
}

fn server_lock(dir: &Path, instance: &str) -> PathBuf {
    dir.join(format!("server--{}.lock", part(instance)))
}

fn filling_lock(dir: &Path, instance: &str) -> PathBuf {
    dir.join(format!("filling--{}.lock", part(instance)))
}

/// One lock for `Shop` and `shop`: on most servers they are one database, and where they are two, one
/// waits for the other.
fn database_lock(dir: &Path, instance: &str, database: &str) -> PathBuf {
    let database = database.to_lowercase();
    dir.join(format!("database--{}.lock", key(instance, Some(&database))))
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
    let waiting = database.map_or_else(
        || format!("Waiting for what is being loaded on {instance}…"),
        |d| format!("Waiting for {d} on {instance}, which is being loaded…"),
    );
    let second = match database {
        Some(database) => (database_lock(dir, instance, database), false),
        None => (filling_lock(dir, instance), true),
    };
    all(
        &[(server_lock(dir, instance), false), second],
        wait,
        &waiting,
    )
}

/// Every one of `locks`, in this order; None when one of them isn't free within `wait`.
fn all(locks: &[(PathBuf, bool)], wait: Wait, waiting: &str) -> Result<Option<Turn>, String> {
    let mut held = Vec::new();
    for (path, alone) in locks {
        match lock(path, *alone, wait, waiting)? {
            Some(file) => held.push(file),
            None => return Ok(None),
        }
    }
    Ok(Some(Turn { _held: held }))
}

/// A turn to fill `database`, or without one what a dump of the whole server has in it.
///
/// # Errors
/// It is being read, and still is after half a minute: nothing was changed yet.
pub(crate) fn to_fill(instance: &str, database: Option<&str>) -> Result<Turn, String> {
    turn_to_fill(&locks()?, instance, database, Wait::UpTo(FOR_READERS))
}

/// [`to_fill`], for a copy, which holds up nothing else while it waits: until it is free.
pub(crate) fn to_fill_with_a_copy(instance: &str, database: &str) -> Result<Turn, String> {
    turn_to_fill(&locks()?, instance, Some(database), Wait::Long)
}

fn turn_to_fill(
    dir: &Path,
    instance: &str,
    database: Option<&str>,
    wait: Wait,
) -> Result<Turn, String> {
    let what = database.map_or_else(
        || format!("a database on {instance}"),
        |d| format!("{d} on {instance}"),
    );
    let waiting = format!("Waiting for a dump, a snapshot or a copy of {what} to finish…");
    let whole = database.is_none();
    let mut locks = vec![
        (server_lock(dir, instance), whole),
        (filling_lock(dir, instance), whole),
    ];
    locks.extend(database.map(|d| (database_lock(dir, instance, d), true)));
    all(&locks, wait, &waiting)?.ok_or_else(|| {
        format!(
            "{what} is being read by a dump, a snapshot or a copy, so Kiln didn't begin: try again when that has finished"
        )
    })
}

/// One filling that never finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Attempt {
    /// What it was, e.g. `a rollback to shop--….sql`.
    pub what: String,
    /// The snapshot of what the database held before it, if it held anything.
    pub before: Option<String>,
    /// When it began, as in a snapshot's name.
    pub began: String,
}

/// A database that a filling left half-way, or a server whose whole dump was being loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Left {
    pub instance: String,
    pub database: Option<String>,
    /// Oldest first, and never empty. Only before the first was the database surely whole; what a later
    /// one found may have been a part, or weeks of work since.
    pub attempts: Vec<Attempt>,
}

impl Left {
    fn of(note: &Value) -> Option<Self> {
        let word = |of: &Value, key: &str| of[key].as_str().map(str::to_owned);
        let attempts: Vec<Attempt> = note["attempts"]
            .as_array()?
            .iter()
            .filter_map(|a| {
                Some(Attempt {
                    what: word(a, "what")?,
                    before: word(a, "before"),
                    began: word(a, "began")?,
                })
            })
            .collect();
        (!attempts.is_empty()).then_some(Self {
            instance: word(note, "instance")?,
            database: word(note, "database"),
            attempts,
        })
    }

    pub(crate) fn json(&self) -> Value {
        json!({
            "instance": self.instance,
            "database": self.database,
            "attempts": self.attempts.iter().map(|a| json!({
                "what": a.what,
                "before": a.before,
                "began": a.began,
            })).collect::<Vec<_>>(),
        })
    }

    /// The snapshots it names: what there is to go back to.
    pub(crate) fn snapshots(&self) -> Vec<&str> {
        self.attempts
            .iter()
            .filter_map(|a| a.before.as_deref())
            .collect()
    }

    /// What is wrong, in one sentence without its end.
    pub(crate) fn says(&self) -> String {
        let what = self.attempts.last().map_or("a load", |a| &a.what);
        let on = &self.instance;
        match &self.database {
            Some(name) => {
                format!("{name} on {on} may be only partly there: {what} never finished")
            }
            None => {
                format!("Databases on {on} may be only partly there: {what} never finished")
            }
        }
    }

    /// The snapshots to go back to, for data that Kiln won't have any more.
    pub(crate) fn held(&self) -> String {
        match self.snapshots()[..] {
            [] => "There is no snapshot from before".to_owned(),
            ref files => format!("Its snapshots from before: {}", files.join(", ")),
        }
    }

    /// How to put it right.
    pub(crate) fn way_out(&self) -> String {
        let on = &self.instance;
        let Some(name) = &self.database else {
            return format!("Load it again. If all is right as it is: `kiln db accept {on}`");
        };
        let mut ways = Vec::new();
        for (n, attempt) in self.attempts.iter().enumerate() {
            let Some(before) = &attempt.before else {
                continue;
            };
            ways.push(if n == 0 {
                format!("What it held before: `kiln db rollback {on} {before}`")
            } else {
                format!("What was there before the next one, perhaps a part: `kiln db rollback {on} {before}`")
            });
        }
        if ways.is_empty() {
            ways.push(format!(
                "Delete it, then load it again: `kiln db drop {on} {name}`"
            ));
        }
        ways.push(format!(
            "If it is right as it is: `kiln db accept {on} {name}`"
        ));
        ways.join(". ")
    }
}

/// A database that is being filled: its turn, and the note that stays if this program ends before
/// it says how the filling went.
pub(crate) struct Filling {
    note: PathBuf,
    /// What was known of an earlier one that was cut off.
    earlier: Option<Left>,
    turn: Turn,
}

/// Begins to fill `database`, or without one what a dump of the whole server has in it. `before` is the
/// snapshot of what it holds now.
pub(crate) fn begin(
    instance: &str,
    database: Option<&str>,
    what: &str,
    before: Option<&Path>,
) -> Result<Filling, String> {
    let turn = to_fill(instance, database)?;
    begin_with(turn, instance, database, what, before)
}

/// [`begin`], in a turn the caller has.
pub(crate) fn begin_with(
    turn: Turn,
    instance: &str,
    database: Option<&str>,
    what: &str,
    before: Option<&Path>,
) -> Result<Filling, String> {
    let attempt = Attempt {
        what: what.to_owned(),
        before: before
            .and_then(Path::file_name)
            .map(|f| f.to_string_lossy().into_owned()),
        began: crate::snapshot::stamp_of(time::OffsetDateTime::now_utc()),
    };
    let dir = made(notes()?)?;
    begin_in(&dir, turn, instance, database, attempt, exact(instance))
}

fn begin_in(
    dir: &Path,
    turn: Turn,
    instance: &str,
    database: Option<&str>,
    attempt: Attempt,
    exact: bool,
) -> Result<Filling, String> {
    let mut known = about(dir, instance, database, exact);
    // One of exactly this name first.
    known.sort_by_key(|(_, l)| l.database.as_deref() != database);
    let earlier = (!known.is_empty()).then(|| known.remove(0));
    let (note, earlier) = match earlier {
        Some((path, left)) => (path, Some(left)),
        None => (dir.join(format!("{}.json", key(instance, database))), None),
    };
    let mut left = earlier.clone().unwrap_or_else(|| Left {
        instance: instance.to_owned(),
        database: database.map(str::to_owned),
        attempts: Vec::new(),
    });
    left.attempts.push(attempt);
    write(&note, &left)?;
    Ok(Filling {
        note,
        earlier,
        turn,
    })
}

/// Writes the note, on the disk before anything is changed.
fn write(path: &Path, left: &Left) -> Result<(), String> {
    use std::io::Write;
    // Under another name first: half a note would say nothing.
    let new = path.with_extension("new");
    let put = || {
        let mut file = File::create(&new)?;
        file.write_all(left.json().to_string().as_bytes())?;
        file.sync_all()?;
        drop(file);
        kiln_sys::rename_replace(&new, path)
    };
    put().map_err(|e| format!("cannot write {}: {e}", path.display()))
}

impl Filling {
    /// The database is whole, whatever it was before.
    pub(crate) fn done(self) {
        let _ = std::fs::remove_file(&self.note);
        drop(self.turn);
    }

    /// It wasn't there, and is whole as the file or the copy has it. That may be less than an earlier one
    /// held that was cut off: the snapshots from before that are kept.
    pub(crate) fn replaced(self) -> Result<(), String> {
        if let Some(left) = &self.earlier {
            keep_snapshots(left)?;
        }
        self.done();
        Ok(())
    }

    /// The database is as it was before this filling, or as good: what was known of an earlier one that
    /// was cut off still holds. Answers whether there is something.
    pub(crate) fn put_back(self) -> bool {
        let Some(earlier) = &self.earlier else {
            self.done();
            return false;
        };
        // If it can't be written, the note says more than it needs to.
        let _ = write(&self.note, earlier);
        true
    }

    /// Whether the database may have been only a part by `stamp`, when a snapshot was taken.
    pub(crate) fn was_partial(&self, stamp: &str) -> bool {
        self.earlier
            .as_ref()
            .is_some_and(|l| l.attempts[0].began.as_str() < stamp)
    }
}

/// Whether `Shop` and `shop` are two databases on `instance`.
pub(crate) fn exact(instance: &str) -> bool {
    crate::web::open_store()
        .and_then(|store| crate::service::record_of(&store, instance))
        .is_ok_and(|record| record.kind == "postgres")
}

/// The notes in `dir` about `database`, whether it is being filled or not.
fn about(dir: &Path, instance: &str, database: Option<&str>, exact: bool) -> Vec<(PathBuf, Left)> {
    let same = |other: Option<&str>| match (other, database) {
        (Some(a), Some(b)) => a == b || !exact && a.eq_ignore_ascii_case(b),
        (a, b) => a == b,
    };
    let mut all = read_all(dir);
    all.retain(|(_, l)| l.instance == instance && same(l.database.as_deref()));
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
    about(&notes, instance, Some(database), exact(instance))
        .into_iter()
        .map(|(_, left)| left)
        .find(|left| !is_filled(&locks, left))
}

/// Refuses a copy out of a database that was left half-way: it would be taken for the whole.
pub(crate) fn whole(instance: &str, database: &str) -> Result<(), String> {
    let found = left(instance, database)
        .or_else(|| left_on(instance).into_iter().find(|l| l.database.is_none()));
    match found {
        None => Ok(()),
        Some(left) => Err(format!(
            "{}, so nothing is copied from it. {}",
            left.says(),
            left.way_out()
        )),
    }
}

/// Every database of `instance` that was left half-way.
pub(crate) fn left_on(instance: &str) -> Vec<Left> {
    let mut all = all_left();
    all.retain(|l| l.instance == instance);
    all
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
    let path = match &left.database {
        Some(database) => database_lock(locks, &left.instance, database),
        None => server_lock(locks, &left.instance),
    };
    matches!(lock(&path, false, Wait::No, ""), Ok(None))
}

/// Waits until no database is being filled, or the time is over: for what stops the servers.
pub(crate) fn wait_for_all(most: Duration) {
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
        if began.elapsed() > most {
            crate::out::warning("It is still being loaded; stopping anyway.");
            return;
        }
        for one in running {
            let name = (one.instance.clone(), one.database.clone());
            if !said.contains(&name) {
                say!(
                    "Waiting for {}{}: {} is running.",
                    one.database.map_or(String::new(), |d| format!("{d} on ")),
                    one.instance,
                    one.attempts.last().map_or("a load", |a| &a.what)
                );
                said.push(name);
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// A whole copy has taken the place of `database`: what was known of an earlier load is over, and the
/// snapshots from before that are kept. The caller has the database's turn, so nothing else fills it.
pub(crate) fn replaced_by_a_copy(instance: &str, database: &str) -> Result<(), String> {
    for (_, left) in about(&notes()?, instance, Some(database), exact(instance)) {
        keep_snapshots(&left)?;
    }
    forget(instance, Some(database));
    Ok(())
}

/// The snapshots `left` names, kept for good.
pub(crate) fn keep_snapshots(left: &Left) -> Result<(), String> {
    for file in left.snapshots() {
        crate::snapshot::keep_if_there(&left.instance, file)?;
    }
    Ok(())
}

/// The database is gone, or whole again without a [`Filling`].
pub(crate) fn forget(instance: &str, database: Option<&str>) {
    let Ok(dir) = notes() else { return };
    for (path, _) in about(&dir, instance, database, exact(instance)) {
        let _ = std::fs::remove_file(path);
    }
}

/// A snapshot has another name now.
pub(crate) fn renamed(instance: &str, database: &str, old: &str, new: &str) {
    let Ok(dir) = notes() else { return };
    for (path, mut left) in about(&dir, instance, Some(database), exact(instance)) {
        for attempt in &mut left.attempts {
            if attempt.before.as_deref() == Some(old) {
                attempt.before = Some(new.to_owned());
            }
        }
        let _ = write(&path, &left);
    }
}

/// `kiln db accept <instance> [database]`: it is right as it is. The snapshots from before are kept.
pub(crate) fn accept(instance: &str, database: Option<&str>) -> Result<(), String> {
    let found = left_on(instance)
        .into_iter()
        .find(|l| match (l.database.as_deref(), database) {
            (Some(a), Some(b)) => a == b || !exact(instance) && a.eq_ignore_ascii_case(b),
            (a, b) => a == b,
        });
    let Some(left) = found else {
        return Err(format!(
            "Kiln knows of nothing that was cut off{} on {instance}",
            database.map_or(String::new(), |d| format!(" in {d}"))
        ));
    };
    keep_snapshots(&left)?;
    forget(instance, database);
    say!(
        "{} is taken for whole.",
        database.map_or_else(
            || format!("Everything on {instance}"),
            |d| format!("{d} on {instance}")
        )
    );
    Ok(())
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

    /// On Linux a program another test starts holds a copy of a lock until it runs, so one just let go
    /// can be held for a moment more.
    const SOON: Duration = Duration::from_millis(300);

    fn attempt(before: Option<&str>, began: &str) -> Attempt {
        Attempt {
            what: "a rollback to x.sql".into(),
            before: before.map(str::to_owned),
            began: began.into(),
        }
    }

    #[test]
    fn readers_share_a_database_and_a_filling_has_it_alone() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let read = |db| turn_to_read(dir, "mysql-9.7", db, Wait::UpTo(SOON)).unwrap();
        let fill = |db| turn_to_fill(dir, "mysql-9.7", db, Wait::UpTo(SOON));

        let first = read(Some("shop")).expect("a reader");
        let second = read(Some("Shop")).expect("another beside it");
        let busy = fill(Some("shop")).err().expect("it is being read");
        assert!(busy.contains("didn't begin"), "{busy}");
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
            turn_to_read(dir, "mariadb-11.8", Some("shop"), Wait::UpTo(SOON))
                .unwrap()
                .is_some(),
            "another server"
        );
        drop((filling, other));

        // A long dump of the whole server is in no other reader's way.
        let whole = read(None).expect("the whole server");
        assert!(read(Some("shop")).is_some());
        assert!(fill(Some("shop")).is_err());
        assert!(fill(None).is_err());
        drop(whole);
        let whole = fill(None).expect("a load of the whole server");
        assert!(read(Some("shop")).is_none());
        assert!(fill(Some("shop")).is_err());
        drop(whole);
        assert!(fill(Some("shop")).is_ok());
    }

    /// The notes and locks of a `mysql-9.7`.
    struct Server(tempfile::TempDir, tempfile::TempDir);

    impl Server {
        fn new() -> Self {
            Self(tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap())
        }

        fn begin(&self, database: Option<&str>, attempt: Attempt) -> Filling {
            let turn =
                turn_to_fill(self.1.path(), "mysql-9.7", database, Wait::UpTo(SOON)).unwrap();
            begin_in(self.0.path(), turn, "mysql-9.7", database, attempt, false).unwrap()
        }

        fn running(&self) -> usize {
            with_notes(self.0.path(), self.1.path(), true).len()
        }

        /// What was cut off, once nothing runs any more.
        fn left(&self) -> Vec<Left> {
            let began = Instant::now();
            while self.running() > 0 && began.elapsed() < Duration::from_secs(2) {
                std::thread::sleep(Duration::from_millis(20));
            }
            with_notes(self.0.path(), self.1.path(), false)
        }
    }

    #[test]
    fn a_note_without_a_program_behind_it_is_of_a_filling_that_was_cut_off() {
        let server = Server::new();
        let first = attempt(Some("good.sql"), "20261226-120000");
        let filling = server.begin(Some("Shop"), first.clone());
        assert_eq!(server.running(), 1);
        assert!(!filling.was_partial("20261226-130000"));
        drop(filling); // as when the program ends
        assert_eq!(server.left()[0].attempts, std::slice::from_ref(&first));

        // One that fails and is put back doesn't make it whole.
        let next = attempt(Some("a-part.sql"), "20261227-120000");
        let filling = server.begin(Some("shop"), next.clone());
        assert!(filling.was_partial("20261226-130000"));
        assert!(!filling.was_partial("20261226-110000"), "taken before");
        assert!(
            !filling.was_partial("20261226-120000"),
            "just before, for it"
        );
        assert!(filling.put_back());
        assert_eq!(server.left()[0].attempts, std::slice::from_ref(&first));

        // Cut off again: both snapshots are named, and which is which.
        drop(server.begin(Some("shop"), next.clone()));
        let left = server.left();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].attempts, [first, next.clone()]);
        assert_eq!(left[0].snapshots(), ["good.sql", "a-part.sql"]);
        let way = left[0].way_out();
        assert!(way.contains("What it held before: `kiln db rollback mysql-9.7 good.sql`"));
        assert!(way.contains("perhaps a part: `kiln db rollback mysql-9.7 a-part.sql`"));

        server.begin(Some("SHOP"), next).done();
        assert_eq!(server.left(), []);
        // Nothing was known before: as before is whole.
        let filling = server.begin(Some("shop"), attempt(None, "20261228-120000"));
        assert!(!filling.put_back());
        assert_eq!(server.left(), []);
    }

    #[test]
    fn what_a_new_database_held_is_never_said_to_be_the_good_one() {
        let server = Server::new();
        drop(server.begin(Some("shop"), attempt(None, "20261226-120000")));
        drop(server.begin(Some("shop"), attempt(Some("a-part.sql"), "20261226-130000")));
        let way = server.left()[0].way_out();
        assert!(!way.contains("What it held before"), "{way}");
        assert!(way.contains("perhaps a part"), "{way}");
    }

    #[test]
    fn a_load_of_a_whole_server_is_known_too_and_other_files_say_nothing() {
        let server = Server::new();
        let filling = server.begin(None, attempt(None, "20261226-120000"));
        assert_eq!(server.running(), 1);
        drop(filling);
        let left = server.left();
        assert!(left[0].says().starts_with("Databases on mysql-9.7"));
        assert!(left[0].way_out().contains("`kiln db accept mysql-9.7`"));
        std::fs::write(server.0.path().join("x.json"), "{\"inst").unwrap();
        std::fs::write(server.0.path().join("y.json"), "{\"instance\":\"a\"}").unwrap();
        assert_eq!(server.left().len(), 1);
        // Where capitals make another database, it has a note of its own.
        let dir = server.0.path();
        let one = |name: &str, exact| {
            let turn = turn_to_fill(server.1.path(), "pg", Some(name), Wait::UpTo(SOON)).unwrap();
            let attempt = attempt(None, "20261226-120000");
            drop(begin_in(dir, turn, "pg", Some(name), attempt, exact).unwrap());
        };
        one("shop", true);
        one("Shop", true);
        assert_eq!(about(dir, "pg", Some("Shop"), true).len(), 1);
        assert_eq!(about(dir, "pg", Some("Shop"), false).len(), 2);
    }

    #[test]
    fn any_name_is_a_file_name_of_its_own() {
        let long = "数据库".repeat(20);
        let other = format!("{long}x");
        let names = [
            "shop", "Shop", "my-blog", "a--b", "a/b\\c:d", "läden", "100%", "a b", &long, &other,
        ];
        let mut seen = std::collections::BTreeSet::new();
        for name in names {
            let part = part(name);
            assert!(!part.contains(['/', '\\', ':', ' ', '-']), "{part}");
            assert!(part.len() <= LONGEST_PART, "{part}");
            assert!(seen.insert(part));
        }
        assert_ne!(key("a--b", Some("c")), key("a", Some("b--c")));
    }
}
