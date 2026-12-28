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
//! `KILN_TEST_MYSQL_SOURCE` names another tool's programs to run the source with, on a data
//! folder of the test's own: `%LOCALAPPDATA%\com.tinyapp.DBngin\Binaries\mysql\8.4.2`.
//!
//! Every other case, and `MariaDB` and `PostgreSQL`, are in `tests/ci/windows-services.ps1`.

#![cfg(windows)]

mod mysql;
mod project;

use mysql::Server;
use project::{Project, session};
use serde_json::json;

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

/// What a developer's database can hold that a careless copy gets wrong.
const AWKWARD: &str = r#"
CREATE DATABASE shop CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;
USE shop;
CREATE TABLE Users (id INT PRIMARY KEY AUTO_INCREMENT, name TEXT, raw BLOB, doc JSON, price DOUBLE);
INSERT INTO Users (name, raw, doc, price) VALUES
  ('O\'Hara; (née) 日本 🔥', 0x00FF0A0D1A27, '{"a": [1, ")"]}', 0.1),
  ('line\nbreak\t\\ DEFINER=`x`@`y`', '', NULL, 1e300),
  (NULL, NULL, 'null', NULL);
CREATE TABLE pivot (a INT, b INT, KEY (b, a));
INSERT INTO pivot VALUES (2, 1), (1, 2), (1, 2);
CREATE TABLE old (v VARCHAR(20)) ENGINE=MyISAM CHARACTER SET latin1;
INSERT INTO old VALUES ('café');
CREATE USER 'app'@'%';
GRANT ALL ON shop.* TO 'app'@'%';
CREATE DEFINER='app'@'%' VIEW named AS SELECT id, name FROM Users WHERE name IS NOT NULL;
CREATE DEFINER='app'@'%' TRIGGER stamp BEFORE INSERT ON pivot FOR EACH ROW SET NEW.a = NEW.a + 1;
CREATE DEFINER='app'@'%' PROCEDURE tidy() DELETE FROM old;
CREATE DATABASE `my-blog`;
CREATE TABLE `my-blog`.posts (id INT);
CREATE DATABASE empty_one;
"#;

fn migrate(server: &Server, args: &[&str]) -> (bool, String) {
    let mut all = vec!["migrate", "databases", "theirs", "mysql-9.7"];
    all.extend(args);
    server.kiln(&all)
}

#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn databases_are_copied_checked_and_never_put_over_others() {
    let server = Server::start("theirs").with_kilns("mysql-9.7");
    server.sql(AWKWARD);
    let everything = "SELECT id, name, HEX(raw), doc, price FROM shop.Users ORDER BY id;
        SELECT * FROM shop.pivot ORDER BY a, b; SELECT * FROM shop.old; SELECT * FROM shop.named;";
    let before = server.sql(everything);

    // A preview, then a question; without an answer, nothing.
    let (_, out) = migrate(&server, &["--json"]);
    assert!(
        out.contains("needs_confirmation") && out.contains("my-blog"),
        "{out}"
    );
    assert!(!server.kilns_sql("SHOW DATABASES").contains("shop"));

    let (ok, out) = migrate(&server, &["--yes"]);
    assert!(ok, "{out}");
    assert!(
        out.contains("shop: copied and verified: 3 table(s), 7 row(s)"),
        "{out}"
    );
    assert_eq!(out.matches("copied and verified").count(), 3, "{out}");
    assert_eq!(server.kilns_sql(everything), before);
    assert_eq!(server.sql(everything), before, "the source is as it was");
    // What ran as an account that isn't there works, and new tables get the same collation.
    assert_eq!(
        server.kilns_sql(
            "INSERT INTO shop.pivot VALUES (8, 8); SELECT a FROM shop.pivot WHERE b = 8;
             CALL shop.tidy(); SELECT COUNT(*) FROM shop.old;
             SELECT default_collation_name FROM information_schema.schemata WHERE schema_name = 'shop';"
        ),
        "9\n0\nutf8mb4_unicode_ci"
    );

    // Again: what is there now is the user's.
    let (ok, out) = migrate(&server, &["shop", "--yes"]);
    assert!(!ok && out.contains("won't replace"), "{out}");
    assert_eq!(server.kilns_sql("SELECT COUNT(*) FROM shop.old"), "0");
    let (ok, out) = migrate(&server, &["shop", "--as", "shop2", "--yes"]);
    assert!(ok && out.contains("copied and verified"), "{out}");

    let migrations = server.root().join(r"Local\Kiln\migrations");
    let left: Vec<_> = std::fs::read_dir(&migrations).unwrap().collect();
    assert!(left.is_empty(), "nothing left behind: {left:?}");
}

