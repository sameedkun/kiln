use std::path::Path;

use rusqlite::{Connection, TransactionBehavior};

use crate::before;
use crate::store::{StateError, Upgrade};

/// Schema migrations, applied in order. Index `n` upgrades `user_version` `n` → `n + 1`.
/// Never edit a migration that has shipped; append a new one.
///
/// A new one is also due when no table changes but a value is kept that an older Kiln can't cope with
/// (ADR 0114 §6): the number is all that an older Kiln goes by. It may be a comment only.
const MIGRATIONS: &[&str] = &[
    // v1: settings + operation journal with full event history.
    "CREATE TABLE settings (
         key   TEXT PRIMARY KEY,
         value TEXT NOT NULL
     ) STRICT;

     CREATE TABLE operations (
         id         INTEGER PRIMARY KEY,
         batch      INTEGER NOT NULL,
         kind       TEXT    NOT NULL,
         params     TEXT    NOT NULL,  -- JSON
         scope      TEXT    NOT NULL,
         receipt    TEXT    NOT NULL,  -- JSON
         state      TEXT    NOT NULL,
         note       TEXT,
         updated_ms INTEGER NOT NULL
     ) STRICT;

     CREATE TABLE operation_events (
         seq   INTEGER PRIMARY KEY AUTOINCREMENT,
         op_id INTEGER NOT NULL REFERENCES operations(id),
         state TEXT    NOT NULL,
         note  TEXT,
         at_ms INTEGER NOT NULL
     ) STRICT;

     CREATE INDEX operation_events_by_op ON operation_events(op_id, seq);
     CREATE INDEX operations_by_state ON operations(state);",
    // v2: linked sites (ADR 0011). HTTP unless `secure` is set.
    "CREATE TABLE sites (
         host       TEXT    PRIMARY KEY,  -- e.g. blog.test
         root       TEXT    NOT NULL,     -- document root, absolute
         secure     INTEGER NOT NULL DEFAULT 0 CHECK (secure IN (0, 1)),
         created_ms INTEGER NOT NULL
     ) STRICT;",
    // v3: installed PHP runtimes (ADR 0013).
    "CREATE TABLE php_versions (
         version      TEXT    PRIMARY KEY,  -- e.g. 8.4.27
         dir          TEXT    NOT NULL,     -- absolute install folder
         archive      TEXT    NOT NULL,     -- file name it was installed from
         sha256       TEXT    NOT NULL,     -- verified digest of that archive
         installed_ms INTEGER NOT NULL
     ) STRICT;",
    // v4: parked folders; every subfolder is a site (ADR 0015).
    "CREATE TABLE parked (
         path       TEXT    PRIMARY KEY,  -- absolute folder
         created_ms INTEGER NOT NULL
     ) STRICT;",
    // v5: per-site PHP versions (ADR 0016).
    "CREATE TABLE isolations (
         host       TEXT    PRIMARY KEY,  -- e.g. legacy.test
         version    TEXT    NOT NULL,     -- 8.3 (newest installed 8.3.x) or 8.3.36
         created_ms INTEGER NOT NULL
     ) STRICT;",
    // v6: proxy sites, served from a local dev server (ADR 0032).
    "CREATE TABLE proxies (
         host       TEXT    PRIMARY KEY,  -- e.g. app.test
         target     TEXT    NOT NULL,     -- loopback URL, e.g. http://localhost:5173
         secure     INTEGER NOT NULL DEFAULT 0 CHECK (secure IN (0, 1)),
         created_ms INTEGER NOT NULL
     ) STRICT;",
    // v7: service instances (ADR 0035, 0036).
    "CREATE TABLE services (
         name       TEXT    PRIMARY KEY,  -- e.g. mailpit-1
         kind       TEXT    NOT NULL,     -- e.g. mailpit
         version    TEXT    NOT NULL,     -- exact, e.g. 1.31.6
         ports      TEXT    NOT NULL,     -- JSON object, role -> port, e.g. {\"smtp\":1025}
         enabled    INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),  -- should run
         created_ms INTEGER NOT NULL
     ) STRICT;",
    // v8: a service that runs in a project, such as Reverb (ADR 0047): its folder.
    "ALTER TABLE services ADD COLUMN project TEXT;",
    // v9: the folder a service instance was made in, when the user chose one (ADR 0092 §5);
    // NULL for Kiln's own services folder.
    "ALTER TABLE services ADD COLUMN data_root TEXT;",
    #[cfg(feature = "next-format")]
    NEXT,
];

