//! Two changes to one database at once, and one that is cut off, with a real `MySQL` that Kiln
//! runs. The database is big enough for the second to come in the middle of the first. `KILN_TEST_MYSQL`
//! names the programs, as for `databases.rs`, in a folder called as their version:
//!
//! ```powershell
//! $env:KILN_TEST_MYSQL = "$env:LOCALAPPDATA\Kiln\services\bin\mysql\9.7.4"
//! cargo test -p kiln-cli --test database_changes -- --ignored
//! ```

#![cfg(windows)]

mod supervised;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use supervised::{Kiln, finished};

/// As a Laravel project has them, many small tables: enough for a load of some seconds.
const TABLES: u64 = 16;
const ROWS: u64 = 12_000;

/// Kiln's `MySQL` with `shop` in it.
struct Shop {
    kiln: Kiln,
    port: u16,
    /// A snapshot of `shop` when every row of it said `first`. Now they all say `second`: a mix of
    /// the two, or a table too few, is a database that was read half-way.
    first: String,
    /// Kept as long as this one is used: the next test may begin with it too.
    _made: Option<Arc<Shop>>,
}

/// The first `shop` made, stopped: each test begins with a copy of it, which takes a second instead of
/// most of a minute. It goes when no test uses it any more.
static MADE: Mutex<Weak<Shop>> = Mutex::new(Weak::new());

/// Kiln's `MySQL` in a sandbox, with what is in `other`.
fn mysql(other: Option<&Kiln>) -> Kiln {
    let programs = std::env::var_os("KILN_TEST_MYSQL").expect("KILN_TEST_MYSQL isn't set");
    // Components joined again: `mklink` takes a forward slash for an option.
    let programs: PathBuf = Path::new(&programs).components().collect();
    let version = programs.file_name().unwrap().to_str().unwrap().to_owned();
    // A junction to the programs: they are 300 MB.
    Kiln::with_what_is_in(other, "mysql", &version, |bin, _| {
        let made = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(bin)
            .arg(&programs)
            .output()
            .unwrap();
        assert!(made.status.success());
    })
}