/// What the app reads (ADR 0099): the plan with the question, each database's state as it goes,
/// and how each ended, also when one of them failed.
#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn the_app_reads_the_plan_the_states_and_the_ends() {
    let server = Server::start("theirs").with_kilns("mysql-9.7");
    server.sql(
        "CREATE DATABASE shop; CREATE TABLE shop.users (id INT); INSERT INTO shop.users VALUES (1);
         CREATE DATABASE blog; CREATE TABLE blog.posts (id INT);
         CREATE DATABASE broken; CREATE TABLE broken.t (id INT); CREATE VIEW broken.v AS SELECT * FROM broken.t;
         DROP TABLE broken.t;",
    );
    server.kilns_sql("CREATE DATABASE shop; CREATE TABLE shop.mine (id INT);");
    let lines = |args: &[&str]| -> Vec<serde_json::Value> {
        let mut all = args.to_vec();
        all.extend(["migrate", "databases", "theirs", "mysql-9.7"]);
        all.extend(["--as", "blog=blog2", "--", "shop", "blog", "broken"]);
        let (_, out) = server.kiln(&all);
        out.lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    };
    let states = |all: &serde_json::Value| -> Vec<String> {
        all.as_array()
            .unwrap()
            .iter()
            .map(|d| {
                let word = |key: &str| d[key].as_str().unwrap().to_owned();
                format!("{} {} {}", word("database"), word("to"), word("state"))
            })
            .collect()
    };

    let asked = lines(&["--json"]);
    let last = asked.last().unwrap();
    assert_eq!(last["needs_confirmation"], true, "{last}");
    assert_eq!(
        states(&last["data"]["databases"]),
        [
            "shop shop blocked",
            "blog blog2 ready",
            "broken broken ready"
        ]
    );
    let why = last["data"]["databases"][0]["why"][0].as_str().unwrap();
    assert!(why.contains("already has a database called shop"), "{why}");

    let done = lines(&["--json", "--confirmed"]);
    let last = done.last().unwrap();
    assert_eq!(last["type"], "error", "{last}");
    assert_eq!(
        states(&last["data"]["databases"]),
        [
            "blog blog2 verified",
            "broken broken failed",
            "shop shop skipped"
        ]
    );
    let items: Vec<_> = done.iter().filter(|e| e["type"] == "item").collect();
    let items = serde_json::Value::from_iter(items.iter().map(|e| e["item"].clone()));
    assert_eq!(
        states(&items),
        [
            "blog blog2 waiting",
            "broken broken waiting",
            "shop shop skipped",
            "blog blog2 reading",
            "blog blog2 loading",
            "blog blog2 checking",
            "blog blog2 verified",
            "broken broken reading",
            "broken broken failed",
        ]
    );
    assert_eq!(server.kilns_sql("SHOW TABLES FROM shop"), "mine");
}

