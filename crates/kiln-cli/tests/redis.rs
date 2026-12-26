//! `kiln migrate databases` between real, throwaway Redis servers (ADR 0113), in a sandbox with its
//! own APPDATA and LOCALAPPDATA. It needs Redis's programs, so these tests are ignored unless asked
//! for. The Scenario runs them on CI:
//!
//! ```powershell
//! $env:KILN_TEST_REDIS = "$env:LOCALAPPDATA\Kiln\services\bin\redis\8.10.3"
//! cargo test -p kiln-cli --test redis -- --ignored
//! ```
//!
//! `KILN_TEST_REDIS_SOURCE` names another tool's programs to run the source with, on a data folder
//! of the test's own: `%LOCALAPPDATA%\com.tinyapp.DBngin\Binaries\redis\7.4.0`.

#![cfg(windows)]

#[path = "../../kiln-services/tests/redis/mod.rs"]
mod redis;

use std::process::{Command, Stdio};

use kiln_services::resp::Reply;
use redis::{Redis, programs};
use serde_json::{Value, json};

struct Desk {
    root: tempfile::TempDir,
    theirs: Redis,
    ours: Redis,
}

impl Desk {
    /// A Redis that `kiln` has attached as `theirs`, with a password if it isn't empty, and one it
    /// takes for its own service `redis-8.10`, run with the programs `ours` names.
    fn new(password: &str, ours: &str) -> Self {
        let root = tempfile::tempdir().unwrap();
        let source = programs("KILN_TEST_REDIS_SOURCE", Some("KILN_TEST_REDIS"));
        let kilns = programs(ours, Some("KILN_TEST_REDIS"));
        let desk = Self {
            theirs: Redis::serve(&source, &root.path().join("theirs"), password),
            ours: Redis::serve(&kilns, &root.path().join("ours"), ""),
            root,
        };
        // Kiln only takes a server for its own that runs from its folder: a junction to it.
        std::fs::create_dir_all(desk.kilns_bin().parent().unwrap()).unwrap();
        let made = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(desk.kilns_bin())
            .arg(kilns.components().collect::<std::path::PathBuf>())
            .output()
            .unwrap();
        assert!(made.status.success());
        let state = desk.root.path().join("Roaming").join("Kiln");
        let (mut store, _) = kiln_state::StateStore::open_dir(&state).unwrap();
        store
            .put_service(&kiln_state::ServiceRecord {
                name: "redis-8.10".to_owned(),
                kind: "redis".to_owned(),
                version: "test".to_owned(),
                ports: [("redis".to_owned(), desk.ours.port)].into(),
                enabled: true,
                project: None,
                data_root: None,
            })
            .unwrap();
        drop(store);
        let (ok, out) = desk.attach(password);
        assert!(ok, "{out}");
        desk
    }

    fn kilns_bin(&self) -> std::path::PathBuf {
        let local = self.root.path().join("Local").join("Kiln");
        local.join(r"services\bin\redis\test")
    }

    fn attach(&self, password: &str) -> (bool, String) {
        let port = self.theirs.port.to_string();
        self.kiln(&[
            "service",
            "attach",
            "redis",
            "--port",
            &port,
            "--name",
            "theirs",
            "--password",
            password,
        ])
    }

    fn kiln(&self, args: &[&str]) -> (bool, String) {
        let output = Command::new(env!("CARGO_BIN_EXE_kiln"))
            .args(args)
            .env("APPDATA", self.root.path().join("Roaming"))
            .env("LOCALAPPDATA", self.root.path().join("Local"))
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        (output.status.success(), text)
    }

    fn migrate(&self, args: &[&str]) -> (bool, String) {
        self.kiln(&[&["migrate", "databases", "theirs", "redis-8.10"], args].concat())
    }

    fn size(server: &Redis, number: u32) -> Reply {
        server.run(number, "DBSIZE").remove(0)
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        // The junction itself, never what it leads to.
        let _ = std::fs::remove_dir(self.kilns_bin());
    }
}

/// Everything Kiln says it can compare, and what goes wrong with a careless copy.
const AWKWARD: &str = "SET plain hello
    SET counter 42
    RPUSH queues:default job1 job2 job1
    SADD tags b a c
    SADD ids 3 1 2
    HSET user:1 name café plan pro
    ZADD board 0.1 a 1e300 b -inf c
    XADD events 5-1 kind paid
    XADD events 5-2 kind sent
    XGROUP CREATE events mail 0
    XREADGROUP GROUP mail worker COUNT 1 STREAMS events >
    PFADD visitors a b c
    SETBIT flags 100 1
    SET session x EX 5000";

fn read_all(server: &Redis) -> Vec<Reply> {
    server.run(
        0,
        "GET plain
        GET counter
        LRANGE queues:default 0 -1
        SORT tags ALPHA
        SORT ids
        HGET user:1 name
        HGET user:1 plan
        ZRANGE board 0 -1
        XRANGE events - +
        XPENDING events mail
        PFCOUNT visitors
        GETBIT flags 100
        GET session
        GET raw",
    )
}