impl Shop {
    fn new() -> Self {
        let made = {
            let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);
            made.upgrade().unwrap_or_else(|| {
                let shop = Arc::new(Self::made_anew());
                *made = Arc::downgrade(&shop);
                shop
            })
        };
        let kiln = mysql(Some(&made.kiln));
        let port = kiln.port();
        Self {
            kiln,
            port,
            first: made.first.clone(),
            _made: Some(made),
        }
    }

    fn made_anew() -> Self {
        let kiln = mysql(None);
        let port = kiln.port();
        let mut shop = Self {
            kiln,
            port,
            first: String::new(),
            _made: None,
        };
        let more = |n| {
            format!(
                "CREATE TABLE shop.t{n} LIKE shop.t10; INSERT INTO shop.t{n} SELECT * FROM shop.t10;"
            )
        };
        shop.sql(&format!(
            "SET SESSION cte_max_recursion_depth = {ROWS};
             CREATE DATABASE shop; CREATE TABLE shop.t10 (id INT PRIMARY KEY, v VARCHAR(10), pad CHAR(120));
             INSERT INTO shop.t10 WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {ROWS})
               SELECT i, 'first', REPEAT('x', 120) FROM n;
             {}",
            (11..10 + TABLES).map(more).collect::<String>()
        ));
        shop.first = shop.snapshot();
        let second = |n| format!("UPDATE shop.t{n} SET v = 'second';");
        shop.sql(&(10..10 + TABLES).map(second).collect::<String>());
        shop.kiln.ok(&["service", "stop", &shop.kiln.name]);
        shop
    }

    fn sql(&self, sql: &str) -> String {
        self.kiln
            .sql(self.port, sql)
            .unwrap_or_else(|e| panic!("{e}"))
    }

    /// The arguments for a `kiln db …` of this server, with the yes to its question.
    fn db<'a>(&'a self, what: &'a str, rest: &'a [&'a str]) -> Vec<&'a str> {
        let mut args = vec!["--json", "--confirmed", "db", what, &self.kiln.name];
        args.extend(rest);
        args
    }

    fn ok(&self, what: &str, rest: &[&str]) -> String {
        self.kiln.ok(&self.db(what, rest))
    }

    /// Takes a snapshot of `shop`; its file's name.
    fn snapshot(&self) -> String {
        let before = self.snapshots();
        self.ok("snapshot", &["shop"]);
        let new = self.snapshots().into_iter().find(|s| !before.contains(s));
        new.expect("a new snapshot")
    }

    /// The snapshots Kiln lists.
    fn snapshots(&self) -> Vec<String> {
        let said = self.kiln.ok(&["db", "snapshots", &self.kiln.name]);
        let files = said.split_whitespace().filter(|w| w.starts_with("shop--"));
        files.map(str::to_owned).collect()
    }

    /// Waits until `shop` was dropped and is being filled again.
    fn until_half_loaded(&self) {
        let deadline = Instant::now() + Duration::from_secs(300);
        let tables = || {
            self.sql("SELECT COUNT(*) FROM information_schema.tables WHERE table_schema = 'shop'")
                .parse::<u64>()
                .unwrap()
        };
        while !(1..TABLES / 2).contains(&tables()) {
            assert!(Instant::now() < deadline, "it was never half loaded");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Waits until Kiln's note is of this many loads that were begun.
    fn until_begun(&self, loads: usize) {
        let deadline = Instant::now() + Duration::from_secs(300);
        let begun = || {
            std::fs::read_dir(self.kiln.local().join("loading"))
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "json"))
                .filter_map(|p| std::fs::read_to_string(p).ok())
                .map(|note| note.matches("\"began\"").count())
                .max()
        };
        while begun() != Some(loads) {
            assert!(Instant::now() < deadline, "it never began");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// What `database` holds: every row, all alike. The word they say.
    fn whole(&self, database: &str) -> String {
        let tables: Vec<String> = (10..10 + TABLES)
            .map(|n| format!("SELECT v FROM {database}.t{n}"))
            .collect();
        let said = self.sql(&format!(
            "SELECT COUNT(*), COUNT(DISTINCT v), MIN(v) FROM ({}) r",
            tables.join(" UNION ALL ")
        ));
        let fields: Vec<&str> = said.split('\t').collect();
        let all = (TABLES * ROWS).to_string();
        assert_eq!(fields[..2], [all.as_str(), "1"], "{database}: {said}");
        fields[2].to_owned()
    }
}

/// A snapshot says that it is the database as it was: one asked for while a rollback fills it again
/// has to wait, at whatever moment it comes.
#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn a_snapshot_or_dump_during_a_rollback_has_the_whole_database() {
    let shop = Shop::new();
    let mut going = shop.kiln.started(&shop.db("rollback", &[&shop.first]));
    shop.until_half_loaded();
    let mut asked = Vec::new();
    while going.try_wait().unwrap().is_none() && asked.len() < 8 {
        let file = shop.kiln.root().join(format!("{}.sql", asked.len()));
        let file = file.to_str().unwrap().to_owned();
        let dump = shop
            .kiln
            .started(&shop.db("dump", &["shop", "--output", &file]));
        asked.push((file, dump));
        std::thread::sleep(Duration::from_millis(250));
    }
    assert!(asked.len() > 1, "the rollback was over too soon");
    let mut faults = Vec::new();
    for (file, dump) in asked {
        let (ok, out) = finished(dump);
        let kept = std::fs::read_to_string(&file).unwrap_or_default();
        let rows = kept.matches("'first'").count() as u64;
        if !ok || rows != TABLES * ROWS {
            faults.push(format!("{rows} rows, ok {ok}: {out}"));
        }
    }
    assert!(faults.is_empty(), "{faults:#?}");
    let (ok, out) = finished(going);
    assert!(ok, "{out}");

    let going = shop.kiln.started(&shop.db("rollback", &[&shop.first]));
    shop.until_half_loaded();
    let taken = shop.snapshot();
    let (ok, out) = finished(going);
    assert!(ok, "{out}");
    shop.sql("DROP DATABASE shop");
    shop.ok("rollback", &[&taken]);
    assert_eq!(shop.whole("shop"), "first");
}

/// The other way round: what a dump that has begun writes is whole, or it says that it failed.
#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn a_dump_that_a_rollback_comes_into_is_whole_or_fails() {
    let shop = Shop::new();
    let file = shop.kiln.root().join("during.sql");
    let args = ["shop", "--output", file.to_str().unwrap()];
    let mut dump = shop.kiln.started(&shop.db("dump", &args));
    // It has begun to write, and hasn't ended: or the rollback would come after it.
    let deadline = Instant::now() + Duration::from_secs(60);
    let begun = || {
        std::fs::read_dir(shop.kiln.root())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|e| e == "part"))
            .any(|e| std::fs::metadata(e.path()).is_ok_and(|m| m.len() > 0))
    };
    while !begun() {
        assert!(Instant::now() < deadline, "the dump never began");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(
        dump.try_wait().unwrap().is_none(),
        "the dump was over too soon"
    );
    shop.ok("rollback", &[&shop.first]);
    assert_eq!(shop.whole("shop"), "first");
    let (ok, out) = finished(dump);
    if ok {
        let kept = std::fs::read_to_string(&file).unwrap();
        let rows = |word: &str| kept.matches(word).count() as u64;
        let counts = (rows("'first'"), rows("'second'"));
        let all = TABLES * ROWS;
        assert!(counts == (all, 0) || counts == (0, all), "{counts:?}");
    } else {
        assert!(!file.exists(), "{out}");
    }
}