#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn a_copy_that_fails_or_was_cut_off_leaves_nothing_in_the_way() {
    let server = Server::start("theirs").with_kilns("mysql-9.7");
    server.sql(
        "CREATE DATABASE shop; CREATE TABLE shop.users (id INT); INSERT INTO shop.users VALUES (1);
         CREATE DATABASE broken; CREATE TABLE broken.t (id INT); CREATE VIEW broken.v AS SELECT * FROM broken.t;
         DROP TABLE broken.t;
         CREATE DATABASE elsewhere; CREATE TABLE elsewhere.t (id INT);
         CREATE VIEW elsewhere.v AS SELECT id FROM shop.users;",
    );

    // One can't be read, one can't be loaded (its view needs a database that isn't there yet
    // by its name order), and the good one is copied all the same.
    let (ok, out) = migrate(&server, &["--yes"]);
    assert!(!ok, "{out}");
    assert!(out.contains("broken: not copied"), "{out}");
    assert!(out.contains("elsewhere: not copied"), "{out}");
    assert!(out.contains("shop: copied and verified"), "{out}");
    let there = server.kilns_sql("SHOW DATABASES");
    assert!(
        !there.contains("broken") && !there.contains("elsewhere"),
        "{there}"
    );
    // Now that shop is there, the other one loads.
    let (ok, out) = migrate(&server, &["elsewhere", "--yes"]);
    assert!(ok, "{out}");

    // A copy whose kiln was killed half way: its note is there, so it is made again.
    server.kilns_sql("DROP DATABASE shop; CREATE DATABASE shop; CREATE TABLE shop.half (id INT);");
    let note = server
        .root()
        .join(r"Local\Kiln\migrations\mysql-9.7--shop.unfinished");
    let its_folder = server
        .root()
        .join(r"Local\Kiln\services\mysql-9.7\data\shop");
    std::fs::write(&note, kiln_sys::file_id(&its_folder).unwrap()).unwrap();
    // The app is told, so it doesn't ask for another name.
    let (_, out) = server.kiln(&["--json", "db", "list", "mysql-9.7"]);
    assert_eq!(out.matches(r#""unfinished":true"#).count(), 1, "{out}");
    let (ok, out) = migrate(&server, &["shop", "--yes"]);
    assert!(ok && out.contains("never finished"), "{out}");
    assert_eq!(server.kilns_sql("SHOW TABLES FROM shop"), "users");
    assert!(!note.exists());
    // What was there is kept all the same: the user may have built it up since.
    let snapshots = server.kiln_ok(&["db", "snapshots", "mysql-9.7"]);
    assert!(snapshots.contains("--before-drop.sql"), "{snapshots}");

    // Dropped with Kiln, a copy cut off is forgotten: what comes next there is the user's.
    std::fs::write(&note, "").unwrap();
    let drop = ["--json", "--confirmed", "db", "drop", "mysql-9.7", "shop"];
    server.kiln_ok(&drop);
    server.kilns_sql("CREATE DATABASE shop; CREATE TABLE shop.mine (id INT);");
    let (ok, out) = migrate(&server, &["shop", "--yes"]);
    assert!(!ok && out.contains("won't replace"), "{out}");
    assert_eq!(server.kilns_sql("SHOW TABLES FROM shop"), "mine");
}

/// A note of an unfinished copy says which database it is about (I-184): one of that name that
/// someone made since isn't Kiln's to replace, and with a note that doesn't say, Kiln can't tell.
#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn a_note_of_an_unfinished_copy_never_claims_a_database_made_since() {
    let server = Server::start("theirs").with_kilns("mysql-9.7");
    server.sql("CREATE DATABASE shop; CREATE TABLE shop.users (id INT);");
    let make = "CREATE DATABASE shop; CREATE TABLE shop.mine (id INT);";
    server.kilns_sql(make);
    let migrations = server.root().join(r"Local\Kiln\migrations");
    std::fs::create_dir_all(&migrations).unwrap();
    let note = migrations.join("mysql-9.7--shop.unfinished");
    let folder = server
        .root()
        .join(r"Local\Kiln\services\mysql-9.7\data\shop");
    let half = kiln_sys::file_id(&folder).unwrap();
    server.kilns_sql(&format!("DROP DATABASE shop; {make}"));

    for mark in [half.as_str(), ""] {
        std::fs::write(&note, mark).unwrap();
        let listed = server.kiln_ok(&["--json", "db", "list", "mysql-9.7"]);
        assert!(listed.contains(r#""unfinished":false"#), "{listed}");
        let (ok, out) = migrate(&server, &["shop", "--yes"]);
        assert!(!ok && out.contains("can't tell that this is it"), "{out}");
        assert_eq!(server.kilns_sql("SHOW TABLES FROM shop"), "mine");
    }
    // One being made at this moment by another `kiln` isn't one to drop.
    let running = std::fs::File::options().write(true).open(&note).unwrap();
    running.try_lock().unwrap();
    let (ok, out) = migrate(&server, &["shop", "--yes"]);
    assert!(
        !ok && out.contains("is running") && !out.contains("db drop"),
        "{out}"
    );
    drop(running);
    // The way out it names.
    let drop = ["--json", "--confirmed", "db", "drop", "mysql-9.7", "shop"];
    server.kiln_ok(&drop);
    let (ok, out) = migrate(&server, &["shop", "--yes"]);
    assert!(ok, "{out}");
}

/// `mysqldump` writes a `FLOAT` with six digits (I-180). Comparing two dumps can't show it, so Kiln
/// asks the source, and never calls such a copy verified.
#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn a_float_the_dump_rounds_is_said_and_never_called_verified() {
    let server = Server::start("theirs").with_kilns("mysql-9.7");
    server.sql(
        "CREATE DATABASE shop; CREATE TABLE shop.prices
           (id INT PRIMARY KEY, amount FLOAT, fixed FLOAT(10,2), exact DOUBLE, `odd``na\\me` FLOAT,
            twice FLOAT AS (amount * 2), other FLOAT DEFAULT (0.5));
         INSERT INTO shop.prices (id, amount, fixed, exact, `odd``na\\me`) VALUES (1, 10000.78, 10000.78, 10000.78, 0.5),
           (2, 16777217, 1, 1, 0), (3, 0.1, 0.1, 0.1, NULL), (4, 1024, 2, 3, 1e-40);
         CREATE VIEW shop.dear AS SELECT amount FROM shop.prices;
         CREATE DATABASE plain; CREATE TABLE plain.t (f FLOAT); INSERT INTO plain.t VALUES (0.1), (123456), (0);
         CREATE DATABASE halfway; CREATE TABLE halfway.t (f FLOAT);
         INSERT INTO halfway.t VALUES (67108904), (149510992), (POW(2, 88)), (POW(2, 91)), (POW(2, 24)), (1024);",
    );
    let what = "2 value(s) with more than six digits in FLOAT columns (prices.amount)";
    let (_, asked) = migrate(&server, &["--json"]);
    assert!(
        asked.contains(&format!("{what} will be rounded")),
        "{asked}"
    );

    let (ok, out) = migrate(&server, &["--yes"]);
    assert!(!ok, "{out}");
    assert!(out.contains("shop: copied, but NOT verified"), "{out}");
    assert!(out.contains(&format!("{what} were rounded")), "{out}");
    assert!(out.contains("Everything else is the same"), "{out}");
    assert!(out.contains("plain: copied and verified"), "{out}");
    // Exactly half way between two, and the powers of two with a smaller step below them: what
    // Kiln counts is what changed.
    let bits = "SELECT f + 0e0 FROM halfway.t";
    let changed = server
        .sql(bits)
        .lines()
        .zip(server.kilns_sql(bits).lines())
        .filter(|(theirs, ours)| theirs != ours)
        .count();
    assert!(changed >= 3, "{changed}");
    let said = format!("{changed} value(s) with more than six digits in FLOAT columns (t.f)");
    assert!(out.contains(&said), "{said} in {out}");
    let exactly = "SELECT id FROM shop.prices WHERE amount + 0e0 = 10000.7802734375";
    assert_eq!(server.sql(exactly), "1");
    assert_eq!(
        server.kilns_sql(exactly),
        "",
        "if it is kept now, say so instead"
    );

    // A snapshot is such a dump: said when it is taken, and before anything goes back to it.
    let out = server.kiln_ok(&["db", "snapshot", "theirs", "shop"]);
    assert!(out.contains(&format!("{what} are rounded")), "{out}");
    let snapshots = server.kiln_ok(&["db", "snapshots", "theirs"]);
    let file = snapshots
        .split_whitespace()
        .find(|w| w.contains("shop--"))
        .unwrap();
    let (_, out) = server.kiln(&["--json", "db", "rollback", "theirs", file]);
    assert!(out.contains(&format!("{what} are rounded")), "{out}");
    assert!(out.contains("won't all come back"), "{out}");

    // An event it can't write is left out with a warning only, those after it too.
    server.sql(
        "CREATE DATABASE timed; CREATE TABLE timed.t (s TEXT);
         CREATE EVENT timed.odd ON SCHEDULE EVERY 1 DAY DO DELETE FROM timed.t WHERE s = ';;';",
    );
    let out = server.kiln_ok(&["db", "snapshot", "theirs", "timed"]);
    assert!(out.contains("left out odd"), "{out}");
}

/// `mysqldump` writes `DELIMITER ;` once, after the last of several events: each of them is changed.
#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn every_event_of_a_copy_runs_as_an_account_that_is_there() {
    let server = Server::start("theirs").with_kilns("mysql-9.7");
    server.sql(
        "CREATE DATABASE shop COLLATE utf8mb4_bin; CREATE TABLE shop.t (id INT); CREATE USER 'app'@'%'; GRANT ALL ON shop.* TO 'app'@'%';
         CREATE DEFINER='app'@'%' EVENT shop.a ON SCHEDULE EVERY 1 DAY DO DELETE FROM shop.t;
         CREATE DEFINER='app'@'%' EVENT shop.b ON SCHEDULE EVERY 1 DAY DO DELETE FROM shop.t;
         ALTER DATABASE shop COLLATE utf8mb4_unicode_ci;
         CREATE DEFINER='app'@'%' EVENT shop.c ON SCHEDULE EVERY 1 DAY DO DELETE FROM shop.t;",
    );
    server.kilns_sql("CREATE DATABASE shop COLLATE utf8mb4_general_ci;");
    let (ok, out) = migrate(&server, &["shop", "--as", "shop2", "--yes"]);
    assert!(ok && out.contains("copied and verified"), "{out}");
    assert!(
        out.contains("3 view(s), trigger(s), routine(s) or event(s)"),
        "{out}"
    );
    assert_eq!(
        server.kilns_sql("SELECT DISTINCT definer FROM information_schema.events"),
        "root@localhost"
    );
    // The database that has the original's name is as it was.
    let collations = "SELECT schema_name, default_collation_name FROM information_schema.schemata WHERE schema_name LIKE 'shop%' ORDER BY 1";
    assert_eq!(
        server.kilns_sql(collations),
        "shop\tutf8mb4_general_ci\nshop2\tutf8mb4_unicode_ci"
    );
}

