//! Databases copied from servers run with another tool's own programs, on data folders of the test's
//! own: never that tool's. They need those programs, so these tests are ignored unless asked for.
//! With DBngin's `PostgreSQL` and `Kiln`'s:
//!
//! ```powershell
//! $env:KILN_TEST_POSTGRES = "$env:LOCALAPPDATA\Kiln\services\bin\postgres\18.6"
//! $env:KILN_TEST_POSTGRES_SOURCE = "$env:LOCALAPPDATA\com.tinyapp.DBngin\Binaries\postgresql\18.4"
//! cargo test -p kiln-cli --test other_tools -- --ignored
//! ```
//!
//! `MySQL` is in `databases.rs`, with `KILN_TEST_MYSQL_SOURCE`.

#![cfg(windows)]

mod postgres;

use std::path::PathBuf;
use std::process::{Command, Stdio};

use postgres::Postgres;

fn programs(name: &str) -> PathBuf {
    let folder = std::env::var_os(name).unwrap_or_else(|| panic!("{name} isn't set"));
    PathBuf::from(folder)
}

#[test]
#[ignore = "needs PostgreSQL: see the top of this file"]
fn a_postgres_of_another_tool_is_found_attached_with_its_own_programs_and_copied() {
    let root = tempfile::tempdir().unwrap();
    let kiln = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_kiln"))
            .args(args)
            .env("APPDATA", root.path().join("Roaming"))
            .env("LOCALAPPDATA", root.path().join("Local"))
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&out.stderr));
        (out.status.success(), text)
    };
    // As that tool sets one up: with the PC's own character set, not UTF-8.
    let source = programs("KILN_TEST_POSTGRES_SOURCE");
    let theirs = Postgres::serve(
        &source,
        &root.path().join("theirs/data"),
        &["--encoding=WIN1252", "--locale=C"],
    );
    theirs.sql("postgres", "CREATE DATABASE shop");
    theirs.sql(
        "shop",
        "CREATE EXTENSION pg_trgm;
         CREATE TABLE users (id SERIAL PRIMARY KEY, name TEXT, raw BYTEA, doc JSONB);
         INSERT INTO users (name, raw, doc) VALUES ('O''Hara; (née) café €', '\\x00FF0A0D1A27', '{\"a\": [1]}'), (NULL, NULL, NULL);
         CREATE INDEX ON users USING gin (name gin_trgm_ops);
         CREATE VIEW named AS SELECT id, name FROM users WHERE name IS NOT NULL;",
    );
    let rows = "SELECT id, name, raw, doc FROM users ORDER BY id";
    let before = theirs.sql("shop", rows);

    let (ok, out) = kiln(&["service", "list"]);
    assert!(ok, "{out}");
    let services = root.path().join(r"Local\Kiln\services");
    let ours = Postgres::serve(
        &programs("KILN_TEST_POSTGRES"),
        &services.join(r"ours\data"),
        &["--encoding=UTF8", "--locale=C"],
    )
    .as_kilns(&root.path().join(r"Roaming\Kiln"), &services, "ours");

    let (_, scan) = kiln(&["migrate", "scan"]);
    assert!(scan.contains(&format!("on port {}", theirs.port)), "{scan}");
    let port = theirs.port.to_string();
    let (ok, out) = kiln(&[
        "service", "attach", "postgres", "--port", &port, "--name", "theirs",
    ]);
    assert!(ok, "{out}");
    let (ok, out) = kiln(&["migrate", "databases", "theirs", "ours", "--yes"]);
    assert!(ok, "{out}");
    assert!(
        out.contains("shop: copied and verified: 1 table(s), 2 row(s)"),
        "{out}"
    );
    assert_eq!(ours.sql("shop", rows), before);
    assert_eq!(theirs.sql("shop", rows), before, "the source is as it was");
    let (ok, out) = kiln(&["migrate", "databases", "theirs", "ours", "--yes"]);
    assert!(!ok && out.contains("won't replace"), "{out}");
}