/// A format nobody has: it moves something, as a real one may.
#[cfg(any(test, feature = "next-format"))]
const NEXT: &str = "ALTER TABLE settings RENAME COLUMN value TO worth;
     ALTER TABLE settings RENAME COLUMN worth TO value;
     CREATE TABLE next_things (name TEXT PRIMARY KEY) STRICT;
     INSERT INTO next_things SELECT name FROM services;";

/// Schema version this build creates and understands.
#[allow(clippy::cast_possible_wrap)] // a handful of migrations; `try_from` is not const
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

/// Where an upgrade is remembered until somebody has been told (ADR 0114 §5).
pub(crate) const UPGRADED_KEY: &str = "state.upgraded";
/// Set by an upgrade until the shims are this Kiln's: an older one can't read the new format.
pub(crate) const SHIMS_DUE_KEY: &str = "state.shims_due";

/// Brings the state up to this build's format, in one step; what was done, if anything. `file` is
/// the database's, for the copy from before; None for one in memory.
pub(crate) fn migrate(
    conn: &mut Connection,
    location: &str,
    file: Option<&Path>,
) -> Result<Option<Upgrade>, StateError> {
    migrate_with(conn, location, file, MIGRATIONS)
}

pub(crate) fn migrate_with(
    conn: &mut Connection,
    location: &str,
    file: Option<&Path>,
    migrations: &[&str],
) -> Result<Option<Upgrade>, StateError> {
    let newest = i64::try_from(migrations.len()).unwrap_or(i64::MAX);
    // One transaction that takes the write lock first and reads the version under it: on a fresh PC
    // the app starts several `kiln` processes at once, and without the lock two of them both saw
    // version 0 and both created the tables ("table settings already exists"). It is held from before
    // the copy until the new format is complete, so the copy is of exactly what is changed, and
    // a program that ends in between leaves the old format, not a mix.
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let from: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if from > newest {
        return Err(StateError::TooNew {
            location: location.to_owned(),
            found: from,
            supported: newest,
        });
    }
    if from == newest {
        return Ok(None);
    }
    // A new, empty state has nothing to keep.
    let copy = match file {
        Some(file) if from > 0 => {
            Some(before::keep(file, from).map_err(|detail| StateError::NoCopy { detail })?)
        }
        _ => None,
    };
    let steps = || -> Result<Option<Upgrade>, StateError> {
        for (at, step) in (0..).zip(migrations) {
            if at >= from {
                tx.execute_batch(step)?;
            }
        }
        tx.pragma_update(None, "user_version", newest)?;
        let upgrade = copy.clone().map(|copy| Upgrade {
            from,
            to: newest,
            copy,
        });
        if let Some(upgrade) = &upgrade {
            tx.execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
                [UPGRADED_KEY, &upgrade.to_json()],
            )?;
            tx.execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, 'yes')",
                [SHIMS_DUE_KEY],
            )?;
        }
        Ok(upgrade)
    };
    let done = steps();
    if let (Err(_), Some(copy)) = (&done, &copy) {
        // Nothing was changed, and each try would leave another one.
        let _ = std::fs::remove_file(copy);
    }
    let upgrade = done.map_err(|e| StateError::NoUpgrade {
        detail: e.to_string(),
    })?;
    // One that fails here may be found done after a crash, so its copy stays.
    let committed = tx.commit();
    if let (Some(copy), Some(dir)) = (&copy, file.and_then(Path::parent)) {
        before::prune(dir, copy);
    }
    committed?;
    Ok(upgrade)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    use kiln_ops::testing::sample_entry;
    use kiln_ops::{Journal, OpState};

    use super::*;
    use crate::{PhpRecord, ProxyRecord, ServiceRecord, SiteRecord, StateStore};

    /// A row for every table a format has, as a Kiln of that time wrote it, by the format that
    /// brought the table or column.
    const WRITTEN: &[(i64, &str)] = &[
        (
            1,
            "INSERT INTO settings VALUES ('tld', 'test'), ('services.external', '{\"theirs\":{\"port\":3306}}')",
        ),
        (
            2,
            "INSERT INTO sites VALUES ('shop.test', 'C:\\Code\\shop\\public', 1, 11), ('blog.test', 'C:\\Code\\blög', 0, 12)",
        ),
        (
            3,
            "INSERT INTO php_versions VALUES ('8.4.27', 'C:\\Kiln\\php\\8.4.27', 'php-8.4.27.zip', 'ab12', 13)",
        ),
        (4, "INSERT INTO parked VALUES ('C:\\Code', 14)"),
        (5, "INSERT INTO isolations VALUES ('shop.test', '8.3', 15)"),
        (
            6,
            "INSERT INTO proxies VALUES ('app.test', 'http://localhost:5173', 1, 16)",
        ),
        (
            7,
            "INSERT INTO services (name, kind, version, ports, enabled, created_ms) VALUES ('mysql-8.4', 'mysql', '8.4.12', '{\"mysql\":3307}', 1, 17), ('mailpit-1', 'mailpit', '1.30.0', '{\"smtp\":1025,\"http\":8025}', 0, 18)",
        ),
        (
            8,
            "INSERT INTO services (name, kind, version, ports, enabled, created_ms, project) VALUES ('reverb-shop', 'reverb', '1.0.0', '{\"ws\":8080}', 1, 19, 'C:\\Code\\shop')",
        ),
        (
            9,
            "UPDATE services SET data_root = 'E:\\Data' WHERE name = 'mysql-8.4'",
        ),
    ];

    /// The file at `path` as a Kiln of `format` left it: its last changes still in the log, as when
    /// that Kiln was ended and not closed. The connection keeps it so.
    fn left_by(format: i64, path: &Path) -> Connection {
        let mut conn = Connection::open(path).unwrap();
        conn.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(()))
            .unwrap();
        conn.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
        let steps = usize::try_from(format).unwrap();
        for step in &MIGRATIONS[..steps] {
            conn.execute_batch(step).unwrap();
        }
        conn.pragma_update(None, "user_version", format).unwrap();
        for (_, row) in WRITTEN.iter().filter(|(since, _)| *since <= format) {
            conn.execute(row, []).unwrap();
        }
        let tx = conn.transaction().unwrap();
        for (id, state) in [
            (1, OpState::Prepared),
            (2, OpState::Prepared),
            (1, OpState::Applied),
            (2, OpState::Reverted),
            (3, OpState::Applied),
        ] {
            crate::store::record_in(&tx, &sample_entry(id, state), 100).unwrap();
        }
        tx.commit().unwrap();
        conn
    }

    fn service(
        name: &str,
        kind: &str,
        version: &str,
        ports: &[(&str, u16)],
        enabled: bool,
    ) -> ServiceRecord {
        ServiceRecord {
            name: name.into(),
            kind: kind.into(),
            version: version.into(),
            ports: ports
                .iter()
                .map(|(role, port)| ((*role).into(), *port))
                .collect(),
            enabled,
            project: None,
            data_root: None,
        }
    }

    /// The services in [`WRITTEN`], as far as a Kiln of `format` had them.
    fn services_of(format: i64) -> Vec<ServiceRecord> {
        let since = |first: i64| format >= first;
        let mut services = Vec::new();
        if since(7) {
            services.push(service(
                "mailpit-1",
                "mailpit",
                "1.30.0",
                &[("smtp", 1025), ("http", 8025)],
                false,
            ));
            services.push(ServiceRecord {
                data_root: since(9).then(|| r"E:\Data".into()),
                ..service("mysql-8.4", "mysql", "8.4.12", &[("mysql", 3307)], true)
            });
        }
        if since(8) {
            services.push(ServiceRecord {
                project: Some(r"C:\Code\shop".into()),
                ..service("reverb-shop", "reverb", "1.0.0", &[("ws", 8080)], true)
            });
        }
        services
    }

    /// Everything a Kiln of `format` had written is there, and can be changed.
    fn is_all_there(format: i64, store: &mut StateStore) {
        let since = |first: i64| format >= first;
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
        assert_eq!(store.setting("tld").unwrap().as_deref(), Some("test"));
        assert!(
            store
                .setting("services.external")
                .unwrap()
                .unwrap()
                .contains("theirs")
        );

        // What undo needs: each operation as it was left, and how it got there.
        let entries = store.entries().unwrap();
        assert_eq!(
            entries,
            [
                sample_entry(1, OpState::Applied),
                sample_entry(2, OpState::Reverted),
                sample_entry(3, OpState::Applied),
            ]
        );
        assert_eq!(store.history(1).unwrap().len(), 2);

        let site = |host: &str, root: &str, secure| SiteRecord {
            host: host.into(),
            root: root.into(),
            secure,
        };
        let sites = [
            site("blog.test", r"C:\Code\blög", false),
            site("shop.test", r"C:\Code\shop\public", true),
        ];
        assert_eq!(
            store.sites().unwrap(),
            if since(2) { &sites[..] } else { &[] }
        );
        let php = PhpRecord {
            version: "8.4.27".into(),
            dir: r"C:\Kiln\php\8.4.27".into(),
            archive: "php-8.4.27.zip".into(),
            sha256: "ab12".into(),
        };
        assert_eq!(
            store.php_versions().unwrap(),
            if since(3) { vec![php] } else { vec![] }
        );
        assert_eq!(
            store.parked().unwrap(),
            if since(4) {
                vec![PathBuf::from(r"C:\Code")]
            } else {
                vec![]
            }
        );
        let pins: BTreeMap<String, String> = [("shop.test".into(), "8.3".into())].into();
        assert_eq!(
            store.isolations().unwrap(),
            if since(5) { pins } else { BTreeMap::new() }
        );
        let proxy = ProxyRecord {
            host: "app.test".into(),
            target: "http://localhost:5173".into(),
            secure: true,
        };
        assert_eq!(
            store.proxies().unwrap(),
            if since(6) { vec![proxy] } else { vec![] }
        );

        assert_eq!(store.services().unwrap(), services_of(format));

        // And it goes on from there, in tables that format didn't have too.
        store.record(&sample_entry(4, OpState::Applied)).unwrap();
        store
            .put_site(&site("new.test", r"C:\Code\new", false))
            .unwrap();
        store
            .put_service(&service(
                "redis-8.10",
                "redis",
                "8.10.3",
                &[("redis", 6379)],
                true,
            ))
            .unwrap();
        assert_eq!(store.operation_count().unwrap(), 4);
        assert!(store.site("new.test").unwrap().is_some());
        assert!(store.service("redis-8.10").unwrap().is_some());
    }

    #[test]
    fn a_state_of_every_older_format_is_opened_with_all_that_is_in_it() {
        for format in 1..=SCHEMA_VERSION {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("state.db");
            let old = left_by(format, &path);
            assert!(
                std::fs::metadata(path.with_extension("db-wal"))
                    .unwrap()
                    .len()
                    > 0,
                "its last changes are in the log"
            );
            let mut store =
                StateStore::open(&path).unwrap_or_else(|e| panic!("format {format}: {e}"));
            is_all_there(format, &mut store);
            drop((store, old));
            // Written, not only read: the next program finds the same.
            assert_eq!(
                StateStore::open(&path).unwrap().operation_count().unwrap(),
                4
            );
        }
        let newest = WRITTEN.iter().map(|(since, _)| *since).max();
        assert_eq!(
            newest,
            Some(SCHEMA_VERSION),
            "a new format needs its rows above"
        );
    }

    /// After an update the app, kilnd and a terminal can all come first.
    /// This build's formats and one more.
    fn with_next() -> Vec<&'static str> {
        let mut all = MIGRATIONS[..9].to_vec();
        all.push(NEXT);
        all
    }

    /// As [`StateStore::open`] does it, with other formats.
    fn upgrade(path: &Path, formats: &[&str]) -> Result<Option<Upgrade>, StateError> {
        let mut conn = Connection::open(path).unwrap();
        conn.busy_timeout(std::time::Duration::from_secs(10))
            .unwrap();
        conn.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(()))
            .unwrap();
        migrate_with(&mut conn, "state.db", Some(path), formats)
    }

    fn format_of(path: &Path) -> i64 {
        let conn = Connection::open(path).unwrap();
        conn.pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap()
    }

    /// A state of format 9 with data, at a path with a space in it, still open somewhere: the last
    /// change is only in the write-ahead log.
    fn in_use() -> (tempfile::TempDir, PathBuf, Connection) {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("a b");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("state.db");
        let conn = left_by(9, &path);
        conn.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(()))
            .unwrap();
        conn.execute("INSERT INTO settings VALUES ('last', 'in the log')", [])
            .unwrap();
        (dir, path, conn)
    }

    #[test]
    fn a_copy_is_kept_before_the_format_changes_and_an_older_kiln_runs_on_it() {
        let (_dir, path, _open) = in_use();
        let done = upgrade(&path, &with_next()).unwrap().expect("an upgrade");
        assert_eq!((done.from, done.to), (9, 10));
        assert_eq!(format_of(&path), 10);
        assert!(done.to_string().contains(done.copy.to_str().unwrap()));

        let folder = path.parent().unwrap();
        let kept = before::copies(folder);
        assert_eq!(kept.len(), 1);
        assert_eq!((kept[0].format, &kept[0].path), (9, &done.copy));
        let beside: Vec<_> = std::fs::read_dir(folder.join(before::BEFORE_DIR))
            .unwrap()
            .collect();
        assert_eq!(beside.len(), 1, "nothing else is left: {beside:?}");

        // This Kiln is the older one here: it refuses the new format, and runs on the copy.
        assert!(matches!(
            StateStore::open(&path),
            Err(StateError::TooNew { found: 10, .. })
        ));
        let back = folder.join("back.db");
        std::fs::copy(&done.copy, &back).unwrap();
        let mut store = StateStore::open(&back).unwrap();
        assert_eq!(
            store.setting("last").unwrap().as_deref(),
            Some("in the log")
        );
        assert_eq!(store.take_unsaid_upgrade().unwrap(), None);
        is_all_there(9, &mut store);

        // Once is enough.
        assert_eq!(upgrade(&path, &with_next()).unwrap(), None);
        assert_eq!(before::copies(folder).len(), 1);
    }

    #[test]
    fn without_a_copy_nothing_is_changed() {
        let (_dir, path, _open) = in_use();
        // A file where the folder should be: no copy can be written.
        let before = path.with_file_name(before::BEFORE_DIR);
        std::fs::write(&before, "in the way").unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let e = upgrade(&path, &with_next()).unwrap_err();
        assert!(matches!(e, StateError::NoCopy { .. }), "{e}");
        assert!(e.to_string().contains("nothing was changed"), "{e}");
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(format_of(&path), 9);
        StateStore::open(&path).unwrap();

        // Room again: it goes on as if nothing had been.
        std::fs::remove_file(&before).unwrap();
        assert!(upgrade(&path, &with_next()).unwrap().is_some());
    }

    /// What `kilnd` tells the app of once must be the same words the next time.
    #[test]
    fn a_failure_is_told_in_the_same_words_each_time() {
        let (_dir, path, _open) = in_use();
        let folder = path.with_file_name(before::BEFORE_DIR);
        // The folder is there and the copy's name is taken by another folder: now, and two seconds on.
        let now = time::OffsetDateTime::now_utc();
        for later in 0..5 {
            let at = before::stamp(now + time::Duration::seconds(later));
            std::fs::create_dir_all(folder.join(format!("state-9--{at}.new")).join("x")).unwrap();
        }
        let words = || upgrade(&path, &with_next()).unwrap_err().to_string();
        let first = words();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        assert_eq!(first, words());
        assert!(first.contains(before::BEFORE_DIR), "{first}");
    }

    #[test]
    fn a_step_that_fails_leaves_the_old_format_and_no_copy() {
        let (_dir, path, _open) = in_use();
        let mut formats = with_next();
        formats.push("CREATE TABLE half (x TEXT); NONSENSE;");
        for _ in 0..2 {
            let e = upgrade(&path, &formats).unwrap_err();
            assert!(matches!(e, StateError::NoUpgrade { .. }), "{e}");
            assert_eq!(format_of(&path), 9, "not the one in between");
            assert_eq!(before::copies(path.parent().unwrap()), []);
        }
        is_all_there(9, &mut StateStore::open(&path).unwrap());
    }

    #[test]
    fn two_programs_at_once_make_one_copy_and_one_of_them_says_it() {
        let (_dir, path, open) = in_use();
        drop(open);
        let done: Vec<bool> = std::thread::scope(|s| {
            let all: Vec<_> = (0..6)
                .map(|_| s.spawn(|| upgrade(&path, &with_next()).unwrap().is_some()))
                .collect();
            all.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert_eq!(done.iter().filter(|d| **d).count(), 1);
        assert_eq!(before::copies(path.parent().unwrap()).len(), 1);
    }

    #[test]
    fn a_new_state_and_one_in_memory_need_no_copy_and_nobody_is_told() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        let mut store = StateStore::open(&path).unwrap();
        assert_eq!(store.take_unsaid_upgrade().unwrap(), None);
        assert!(!dir.path().join(before::BEFORE_DIR).exists());
    }

    /// The real way, from format 8: what was done is told once, whoever asks.
    #[test]
    fn an_upgrade_waits_in_the_state_until_it_was_told_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        drop(left_by(8, &path));
        assert!(matches!(
            StateStore::open_current(&path),
            Err(StateError::TooOld { found: 8, .. })
        ));
        let looked = StateStore::open_read_only(&path).unwrap();
        assert_eq!(looked.schema_version().unwrap(), 8);
        assert_eq!(before::copies(dir.path()), [], "looking changes nothing");
        drop(looked);

        drop(StateStore::open(&path).unwrap());
        let mut store = StateStore::open(&path).unwrap();
        let told = store.take_unsaid_upgrade().unwrap().expect("not told yet");
        assert_eq!((told.from, told.to), (8, SCHEMA_VERSION));
        assert!(told.copy.is_file());
        assert_eq!(
            StateStore::open(&path)
                .unwrap()
                .take_unsaid_upgrade()
                .unwrap(),
            None
        );
        StateStore::open_current(&path).unwrap();
    }

    #[test]
    fn several_programs_that_find_an_older_state_at_once_change_it_once() {
        for format in [1, 6, SCHEMA_VERSION - 1] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("state.db");
            drop(left_by(format, &path));
            let openers: Vec<_> = (0..6)
                .map(|_| {
                    let path = path.clone();
                    std::thread::spawn(move || StateStore::open(&path).map(|_| ()))
                })
                .collect();
            for opener in openers {
                opener.join().unwrap().unwrap();
            }
            is_all_there(format, &mut StateStore::open(&path).unwrap());
        }
    }
}