#[test]
#[ignore = "needs Redis: see the top of this file"]
fn redis_databases_are_copied_compared_and_never_mixed_with_others() {
    let desk = Desk::new("s3cret pass", "KILN_TEST_REDIS");
    let raw: &[u8] = b"\x00\n\r\xff$5\r\n\"\\";
    desk.theirs.open().ask(&[b"SET", b"raw", raw]).unwrap();
    desk.theirs.run(0, AWKWARD);
    desk.theirs.run(
        1,
        "SET cache:a 1 EX 9000\nHSET part f 1 g 2\nHEXPIRE part 9000 FIELDS 1 f",
    );
    let before = read_all(&desk.theirs);

    // Found without its password, whose lack it says nothing of; listed by its number.
    let (_, scan) = desk.kiln(&["migrate", "scan"]);
    let found = format!("Redis on port {}", desk.theirs.port);
    assert!(
        scan.contains(&found) && scan.contains("attached as theirs"),
        "{scan}"
    );
    let (_, listed) = desk.kiln(&["db", "list", "theirs"]);
    assert!(
        listed.contains("database 0  12 key(s)") && listed.contains("database 1  2 key(s)"),
        "{listed}"
    );
    desk.kiln(&["service", "detach", "theirs"]);
    let (ok, out) = desk.attach("wrong");
    assert!(!ok && out.contains("WRONGPASS"), "{out}");
    assert!(desk.attach("s3cret pass").0);

    // The plan changes nothing.
    let (_, out) = desk.migrate(&["--json"]);
    let last: Value = serde_json::from_str(out.lines().last().unwrap()).unwrap();
    assert_eq!(last["needs_confirmation"], true, "{out}");
    let plan = &last["data"]["databases"];
    assert_eq!(
        (&plan[0]["database"], &plan[0]["keys"], &plan[0]["state"]),
        (&json!("0"), &json!(12), &json!("ready"))
    );
    assert!(plan[0]["bytes"].as_u64().unwrap() > 500, "{plan}");
    assert_eq!(Desk::size(&desk.ours, 0), Reply::Number(0));

    let (ok, out) = desk.migrate(&["--yes"]);
    assert!(ok, "{out}");
    assert!(
        out.contains("database 0: copied and verified: 12 key(s)"),
        "{out}"
    );
    assert!(
        out.contains("database 1: copied and verified: 2 key(s)"),
        "{out}"
    );
    assert_eq!(read_all(&desk.ours), before);
    assert_eq!(read_all(&desk.theirs), before, "the source is as it was");
    let Reply::Number(left) = desk.ours.run(0, "TTL session")[0] else {
        panic!()
    };
    assert!((4_900..=5_000).contains(&left), "{left}");
    assert_eq!(desk.ours.run(0, "TTL plain")[0], Reply::Number(-1));
    let fields = "HPEXPIRETIME part FIELDS 2 f g";
    assert_eq!(desk.ours.run(1, fields), desk.theirs.run(1, fields));

    // Again: what is there now is somebody's.
    desk.ours.run(0, "SET plain mine");
    let (ok, out) = desk.migrate(&["0", "--yes"]);
    assert!(!ok && out.contains("won't mix with others"), "{out}");
    assert_eq!(
        desk.ours.run(0, "GET plain")[0],
        Reply::Bytes(b"mine".to_vec())
    );
    let (ok, out) = desk.migrate(&["0", "--as", "0=7", "--yes"]);
    assert!(
        ok && out.contains("copied and verified: 12 key(s)"),
        "{out}"
    );
    assert_eq!(Desk::size(&desk.ours, 7), Reply::Number(12));
    for (args, why) in [
        (["0", "--as", "99"], "has no database 99"),
        (["0", "--as", "shop"], "isn't one of Redis's databases"),
        (["3", "--as", "4"], "has nothing in its database 3"),
    ] {
        let (ok, out) = desk.migrate(&[&args[..], &["--yes"]].concat());
        assert!(!ok && out.contains(why), "{out}");
    }
    let left: Vec<_> = std::fs::read_dir(desk.root.path().join(r"Local\Kiln\migrations"))
        .unwrap()
        .collect();
    assert!(left.is_empty(), "nothing left behind: {left:?}");
}