#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn two_rollbacks_at_once_leave_one_of_the_two_and_no_mix() {
    let shop = Shop::new();
    let second = shop.snapshot();
    let started =
        [&shop.first, &second].map(|file| shop.kiln.started(&shop.db("rollback", &[file])));
    for child in started {
        let (ok, out) = finished(child);
        assert!(ok, "{out}");
    }
    let left = shop.whole("shop");
    assert!(["first", "second"].contains(&left.as_str()), "{left}");
    // Each kept what it replaced, whole.
    let kept = shop.snapshots();
    let before: Vec<&String> = kept
        .iter()
        .filter(|f| f.contains("before-rollback"))
        .collect();
    assert_eq!(before.len(), 2, "{kept:?}");
    for file in before {
        shop.ok("rollback", &[file]);
        shop.whole("shop");
    }
}

/// An update of Kiln, or `kiln shutdown`, lets a rollback finish before it stops the server.
#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn a_shutdown_waits_for_a_rollback() {
    let shop = Shop::new();
    let going = shop.kiln.started(&shop.db("rollback", &[&shop.first]));
    shop.until_half_loaded();
    let said = shop.kiln.ok(&["shutdown"]);
    let (ok, out) = finished(going);
    assert!(ok, "{out}\n{said}");
    assert!(said.contains("shop") && said.contains("stopped"), "{said}");
    assert!(shop.kiln.sql(shop.port, "SELECT 1").is_err(), "{said}");
    shop.kiln.ok(&["services", "resume"]);
    assert_eq!(shop.whole("shop"), "first");
}

