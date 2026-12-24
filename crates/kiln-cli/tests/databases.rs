//! `kiln db` with the real binary on a real, throwaway `MySQL`, in a sandbox with its own
//! APPDATA and LOCALAPPDATA. It needs `MySQL`'s programs, so these tests are ignored unless asked
//! for, with `KILN_TEST_MYSQL` naming a folder with `bin\mysqld` in it (Kiln's own will do). The
//! Scenario runs them on CI:
//!
//! ```powershell
//! $env:KILN_TEST_MYSQL = "$env:LOCALAPPDATA\Kiln\services\bin\mysql\9.7.4"
//! cargo test -p kiln-cli --test databases -- --ignored
//! ```
//!
//! Every other case, and `MariaDB` and `PostgreSQL`, are in `tests/ci/windows-services.ps1`.

#![cfg(windows)]

mod mysql;

use mysql::Server;

#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn a_restore_asks_before_it_replaces_and_puts_back_what_was_there() {
    let server = Server::start("db");
    server.sql(
        "CREATE DATABASE shop; CREATE TABLE shop.users (id INT PRIMARY KEY, name TEXT);
         INSERT INTO shop.users VALUES (1, 'old');",
    );
    let old = server.root().join("old.sql");
    let old = old.to_str().unwrap();
    server.kiln_ok(&["db", "dump", "db", "shop", "--output", old]);
    server.sql("UPDATE shop.users SET name = 'new';");

    // Without --yes, nothing: a script that isn't asked must not lose a database.
    let (ok, out) = server.kiln(&["db", "restore", "db", old, "shop"]);
    assert!(!ok && out.contains("--yes"), "{out}");
    // A preview, as the app asks for it, changes nothing, for a new database either.
    for database in ["shop", "fresh"] {
        let (_, out) = server.kiln(&["--json", "db", "restore", "db", old, database]);
        assert!(out.contains("needs_confirmation"), "{out}");
        assert!(out.contains(r#""type":"preview""#), "{out}");
    }
    assert_eq!(server.sql("SELECT name FROM shop.users"), "new");
    assert!(!server.sql("SHOW DATABASES").contains("fresh"));

    // A file that fails half way: the database is as it was, all of it.
    let broken = server.root().join("broken.sql");
    let text = std::fs::read_to_string(old).unwrap();
    std::fs::write(&broken, format!("{text}\nTHIS ISN'T SQL;\n")).unwrap();
    let (ok, out) = server.kiln(&[
        "db",
        "restore",
        "db",
        broken.to_str().unwrap(),
        "shop",
        "--yes",
    ]);
    assert!(!ok && out.contains("is as it was before"), "{out}");
    assert_eq!(server.sql("SELECT name FROM shop.users"), "new");

    let out = server.kiln_ok(&["db", "restore", "db", old, "shop", "--yes"]);
    assert!(out.contains("before-restore"), "{out}");
    assert_eq!(server.sql("SELECT name FROM shop.users"), "old");
    // A database that isn't there needs no question.
    server.kiln_ok(&["db", "restore", "db", old, "fresh"]);
    assert_eq!(server.sql("SELECT name FROM fresh.users"), "old");
}
