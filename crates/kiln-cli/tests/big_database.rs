//! A database of several gigabytes through all that Kiln does with one, with a real `MySQL` that it
//! runs: a snapshot, a rollback, a copy on the same server and a drop. It prints how long each took. By
//! hand only: it needs four times the room, and minutes.
//!
//! ```powershell
//! $env:KILN_TEST_MYSQL = "$env:LOCALAPPDATA\Kiln\services\bin\mysql\9.7.4"
//! $env:KILN_TEST_GIGABYTES = 4
//! cargo test --release -p kiln-cli --test big_database -- --ignored --nocapture
//! ```

#![cfg(windows)]

mod supervised;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use supervised::Kiln;

#[test]
#[ignore = "needs MySQL, room and time: see the top of this file"]
fn a_database_of_several_gigabytes_comes_through_everything() {
    let gigabytes: u64 = std::env::var("KILN_TEST_GIGABYTES")
        .expect("KILN_TEST_GIGABYTES isn't set")
        .parse()
        .unwrap();
    let programs = std::env::var_os("KILN_TEST_MYSQL").expect("KILN_TEST_MYSQL isn't set");
    let programs: PathBuf = Path::new(&programs).components().collect();
    let version = programs.file_name().unwrap().to_str().unwrap().to_owned();
    let kiln = Kiln::with("mysql", &version, |bin, _| {
        let made = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(bin)
            .arg(&programs)
            .output()
            .unwrap();
        assert!(made.status.success());
    });
    let port = kiln.port();
    let sql = |text: &str| kiln.sql(port, text).unwrap_or_else(|e| panic!("{e}{text}"));
    let timed = |what: &str, run: &mut dyn FnMut()| {
        let began = Instant::now();
        run();
        println!("{:>7.1} s  {what}", began.elapsed().as_secs_f64());
    };

    // Four tables of rows of a kilobyte, no two alike, and one with a file of 30 MB in it, as an app
    // that keeps uploads in its database has.
    let rows = gigabytes * 250_000;
    timed(&format!("filled with {gigabytes} GB"), &mut || {
        sql("CREATE DATABASE big; CREATE DATABASE other;
             CREATE TABLE big.digits (d INT); INSERT INTO big.digits VALUES (0),(1),(2),(3),(4),(5),(6),(7),(8),(9);
             CREATE TABLE big.files (id INT PRIMARY KEY, name VARCHAR(50), body LONGBLOB);
             INSERT INTO big.files VALUES (1, 'upload.zip', REPEAT(RANDOM_BYTES(1000), 30000));");
        for table in ["a", "b", "c", "z"] {
            sql(&format!(
                "CREATE TABLE big.{table} (id INT PRIMARY KEY, v VARCHAR(10), body TEXT);"
            ));
            for from in (0..rows).step_by(100_000) {
                let many = (rows - from).min(100_000);
                sql(&format!(
                    "INSERT INTO big.{table} SELECT n, 'first', REPEAT(SHA2(CONCAT('{table}', n), 512), 7) FROM
                       (SELECT {from} + a.d + 10*b.d + 100*c.d + 1000*d.d + 10000*e.d AS n
                          FROM big.digits a, big.digits b, big.digits c, big.digits d, big.digits e
                         ORDER BY n LIMIT {many}) r;"
                ));
            }
        }
    });
    let sums = |database: &str| {
        let of = |table: &str| {
            sql(&format!(
                "SELECT COUNT(*), SUM(CRC32(CONCAT_WS('#', id, v, body))) FROM {database}.{table}"
            ))
        };
        let file = sql(&format!(
            "SELECT LENGTH(body), SHA2(body, 256) FROM {database}.files"
        ));
        [of("a"), of("b"), of("c"), of("z"), file]
    };
    let first = sums("big");
    println!("           {first:?}");

    let db = |what: &str, rest: &[&str]| {
        let mut args = vec!["--json", "--confirmed", "db", what, &kiln.name];
        args.extend(rest);
        kiln.ok(&args)
    };
    let snapshot = || {
        let said = kiln.ok(&["db", "snapshots", &kiln.name]);
        said.split_whitespace()
            .find(|w| w.starts_with("big--"))
            .unwrap()
            .to_owned()
    };
    timed("a snapshot", &mut || drop(db("snapshot", &["big"])));
    let taken = snapshot();
    sql("UPDATE big.a SET v = 'second' WHERE id < 1000; DROP TABLE big.z;");
    timed("rolled back, with a snapshot first", &mut || {
        drop(db("rollback", &[&taken]));
    });
    assert_eq!(sums("big"), first);

    let file = kiln
        .local()
        .join("services")
        .join(&kiln.name)
        .join("snapshots")
        .join(&taken);
    timed("its file loaded as another database", &mut || {
        drop(db("restore", &[file.to_str().unwrap(), "copy"]));
    });
    assert_eq!(sums("copy"), first);
    kiln.ok(&["db", "snapshot-settings", "--auto", "off"]);
    timed("dropped", &mut || drop(db("drop", &["copy"])));
    timed("listed", &mut || drop(db("list", &[])));
    timed("the server stopped", &mut || {
        drop(kiln.ok(&["service", "stop", &kiln.name]));
    });
    timed("and started", &mut || {
        drop(kiln.ok(&["service", "start", &kiln.name]));
    });
    assert_eq!(sums("big"), first);
}