/// One server under two names, and another program on the port of Kiln's (I-181).
#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn the_same_server_or_a_strangers_is_never_taken_for_kilns() {
    let server = Server::start("theirs").with_kilns("mysql-9.7");
    server.sql("CREATE DATABASE shop; CREATE TABLE shop.users (id INT);");
    // As Docker publishes a port: on every address, where Kiln's has 127.0.0.1 and is reached.
    let docker = std::net::TcpListener::bind(("0.0.0.0", server.kilns_port())).unwrap();
    server.kiln_ok(&["db", "list", "mysql-9.7"]);
    drop(docker);
    // Another tool's server there, by its program's name, isn't what answers either.
    let programs = server.root().join("programs");
    std::fs::create_dir(&programs).unwrap();
    let theirs = programs.join("mysqld.exe");
    let shell =
        std::env::var("SystemRoot").unwrap() + r"\System32\WindowsPowerShell\v1.0\powershell.exe";
    std::fs::copy(shell, &theirs).unwrap();
    let listen = format!(
        "$l = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Any, {}); $l.Start(); 'ready'; Start-Sleep 120",
        server.kilns_port()
    );
    let mut docker = std::process::Command::new(&theirs)
        .args(["-NoProfile", "-Command", &listen])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut ready = [0_u8; 5];
    std::io::Read::read_exact(docker.stdout.as_mut().unwrap(), &mut ready).unwrap();
    // Nor is what such a container has offered: its login would go to Kiln's. One on another port is.
    let other = std::net::TcpListener::bind(("0.0.0.0", 0)).unwrap();
    let free = other.local_addr().unwrap().port();
    let printed = server.root().join("listed.txt");
    let line =
        |name: &str, port: u16| format!("{name}\tmysql:8.4\trunning\t0.0.0.0:{port}->3306/tcp\n");
    std::fs::write(
        &printed,
        line("hidden", server.kilns_port()) + &line("seen", free),
    )
    .unwrap();
    std::fs::write(
        programs.join("docker.cmd"),
        format!("@type \"{}\"\r\n", printed.display()),
    )
    .unwrap();
    let scan = std::process::Command::new(env!("CARGO_BIN_EXE_kiln"))
        .args(["--json", "migrate", "scan"])
        .env("APPDATA", server.root().join("Roaming"))
        .env("LOCALAPPDATA", server.root().join("Local"))
        .env("PATH", &programs)
        .output()
        .unwrap();
    docker.kill().unwrap();
    docker.wait().unwrap();
    let scan = String::from_utf8_lossy(&scan.stdout).into_owned();
    assert!(scan.contains(r#"the container \"seen\""#), "{scan}");
    assert!(!scan.contains(r#"the container \"hidden\""#), "{scan}");
    let scan: serde_json::Value = serde_json::from_str(&scan).unwrap();
    let servers = scan["data"]["servers"].as_array().unwrap();
    assert!(servers.iter().any(|s| s["port"] == free), "{scan}");
    let on_kilns = |s: &serde_json::Value| s["port"] == server.kilns_port();
    assert!(!servers.iter().any(on_kilns), "{scan}");
    drop(other);
    let ours = |port: u16| {
        let state = server.root().join("Roaming").join("Kiln");
        let (mut store, _) = kiln_state::StateStore::open_dir(&state).unwrap();
        let mut record = store
            .services()
            .unwrap()
            .into_iter()
            .find(|s| s.name == "mysql-9.7")
            .unwrap();
        record.ports = [("mysql".to_owned(), port)].into();
        store.put_service(&record).unwrap();
    };

    // Kiln's own took the port the attached one had, or the other way round.
    ours(server.port());
    let (ok, out) = migrate(&server, &["shop", "--as", "shop2", "--yes"]);
    assert!(!ok, "{out}");
    assert!(
        out.contains("the same server under two names") || out.contains("so Kiln leaves it alone"),
        "{out}"
    );
    assert!(!server.sql("SHOW DATABASES").contains("shop2"));

    // This test holds the port: whatever it is, it isn't Kiln's MySQL.
    let stranger = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    ours(stranger.local_addr().unwrap().port());
    for command in [
        &["migrate", "databases", "theirs", "mysql-9.7", "--yes"][..],
        &["db", "drop", "mysql-9.7", "shop"],
        &["db", "create", "mysql-9.7", "fresh"],
    ] {
        let (ok, out) = server.kiln(command);
        assert!(!ok && out.contains("so Kiln leaves it alone"), "{out}");
    }
}

/// What the app does with Stop (ADR 0109), at each of a copy's steps: what was being made is taken
/// away, what is whole stays, and what comes after isn't begun.
#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn a_copy_can_be_stopped_at_any_step_and_leaves_nothing_half_made() {
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::process::{Command, Stdio};

    let server = Server::start("theirs").with_kilns("mysql-9.7");
    // Some 100 MB, so that each step takes a while.
    server.sql(
        "CREATE DATABASE a_small; CREATE TABLE a_small.t (id INT); INSERT INTO a_small.t VALUES (1);
         CREATE DATABASE big; CREATE TABLE big.t (id INT PRIMARY KEY AUTO_INCREMENT, v LONGTEXT);
         INSERT INTO big.t (v) VALUES (REPEAT('kiln ', 160000)), (REPEAT('kiln ', 160000));
         INSERT INTO big.t (v) SELECT v FROM big.t; INSERT INTO big.t (v) SELECT v FROM big.t;
         INSERT INTO big.t (v) SELECT v FROM big.t; INSERT INTO big.t (v) SELECT v FROM big.t;
         INSERT INTO big.t (v) SELECT v FROM big.t; INSERT INTO big.t (v) SELECT v FROM big.t;
         CREATE DATABASE later; CREATE TABLE later.t (id INT);",
    );
    // The last time, an app makes a table of its own there first: that isn't Kiln's to take away.
    let steps = [
        ("reading", false),
        ("loading", false),
        ("checking", false),
        ("loading", true),
    ];
    for (step, used) in steps {
        let mut copy = Command::new(env!("CARGO_BIN_EXE_kiln"))
            .args([
                "--json",
                "--confirmed",
                "migrate",
                "databases",
                "theirs",
                "mysql-9.7",
            ])
            .env("APPDATA", server.root().join("Roaming"))
            .env("LOCALAPPDATA", server.root().join("Local"))
            .env("KILN_STOP_ON_STDIN", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = copy.stdin.take();
        let mut last = serde_json::Value::Null;
        for line in BufReader::new(copy.stdout.take().unwrap()).lines() {
            let event: serde_json::Value = serde_json::from_str(&line.unwrap()).unwrap();
            let item = &event["item"];
            if item["database"] == "a_small" && item["state"] == "reading" && step == "loading" {
                // One the plan didn't have is in the dump, and in the copy: it is Kiln's.
                server.sql("CREATE TABLE IF NOT EXISTS big.since (id INT)");
            }
            if item["database"] == "big" && item["state"] == step {
                if used {
                    // Kiln has made the database by then.
                    server.kilns_sql("CREATE TABLE big.own (id INT)");
                } else if step == "loading" {
                    // Stopped once the table the plan didn't have is in the copy.
                    let began = std::time::Instant::now();
                    while !server.kilns_sql("SHOW TABLES FROM big").contains("since") {
                        assert!(began.elapsed().as_secs() < 30, "it never came");
                    }
                }
                input.take().unwrap().write_all(b"\n").unwrap();
            }
            last = event;
        }
        assert!(!copy.wait().unwrap().success(), "{step}: {last}");
        assert!(
            last["message"].as_str().unwrap().contains("as you asked"),
            "{last}"
        );
        let state = |name: &str| {
            let all = last["data"]["databases"].as_array().unwrap();
            let one = all.iter().find(|d| d["database"] == name).unwrap();
            one["state"].as_str().unwrap().to_owned()
        };
        assert_eq!(state("a_small"), "verified");
        assert_eq!(state("later"), "skipped", "{step}");
        let there = server.kilns_sql("SHOW DATABASES");
        // Loaded whole, it stays, and says that it wasn't compared.
        let whole = step == "checking";
        assert_eq!(
            state("big"),
            if whole { "copied" } else { "failed" },
            "{last}"
        );
        assert_eq!(there.contains("big"), whole || used, "{step}: {there}");
        if used {
            assert!(
                last.to_string()
                    .contains("Something else made tables in big"),
                "{last}"
            );
            assert!(server.kilns_sql("SHOW TABLES FROM big").contains("own"));
        }
        assert!(!there.contains("later"), "{step}: {there}");
        let left: Vec<_> = std::fs::read_dir(server.root().join(r"Local\Kiln\migrations"))
            .unwrap()
            .map(|f| f.unwrap().file_name())
            .collect();
        // The dump of the one that wasn't compared stays, from that step on; the last leaves its note.
        assert_eq!(
            left.len(),
            usize::from(whole) + 2 * usize::from(used),
            "{step}: {left:?}"
        );
        server.kilns_sql("DROP DATABASE a_small; DROP DATABASE IF EXISTS big;");
        assert_eq!(server.sql("SELECT COUNT(*) FROM big.t"), "128");
    }
}

/// A dump names its own database in one place: where a trigger was made under another
/// collation than the database has now. Loaded under another name, that must not reach the
/// database that has the first one (I-123).
#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn a_copy_under_another_name_leaves_the_first_ones_database_alone() {
    let server = Server::start("theirs").with_kilns("mysql-9.7");
    server.sql(
        "CREATE DATABASE shop COLLATE utf8mb4_unicode_ci; CREATE TABLE shop.t (id INT);
         CREATE TRIGGER shop.up BEFORE INSERT ON shop.t FOR EACH ROW SET NEW.id = NEW.id + 1;
         ALTER DATABASE shop COLLATE utf8mb4_general_ci;",
    );
    server.kilns_sql("CREATE DATABASE shop COLLATE utf8mb4_bin;");
    let collations = "SELECT schema_name, default_collation_name FROM information_schema.schemata
        WHERE schema_name LIKE 'shop%' ORDER BY schema_name";
    let as_made = "shop\tutf8mb4_bin\nshop2\tutf8mb4_general_ci";

    // A load of that name was cut off once, before the database was made again (ADR 0116).
    let notes = server.root().join("Local").join("Kiln").join("loading");
    std::fs::create_dir_all(&notes).unwrap();
    let note = r#"{"instance":"mysql-9.7","database":"shop2","attempts":[{"what":"a rollback to x.sql","before":null,"began":"20261226-120000"}]}"#;
    std::fs::write(notes.join("note.json"), note).unwrap();
    let (_, out) = server.kiln(&["db", "list", "mysql-9.7"]);
    assert!(out.contains("never finished"), "{out}");
    let (ok, out) = migrate(&server, &["shop", "--as", "shop2", "--yes"]);
    assert!(ok, "{out}");
    assert_eq!(server.kilns_sql(collations), as_made);
    let (_, out) = server.kiln(&["db", "list", "mysql-9.7"]);
    assert!(!out.contains("never finished"), "the copy is whole: {out}");

    // The same for a file loaded by hand.
    let file = server.root().join("shop.sql");
    let file = file.to_str().unwrap();
    server.kiln_ok(&["db", "dump", "theirs", "shop", "--output", file]);
    server.kilns_sql("DROP DATABASE shop2; CREATE DATABASE shop2 COLLATE utf8mb4_general_ci;");
    server.kiln_ok(&["db", "restore", "mysql-9.7", file, "shop2"]);
    assert_eq!(server.kilns_sql(collations), as_made);
}

/// A project's `.env` with its database, `shop`, on Kiln's server.
fn env_on(server: &Server) -> String {
    format!(
        "APP_URL=http://shop.test\nDB_CONNECTION=mysql\nDB_PORT={}\nDB_DATABASE=shop\nDB_USERNAME=root\n",
        server.kilns_port()
    )
}

/// Two worktrees side by side, one with an empty database and one with a copy: what each does
/// reaches neither the other nor the project's, and only what Kiln made for one goes with it.
#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn worktrees_have_databases_of_their_own() {
    let server = Server::start("theirs").with_kilns("mysql-9.7");
    server.kilns_sql(
        "CREATE DATABASE shop COLLATE utf8mb4_unicode_ci; CREATE TABLE shop.users (name TEXT);
         INSERT INTO shop.users VALUES ('main');
         CREATE TRIGGER shop.up BEFORE INSERT ON shop.users FOR EACH ROW SET NEW.name = UPPER(NEW.name);
         CREATE DATABASE shop_taken; CREATE TABLE shop_taken.mine (id INT);",
    );
    let env = env_on(&server);
    let shop = Project::within(server.root(), &env);
    let add = |branch: &str, db: &str| {
        let args = [
            "git", "worktree", "add", "shop", branch, "--new", "--db", db,
        ];
        shop.command(&args).spawn().unwrap()
    };
    // Both at once, as two assistants would.
    for child in [add("a", "empty"), add("b", "copy")] {
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let named = |branch: &str| {
        let tree = shop.beside(&format!("shop-{branch}"));
        std::fs::read_to_string(tree.join(".env")).unwrap()
    };
    assert_eq!(
        named("b"),
        env.replace("shop.test", "b.shop.test")
            .replace("DATABASE=shop", "DATABASE=shop_b")
    );
    assert!(named("a").contains("DB_DATABASE=shop_a\n"));
    assert_eq!(shop.env(), env);
    assert_eq!(server.kilns_sql("SHOW TABLES FROM shop_a"), "");
    assert_eq!(
        server.kilns_sql(
            "SELECT default_collation_name FROM information_schema.schemata WHERE schema_name IN ('shop_a', 'shop_b')"
        ),
        "utf8mb4_unicode_ci\nutf8mb4_unicode_ci"
    );
    server
        .kilns_sql("INSERT INTO shop_b.users VALUES ('b'); CREATE TABLE shop_a.users (name TEXT);");
    let rows = "SELECT name FROM shop.users; SELECT name FROM shop_b.users ORDER BY name;";
    assert_eq!(server.kilns_sql(rows), "main\nB\nmain");
    let out = shop.kiln_ok(&["--json", "git", "branches", "shop"]);
    assert!(
        out.contains(r#""name":"shop_a""#) && out.contains(r#""name":"shop_b""#),
        "{out}"
    );

    // One that is there is somebody's: the next name is taken.
    let args = [
        "git", "worktree", "add", "shop", "taken", "--new", "--db", "empty",
    ];
    let out = shop.kiln_ok(&args);
    assert!(out.contains("shop_taken_2"), "{out}");
    assert_eq!(server.kilns_sql("SHOW TABLES FROM shop_taken"), "mine");

    // Kept unless asked for, and then with a snapshot, whatever the setting for those says.
    let out = shop.kiln_ok(&["git", "worktree", "remove", "shop", "b"]);
    assert!(out.contains("shop_b on mysql-9.7 is kept"), "{out}");
    assert_eq!(server.kilns_sql("SELECT COUNT(*) FROM shop_b.users"), "2");
    shop.kiln_ok(&["db", "snapshot-settings", "--auto", "off"]);
    // Another site moved to it: not deleted under that one.
    let main_env = shop.folder().join(".env");
    std::fs::write(&main_env, env.replace("DATABASE=shop", "DATABASE=shop_a")).unwrap();
    let drop_a = [
        "git",
        "worktree",
        "remove",
        "shop",
        "a",
        "--delete-database",
    ];
    let (ok, out) = shop.kiln(&drop_a);
    assert!(!ok && out.contains("used by shop.test"), "{out}");
    assert!(shop.beside("shop-a").exists());
    std::fs::write(&main_env, &env).unwrap();
    let out = shop.kiln_ok(&drop_a);
    assert!(out.contains("--before-drop.sql"), "{out}");
    let left = server.kilns_sql("SHOW DATABASES LIKE 'shop%'");
    assert_eq!(left, "shop\nshop_b\nshop_taken\nshop_taken_2");

    // Dropped with Kiln, and made again by the user: theirs now.
    let drop = [
        "--json",
        "--confirmed",
        "db",
        "drop",
        "mysql-9.7",
        "shop_taken_2",
    ];
    shop.kiln_ok(&drop);
    server.kilns_sql("CREATE DATABASE shop_taken_2;");
    let args = [
        "git",
        "worktree",
        "remove",
        "shop",
        "taken",
        "--delete-database",
    ];
    let (ok, out) = shop.kiln(&args);
    assert!(!ok && out.contains("made no database"), "{out}");
    assert_eq!(server.kilns_sql(rows), "main\nB\nmain");
}

/// A database's name doesn't make it Kiln's: dropped and made again outside Kiln it is the
/// user's. Rolled back by Kiln, which makes it again itself, it is still the worktree's.
#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn a_worktrees_database_made_again_by_someone_else_is_never_deleted() {
    let server = Server::start("theirs").with_kilns("mysql-9.7");
    server.kilns_sql("CREATE DATABASE shop; CREATE TABLE shop.users (name TEXT);");
    let shop = Project::within(server.root(), &env_on(&server));
    let args = [
        "git", "worktree", "add", "shop", "r", "--new", "--db", "copy",
    ];
    shop.kiln_ok(&args);
    shop.kiln_ok(&["db", "snapshot", "mysql-9.7", "shop_r"]);
    let list = shop.kiln_ok(&["db", "snapshots", "mysql-9.7"]);
    let snapshot = list
        .split_whitespace()
        .find(|w| w.starts_with("shop_r--"))
        .unwrap();
    shop.kiln_ok(&[
        "--json",
        "--confirmed",
        "db",
        "rollback",
        "mysql-9.7",
        snapshot,
    ]);
    let drop_r = [
        "git",
        "worktree",
        "remove",
        "shop",
        "r",
        "--delete-database",
    ];
    server.kilns_sql(
        "DROP DATABASE shop_r; CREATE DATABASE shop_r; CREATE TABLE shop_r.mine (id INT);",
    );
    let (ok, out) = shop.kiln(&drop_r);
    assert!(!ok && out.contains("made again since"), "{out}");
    assert!(shop.beside("shop-r").join(".env").exists());
    shop.kiln_ok(&drop_r[..5]);
    assert_eq!(server.kilns_sql("SHOW TABLES FROM shop_r"), "mine");
    server.kilns_sql("DROP DATABASE shop_r;");
    shop.kiln_ok(&["git", "worktree", "add", "shop", "r", "--db", "copy"]);
    let list = shop.kiln_ok(&["db", "snapshots", "mysql-9.7"]);
    let snapshot = list
        .split_whitespace()
        .find(|w| w.starts_with("shop_r--"))
        .unwrap();
    shop.kiln_ok(&[
        "--json",
        "--confirmed",
        "db",
        "rollback",
        "mysql-9.7",
        snapshot,
    ]);
    shop.kiln_ok(&drop_r);
}

/// A database that can't be copied: the worktree, its branch, its site and the half-made
/// database are all gone again.
#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn a_worktree_whose_database_cant_be_copied_isnt_made() {
    let server = Server::start("theirs").with_kilns("mysql-9.7");
    server.kilns_sql(
        "CREATE DATABASE shop; CREATE TABLE shop.t (id INT); CREATE VIEW shop.v AS SELECT * FROM shop.t;
         DROP TABLE shop.t;",
    );
    let shop = Project::within(server.root(), &env_on(&server));
    let args = [
        "git", "worktree", "add", "shop", "x", "--new", "--db", "copy",
    ];
    let (ok, out) = shop.kiln(&args);
    assert!(!ok && out.contains("nothing of it was kept"), "{out}");
    assert_eq!(server.kilns_sql("SHOW DATABASES LIKE 'shop%'"), "shop");
    assert!(!shop.beside("shop-x").exists());
    assert!(!shop.git(&["branch"]).contains('x'));
    let left: Vec<_> = std::fs::read_dir(shop.local().join("worktrees"))
        .unwrap()
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// An assistant may roll back a database it made, whatever capitals it was asked for in, and
/// after a rollback, which makes it anew. One the user made since under its name is the user's.
#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn an_assistants_database_is_its_own_until_the_user_makes_one_of_that_name() {
    let server = Server::start("theirs").with_kilns("mysql-9.7");
    let shop = Project::within(server.root(), "A=b\n");
    shop.kiln_ok(&["mcp", "access", "isolate"]);
    let on = |database: &str| json!({"service": "mysql-9.7", "database": database});
    let said = session(
        &shop,
        &[
            ("kiln_database_create", on("Demo")),
            ("kiln_database_snapshot", on("Demo")),
        ],
    );
    assert!(!said[0].1 && !said[1].1, "{said:?}");
    server.kilns_sql("CREATE TABLE demo.later (id INT);");
    let list = shop.kiln_ok(&["db", "snapshots", "mysql-9.7"]);
    let snapshot = list
        .split_whitespace()
        .find(|w| w.to_lowercase().starts_with("demo--"))
        .unwrap();
    let back = (
        "kiln_database_rollback",
        json!({"service": "mysql-9.7", "snapshot": snapshot}),
    );
    for _ in 0..2 {
        let said = session(&shop, std::slice::from_ref(&back));
        assert!(!said[0].1, "{said:?}");
        assert_eq!(server.kilns_sql("SHOW TABLES FROM demo"), "");
    }
    server.kilns_sql("DROP DATABASE demo; CREATE DATABASE demo; CREATE TABLE demo.mine (id INT);");
    let said = session(&shop, &[back]);
    assert!(
        said[0].1 && said[0].0.contains("needs `change`"),
        "{said:?}"
    );
    assert_eq!(server.kilns_sql("SHOW TABLES FROM demo"), "mine");
}

/// Nothing tells a MySQL database on a server Kiln doesn't run from a later one of its name.
#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn on_an_attached_server_no_database_is_deleted_by_its_name() {
    let server = Server::start("theirs");
    server.sql("CREATE DATABASE shop;");
    let env = format!(
        "DB_CONNECTION=mysql\nDB_PORT={}\nDB_DATABASE=shop\nDB_USERNAME=root\n",
        server.port()
    );
    let shop = Project::within(server.root(), &env);
    let add = [
        "git", "worktree", "add", "shop", "x", "--new", "--db", "empty",
    ];
    shop.kiln_ok(&add);
    server.sql("DROP DATABASE shop_x; CREATE DATABASE shop_x; CREATE TABLE shop_x.mine (id INT);");
    let remove = [
        "git",
        "worktree",
        "remove",
        "shop",
        "x",
        "--delete-database",
    ];
    let (ok, out) = shop.kiln(&remove);
    assert!(!ok && out.contains("can't tell"), "{out}");
    assert_eq!(server.sql("SHOW TABLES FROM shop_x"), "mine");
    let out = shop.kiln_ok(&remove[..5]);
    assert!(out.contains("shop_x on theirs is kept"), "{out}");
    assert_eq!(server.sql("SHOW TABLES FROM shop_x"), "mine");
}
