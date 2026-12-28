//! The copy of the state from before its format changes ([ADR 0114]).
//!
//! [ADR 0114]: ../../../docs/adr/0114-a-copy-before-the-format-changes.md

use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

/// The folder beside the state that the copies are in.
pub const BEFORE_DIR: &str = "before";
/// How many are kept.
const KEEP: usize = 3;

/// A copy from before a change of format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copy {
    pub path: PathBuf,
    /// The format in it: a Kiln that knows it runs on this copy.
    pub format: i64,
    /// `YYYYMMDD-HHMMSS`, UTC.
    pub stamp: String,
}

/// The copies kept beside the state in `dir`, newest first.
#[must_use]
pub fn copies(dir: &Path) -> Vec<Copy> {
    let mut all: Vec<Copy> = std::fs::read_dir(dir.join(BEFORE_DIR))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| read_name(&entry.path()))
        .collect();
    all.sort_by(|a, b| (&b.stamp, b.format).cmp(&(&a.stamp, a.format)));
    all
}

/// `state-<format>--<stamp>.db`, if it is one of Kiln's names.
fn read_name(path: &Path) -> Option<Copy> {
    let name = path.file_name()?.to_str()?;
    let (format, stamp) = name
        .strip_prefix("state-")?
        .strip_suffix(".db")?
        .split_once("--")?;
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let (day, time) = stamp.split_once('-')?;
    (day.len() == 8 && time.len() == 6 && digits(day) && digits(time)).then_some(Copy {
        path: path.to_owned(),
        format: format.parse().ok()?,
        stamp: stamp.to_owned(),
    })
}

/// The time, as in a copy's name.
pub(crate) fn stamp(at: time::OffsetDateTime) -> String {
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        at.year(),
        u8::from(at.month()),
        at.day(),
        at.hour(),
        at.minute(),
        at.second()
    )
}

/// Copies the state at `db`, which is in `format`, and checks the copy. The caller holds the write
/// lock, so what is copied is what is changed next.
pub(crate) fn keep(db: &Path, format: i64) -> Result<PathBuf, String> {
    let dir = db.parent().ok_or("it has no folder")?.join(BEFORE_DIR);
    let cannot = |what: &str, path: &Path, e: &dyn std::fmt::Display| {
        format!("cannot {what} {}: {e}", path.display())
    };
    std::fs::create_dir_all(&dir).map_err(|e| cannot("create", &dir, &e))?;
    let path = dir.join(format!(
        "state-{format}--{}.db",
        stamp(time::OffsetDateTime::now_utc())
    ));
    let new = path.with_extension("new");
    // What a Kiln that was ended left. Nobody else writes one now: the caller has the lock.
    clear_unfinished(&dir);
    let made = write(db, &new)
        .and_then(|()| check(db, &new, format))
        .and_then(|()| {
            kiln_sys::rename_replace(&new, &path).map_err(|e| cannot("write", &path, &e))
        });
    if made.is_err() {
        clear_unfinished(&dir);
    }
    // The same words each time: a name with the time in it would make each try look like something new.
    made.map(|()| path.clone()).map_err(|e| {
        let folder = dir.display().to_string();
        e.replace(&new.display().to_string(), &folder)
            .replace(&path.display().to_string(), &folder)
    })
}

fn clear_unfinished(dir: &Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        // With what SQLite puts beside a database: `….new-wal`, `….new-shm`.
        let is_new = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e == "new" || e.starts_with("new-"));
        if is_new {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn to_read(path: &Path) -> rusqlite::Result<Connection> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(Duration::from_secs(5))?;
    Ok(conn)
}

/// By SQLite itself, with what is still in the write-ahead log, over a connection that only reads.
fn write(db: &Path, to: &Path) -> Result<(), String> {
    let cannot = |e: &dyn std::fmt::Display| format!("cannot write {}: {e}", to.display());
    to_read(db)
        .and_then(|conn| conn.execute("VACUUM INTO ?1", [to.to_string_lossy()]))
        .map_err(|e| cannot(&e))?;
    std::fs::File::options()
        .write(true)
        .open(to)
        .and_then(|file| file.sync_all())
        .map_err(|e| cannot(&e))
}

/// Whether `copy` is whole, in `format`, and has as many rows in each table as `db`.
fn check(db: &Path, copy: &Path, format: i64) -> Result<(), String> {
    let wrong = |what: String| format!("the copy {} isn't good: {what}", copy.display());
    let read = || -> rusqlite::Result<_> {
        let (db, copy) = (to_read(db)?, to_read(copy)?);
        let sound: String = copy.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
        let version: i64 = copy.pragma_query_value(None, "user_version", |row| row.get(0))?;
        Ok((sound, version, rows(&db)?, rows(&copy)?))
    };
    let (sound, version, there, copied) = read().map_err(|e| wrong(e.to_string()))?;
    if sound != "ok" {
        return Err(wrong(sound));
    }
    if version != format {
        return Err(wrong(format!("it is in format {version}, not {format}")));
    }
    if there != copied {
        return Err(wrong(format!("it has {copied:?}, not {there:?}")));
    }
    Ok(())
}

/// Every table and how many rows it has.
fn rows(conn: &Connection) -> rusqlite::Result<Vec<(String, i64)>> {
    let names: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    names
        .into_iter()
        .map(|name| {
            let count = format!("SELECT COUNT(*) FROM \"{}\"", name.replace('"', "\"\""));
            conn.query_row(&count, [], |row| row.get(0))
                .map(|n| (name, n))
        })
        .collect()
}

/// Deletes all but the newest [`KEEP`], of which `made` is one whatever the clock said before.
pub(crate) fn prune(dir: &Path, made: &Path) {
    let others = copies(dir).into_iter().filter(|c| c.path != made);
    for old in others.skip(KEEP - 1) {
        let _ = std::fs::remove_file(old.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copys_name_says_its_format_and_time() {
        let at = time::OffsetDateTime::from_unix_timestamp(951_782_399).unwrap();
        assert_eq!(stamp(at), "20000228-235959");
        let read = |name: &str| read_name(Path::new(name)).map(|c| (c.format, c.stamp));
        assert_eq!(
            read("state-9--20261228-160501.db"),
            Some((9, "20261228-160501".into()))
        );
        for no in [
            "state.db",
            "state-9--20261228-160501.new",
            "state-x--20261228-160501.db",
            "state-9--2026.db",
            "state-9--20261228-16050a.db",
        ] {
            assert_eq!(read(no), None, "{no}");
        }
    }

    #[test]
    fn the_newest_three_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let before = dir.path().join(BEFORE_DIR);
        std::fs::create_dir_all(&before).unwrap();
        for name in [
            "state-9--20270101-000000.db",
            "state-10--20270201-000000.db",
            "state-9--20270301-000000.db",
            "state-11--20270401-000000.db",
            "state-12--20260101-000000.db",
            "mine.db",
        ] {
            std::fs::write(before.join(name), "x").unwrap();
        }
        prune(dir.path(), &before.join("state-12--20260101-000000.db"));
        let left: Vec<i64> = copies(dir.path()).iter().map(|c| c.format).collect();
        assert_eq!(
            left,
            [11, 9, 12],
            "the one just made, by a clock that was set back"
        );
        assert!(before.join("mine.db").is_file(), "somebody else's stays");
    }
}