#[test]
#[ignore = "needs Redis: see the top of this file"]
fn a_copy_that_was_cut_off_is_gone_on_with_unless_something_else_uses_it() {
    let desk = Desk::new("", "KILN_TEST_REDIS");
    desk.theirs
        .run(0, "SET a 1\nSET b 2\nSET c 3 EX 5000\nSET d 4");
    // As a kiln that was killed left it: its note, and some of the keys.
    let note = desk
        .root
        .path()
        .join(r"Local\Kiln\migrations\redis-8.10--0.unfinished");
    std::fs::create_dir_all(note.parent().unwrap()).unwrap();
    std::fs::write(&note, "").unwrap();
    desk.ours.run(0, "SET a 1\nSET c 3 EX 4990\nSET own x");

    let (ok, out) = desk.migrate(&["--yes"]);
    assert!(
        !ok && out.contains("1 key(s) are there now that the original hasn't"),
        "{out}"
    );
    assert_eq!(Desk::size(&desk.ours, 0), Reply::Number(3));
    desk.ours.run(0, "DEL own\nSET b changed");
    // The same names with other values are an app's too: nothing is added to them.
    let (ok, out) = desk.migrate(&["--yes"]);
    assert!(!ok && out.contains("or has with another value"), "{out}");
    assert_eq!(Desk::size(&desk.ours, 0), Reply::Number(3));
    assert_eq!(
        desk.ours.run(0, "GET b")[0],
        Reply::Bytes(b"changed".to_vec())
    );

    desk.ours.run(0, "DEL b");
    // The app is told that it is Kiln's to go on with; while another `kiln` does, this one doesn't.
    let (_, listed) = desk.kiln(&["--json", "db", "list", "redis-8.10"]);
    assert!(listed.contains(r#""unfinished":true"#), "{listed}");
    let running = std::fs::File::options().write(true).open(&note).unwrap();
    running.try_lock().unwrap();
    let (ok, out) = desk.migrate(&["--yes"]);
    assert!(!ok && out.contains("is running"), "{out}");
    drop(running);
    let (ok, out) = desk.migrate(&["--yes"]);
    assert!(ok && out.contains("goes on with Kiln's own copy"), "{out}");
    assert_eq!(Desk::size(&desk.ours, 0), Reply::Number(4));
    assert!(!note.exists());

    // A source that is away when its turn comes makes nothing, and leaves no note behind: the next
    // keys there are somebody's own.
    let desk = Desk::new("", "KILN_TEST_REDIS");
    desk.theirs.run(0, "SET a 1");
    let mut desk = desk;
    desk.theirs.kill();
    let (ok, out) = desk.migrate(&["--yes"]);
    assert!(!ok, "{out}");
    let notes = desk.root.path().join(r"Local\Kiln\migrations");
    assert_eq!(std::fs::read_dir(notes).map_or(0, Iterator::count), 0);
}

#[test]
#[ignore = "needs Redis: see the top of this file"]
fn what_cant_be_compared_or_read_is_refused_before_a_key_is_made() {
    // The other way round: from Kiln's to a server that is older, where one was named.
    let desk = Desk::new("", "KILN_TEST_REDIS_SOURCE");
    desk.ours.run(0, "SET a 1");
    let newer = Redis::serve(
        &programs("KILN_TEST_REDIS", None),
        &desk.root.path().join("newer"),
        "",
    );
    newer.run(0, "SET a 1");
    newer.run(1, "SET a 1\nVADD points VALUES 3 1 2 3 e");
    let port = newer.port.to_string();
    let (ok, out) = desk.kiln(&[
        "service", "attach", "redis", "--port", &port, "--name", "newer",
    ]);
    assert!(ok, "{out}");
    let (ok, out) = desk.kiln(&["migrate", "databases", "newer", "redis-8.10", "1", "--yes"]);
    assert!(
        !ok && out.contains("1 key(s) of the kind vectorset, which Kiln can't compare"),
        "{out}"
    );
    assert_eq!(Desk::size(&desk.ours, 1), Reply::Number(0));
    if std::env::var_os("KILN_TEST_REDIS_SOURCE").is_some() {
        let (ok, out) = desk.kiln(&[
            "migrate",
            "databases",
            "newer",
            "redis-8.10",
            "0",
            "--as",
            "2",
            "--yes",
        ]);
        assert!(
            !ok && out.contains("doesn't read what this server writes"),
            "{out}"
        );
        // Asking made no key.
        assert_eq!(Desk::size(&desk.ours, 2), Reply::Number(0));
    }
    // Only Redis goes into Redis, and nothing into a server Kiln doesn't run.
    let (ok, out) = desk.kiln(&["migrate", "databases", "redis-8.10", "newer", "--yes"]);
    assert!(!ok && out.contains("isn't run by Kiln"), "{out}");
}

/// Another server took the port of the one that was attached: both names lead to one now.
#[test]
#[ignore = "needs Redis: see the top of this file"]
fn two_names_of_one_server_are_never_copied_into_each_other() {
    let desk = Desk::new("", "KILN_TEST_REDIS");
    desk.theirs.run(0, "SET a 1");
    let state = desk.root.path().join("Roaming").join("Kiln");
    let (mut store, _) = kiln_state::StateStore::open_dir(&state).unwrap();
    let mut ours = store.service("redis-8.10").unwrap().unwrap();
    ours.ports = [("redis".to_owned(), desk.theirs.port)].into();
    store.put_service(&ours).unwrap();
    drop(store);
    let (ok, out) = desk.migrate(&["0", "--as", "5", "--yes"]);
    assert!(!ok, "{out}");
    assert!(
        out.contains("the same server") || out.contains("so Kiln leaves it alone"),
        "{out}"
    );
    assert_eq!(Desk::size(&desk.theirs, 5), Reply::Number(0));
}