/// A `kiln` that is ended in the middle, as by a PC that goes off, leaves a part of the database.
/// Kiln says so from then on, and what it held is kept until the user has dealt with it.
/// A server that starts in the middle of it would leave a copy of two moments (ADR 0117).
#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn no_database_starts_while_its_data_is_being_kept() {
    let shop = Shop::new();
    let data = shop.kiln.instance().join("data");
    // Something to copy for a while, which the server doesn't look at: many files, as a few big ones
    // take no time.
    let filler = data.join("filler");
    std::fs::create_dir(&filler).unwrap();
    for n in 0..9000 {
        std::fs::write(filler.join(format!("{n}.bin")), [7u8; 4096]).unwrap();
    }
    let kept = || {
        std::fs::read_dir(shop.kiln.root())
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.to_string_lossy().contains("Kiln data ("))
    };
    let mut uninstall = shop.kiln.started(&["uninstall", "--yes", "--keep-data"]);
    while kept().is_none() {
        assert!(
            uninstall.try_wait().unwrap().is_none(),
            "{}",
            finished(uninstall).1
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    // Its data is being copied now. Everything that could bring the server up, again and again.
    let mut refused = 0;
    while data.is_dir() && uninstall.try_wait().unwrap().is_none() {
        let tries = [
            vec!["services", "resume"],
            vec!["services", "up"],
            vec!["service", "start", &shop.kiln.name],
            vec!["daemon", "start"],
        ]
        .map(|args| shop.kiln.started(&args));
        for one in tries {
            let (ok, text) = finished(one);
            // Once it deletes Kiln's folders there is no Kiln left to ask.
            if data.is_dir() && uninstall.try_wait().unwrap().is_none() {
                let no = ["nothing is started", "Kiln was stopped meanwhile"];
                assert!(!ok && no.iter().any(|no| text.contains(no)), "{text}");
                refused += 1;
            }
            let port = std::net::TcpStream::connect(("127.0.0.1", shop.port));
            assert!(port.is_err(), "the server is up: {text}");
        }
    }
    let (ok, text) = finished(uninstall);
    assert!(ok, "{text}");
    // Each round tries four ways. A slow PC gets through half of one.
    assert!(refused >= 2, "the copy was over too soon: {refused}");
    // What was kept is a whole database: a server comes up with it, and every row says the same.
    let kept = kept().unwrap();
    for (from, to) in [("", "data"), (" snapshots", "snapshots")] {
        let from = kept.join(format!("{}{from}", shop.kiln.name));
        supervised::copy_tree(&from, &shop.kiln.instance().join(to));
    }
    let kiln = mysql(Some(&shop.kiln));
    let port = kiln.port();
    let again = Shop {
        kiln,
        port,
        first: String::new(),
        _made: None,
    };
    assert_eq!(again.whole("shop"), "second");
}

#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn a_rollback_that_was_cut_off_is_said_and_can_be_put_right() {
    let shop = Shop::new();
    let mut going = shop.kiln.started(&shop.db("rollback", &[&shop.first]));
    shop.until_half_loaded();
    going.kill().unwrap();
    going.wait().unwrap();
    let before = shop
        .snapshots()
        .into_iter()
        .find(|f| f.contains("before-rollback"))
        .unwrap();

    let list = shop.kiln.ok(&["db", "list", &shop.kiln.name]);
    assert!(
        list.contains("never finished") && list.contains(&before),
        "{list}"
    );
    let list = shop.kiln.ok(&["--json", "db", "list", &shop.kiln.name]);
    assert!(list.contains(&format!("\"before\":\"{before}\"")), "{list}");
    let (_, said) = shop.kiln.run(&shop.db("snapshot", &["shop"]), "");
    assert!(
        said.contains("never finished") && said.contains(&before),
        "{said}"
    );

    let (_, said) = shop.kiln.run(&["doctor"], "");
    assert!(said.contains(&before), "{said}");

    // Newer automatic ones don't push it out while the database is only a part, and that is no
    // database to copy.
    shop.kiln.ok(&["db", "snapshot-settings", "--keep", "1"]);
    let mut again = shop.kiln.started(&shop.db("rollback", &[&shop.first]));
    shop.until_begun(2);
    again.kill().unwrap();
    again.wait().unwrap();
    let list = shop.kiln.ok(&["db", "list", &shop.kiln.name]);
    assert!(list.contains(&before), "still the whole one: {list}");
    assert!(shop.snapshots().contains(&before));

    // A file that doesn't load is put back to that part, which doesn't make it whole; nor does a file with
    // one of its tables.
    let broken = shop.kiln.root().join("broken.sql");
    std::fs::write(&broken, "CREATE TABLE x (id INT); NONSENSE;\n").unwrap();
    let load = |file: &Path| {
        let args = ["--json", "--confirmed", "db", "restore", &shop.kiln.name];
        let mut args = args.to_vec();
        args.extend([file.to_str().unwrap(), "shop", "--yes"]);
        shop.kiln.run(&args, "")
    };
    assert!(!load(&broken).0);
    std::fs::write(
        &broken,
        "DROP TABLE IF EXISTS x; CREATE TABLE x (id INT);\n",
    )
    .unwrap();
    let (ok, said) = load(&broken);
    assert!(ok && said.contains("may still lack"), "{said}");
    let list = shop.kiln.ok(&["db", "list", &shop.kiln.name]);
    assert!(
        list.contains(&format!(
            "What it held before: `kiln db rollback {} {before}`",
            shop.kiln.name
        )),
        "{list}"
    );
    assert!(shop.snapshots().contains(&before));

    // It may as well have been cut off before it was made again.
    shop.sql("DROP DATABASE shop");
    let list = shop.kiln.ok(&["db", "list", &shop.kiln.name]);
    assert!(
        list.contains(&before) && list.contains("perhaps a part"),
        "{list}"
    );
    shop.ok("rollback", &[&before]);
    assert_eq!(shop.whole("shop"), "second");
    let list = shop.kiln.ok(&["db", "list", &shop.kiln.name]);
    assert!(!list.contains("never finished"), "{list}");
}

