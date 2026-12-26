use rusqlite::{Connection, TransactionBehavior};

use crate::store::StateError;

/// Schema migrations, applied in order. Index `n` upgrades `user_version` `n` → `n + 1`.
/// Never edit a migration that has shipped; append a new one.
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
];

/// Schema version this build creates and understands.
#[allow(clippy::cast_possible_wrap)] // a handful of migrations; `try_from` is not const
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

pub(crate) fn migrate(conn: &mut Connection, location: &str) -> Result<(), StateError> {
    // One step at a time, each in a transaction that takes the write lock first and reads the
    // version under it: on a fresh PC the app starts several `kiln` processes at once,
    // and without the lock two of them both saw version 0 and both created the tables
    // ("table settings already exists").
    loop {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if current > SCHEMA_VERSION {
            return Err(StateError::TooNew {
                location: location.to_owned(),
                found: current,
                supported: SCHEMA_VERSION,
            });
        }
        if current == SCHEMA_VERSION {
            return Ok(());
        }
        tx.execute_batch(MIGRATIONS[usize::try_from(current).unwrap_or(0)])?;
        tx.pragma_update(None, "user_version", current + 1)?;
        tx.commit()?;
    }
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