/// The user can say that it is right, and the snapshots stay.
#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn a_part_that_is_taken_for_whole_keeps_its_snapshot_and_a_whole_servers_load_is_known_too() {
    let shop = Shop::new();
    let mut going = shop.kiln.started(&shop.db("rollback", &[&shop.first]));
    shop.until_half_loaded();
    going.kill().unwrap();
    going.wait().unwrap();
    let said = shop.ok("accept", &["shop"]);
    assert!(said.contains("taken for whole"), "{said}");
    assert!(shop.snapshots().iter().any(|s| s.ends_with("--kept.sql")));
    let list = shop.kiln.ok(&["db", "list", &shop.kiln.name]);
    assert!(!list.contains("never finished"), "{list}");
    assert!(!shop.kiln.run(&shop.db("accept", &["shop"]), "").0);
    shop.ok("rollback", &[&shop.first]);

    let all = shop.kiln.root().join("all.sql");
    let all = all.to_str().unwrap();
    shop.ok("dump", &["--output", all]);
    let mut going = shop.kiln.started(&shop.db("restore", &[all, "--yes"]));
    shop.until_begun(1);
    going.kill().unwrap();
    going.wait().unwrap();
    let list = shop.kiln.ok(&["db", "list", &shop.kiln.name]);
    assert!(list.contains("kiln db accept"), "{list}");
    let (ok, said) = shop.kiln.run(&shop.db("restore", &[all, "--yes"]), "");
    assert!(ok, "{said}");
    let list = shop.kiln.ok(&["db", "list", &shop.kiln.name]);
    assert!(!list.contains("never finished"), "{list}");
    assert_eq!(shop.whole("shop"), "first");
}

/// Half a dump under a snapshot's name would be loaded one day as if it were whole.
#[test]
#[ignore = "needs MySQL: see the top of this file"]
fn a_snapshot_that_was_cut_off_is_no_snapshot() {
    let shop = Shop::new();
    let all = shop.snapshots();
    let folder = shop
        .kiln
        .local()
        .join("services")
        .join(&shop.kiln.name)
        .join("snapshots");
    let bytes = || -> u64 {
        std::fs::read_dir(&folder)
            .unwrap()
            .filter_map(Result::ok)
            .filter_map(|e| Some(std::fs::metadata(e.path()).ok()?.len()))
            .sum()
    };
    let had = bytes();
    let mut going = shop.kiln.started(&shop.db("snapshot", &["shop"]));
    let deadline = Instant::now() + Duration::from_secs(300);
    while bytes() < had + 1_000_000 {
        assert!(Instant::now() < deadline, "it wrote nothing");
        std::thread::sleep(Duration::from_millis(2));
    }
    going.kill().unwrap();
    going.wait().unwrap();
    assert_eq!(shop.snapshots(), all);

    // An older Kiln left them under a snapshot's name: refused before anything is dropped.
    let whole = std::fs::read(folder.join(&shop.first)).unwrap();
    let half = "shop--20261225-100000.sql";
    std::fs::write(folder.join(half), &whole[..whole.len() / 2]).unwrap();
    let (ok, said) = shop.kiln.run(&shop.db("rollback", &[half]), "");
    assert!(!ok && said.contains("isn't whole"), "{said}");
    assert_eq!(shop.whole("shop"), "second");
}
