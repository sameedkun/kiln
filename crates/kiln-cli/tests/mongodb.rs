//! `kiln migrate databases` between real, throwaway `MongoDB` servers (ADR 0113), in a sandbox with
//! its own APPDATA and LOCALAPPDATA. It needs their programs, so these tests are ignored unless asked
//! for. The Scenario runs them on CI:
//!
//! ```powershell
//! $env:KILN_TEST_MONGODB = "$env:LOCALAPPDATA\Kiln\services\bin\mongodb\9.0.4"
//! cargo test -p kiln-cli --test mongodb -- --ignored
//! ```
//!
//! Kiln downloads MongoDB's own tools for the first copy. `KILN_TEST_MONGODB_TOOLS` names a folder that
//! has them already, unpacked. `KILN_TEST_MONGODB_SOURCE` names another version of the server to copy from.

#![cfg(windows)]

use std::io::{BufRead, BufReader, Lines, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use kiln_services::mongo_copy as tools;
use serde_json::{Value, json};

struct Mongo {
    child: Child,
    port: u16,
    login: String,
}

impl Mongo {
    fn serve(programs: &Path, data: &Path, more: &[&str]) -> Self {
        std::fs::create_dir_all(data).unwrap();
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        // Under its own name first: that is how `kiln migrate scan` knows another tool's.
        let mongod = ["mongod.exe", "kiln-mongod.exe"]
            .map(|name| programs.join("bin").join(name))
            .into_iter()
            .find(|p| p.is_file())
            .expect("KILN_TEST_MONGODB has no bin\\mongod.exe");
        let child = Command::new(mongod)
            .args(["--bind_ip=127.0.0.1", "--wiredTigerCacheSizeGB=0.25"])
            .arg(format!("--port={port}"))
            .arg(format!("--dbpath={}", data.display()))
            .args(more)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(
                Instant::now() < deadline,
                "the test's MongoDB never answered"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        Self {
            child,
            port,
            login: String::new(),
        }
    }

    /// Runs a script in Kiln's shell, with `shop` as `db`; what it prints.
    fn js(&self, script: &str) -> String {
        let shell = kilns().join(r"mongosh-2.14.1-win32-x64\bin\mongosh.exe");
        let home = std::env::temp_dir().join("kiln-test-mongosh");
        let output = Command::new(shell)
            .arg(format!(
                "mongodb://{}127.0.0.1:{}/shop?authSource=admin",
                self.login, self.port
            ))
            .args(["--quiet", "--norc", "--eval", script])
            .env("APPDATA", &home)
            .env("LOCALAPPDATA", &home)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        assert!(
            output.status.success(),
            "{script}:\n{text}\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        text.replace('\r', "").trim_end().to_owned()
    }
}

impl Drop for Mongo {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn kilns() -> PathBuf {
    let folder = std::env::var_os("KILN_TEST_MONGODB").expect("KILN_TEST_MONGODB isn't set");
    // Components joined again: `mklink` takes a forward slash for an option.
    Path::new(&folder).components().collect()
}

struct Desk {
    theirs: Mongo,
    ours: Mongo,
    links: Vec<PathBuf>,
    root: tempfile::TempDir,
}

impl Desk {
    /// A MongoDB with a login that `kiln` has attached as `theirs`, and one it takes for its own
    /// service `mongodb-9`.
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let source = std::env::var_os("KILN_TEST_MONGODB_SOURCE").map_or_else(kilns, PathBuf::from);
        // Its first user is made while it asks for none.
        let data = root.path().join("theirs");
        let mut theirs = Mongo::serve(&source, &data, &[]);
        theirs.js("db.getSiblingDB('admin').createUser({ user: 'root', pwd: 'p@ss:/w', roles: ['root'] }); try { db.getSiblingDB('admin').shutdownServer({ force: true }) } catch {}");
        theirs.child.wait().unwrap();
        let mut theirs = Mongo::serve(&source, &data, &["--auth"]);
        theirs.login = "root:p%40ss%3A%2Fw@".into();

        let services = root.path().join(r"Local\Kiln\services");
        let ours = Mongo::serve(&kilns(), &services.join(r"mongodb-9\data"), &[]);
        let mut links = vec![(services.join(r"bin\mongodb\test"), kilns())];
        if let Some(tools) = std::env::var_os("KILN_TEST_MONGODB_TOOLS") {
            let name = "mongodb-database-tools-windows-x86_64-100.20.1";
            let tools = Path::new(&tools).components().collect();
            links.push((services.join(r"bin\mongodb-tools").join(name), tools));
        }
        for (link, to) in &links {
            std::fs::create_dir_all(link.parent().unwrap()).unwrap();
            let made = Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(link)
                .arg(to)
                .output()
                .unwrap();
            assert!(made.status.success());
        }
        let (mut store, _) =
            kiln_state::StateStore::open_dir(&root.path().join(r"Roaming\Kiln")).unwrap();
        store
            .put_service(&kiln_state::ServiceRecord {
                name: "mongodb-9".to_owned(),
                kind: "mongodb".to_owned(),
                version: "test".to_owned(),
                ports: [("mongodb".to_owned(), ours.port)].into(),
                enabled: true,
                project: None,
                data_root: None,
            })
            .unwrap();
        drop(store);
        let desk = Self {
            theirs,
            ours,
            links: links.into_iter().map(|(link, _)| link).collect(),
            root,
        };
        let (ok, out) = desk.attach("wrong");
        assert!(!ok && out.contains("Authentication failed"), "{out}");
        let (ok, out) = desk.attach("p@ss:/w");
        assert!(ok, "{out}");
        desk
    }

    fn attach(&self, password: &str) -> (bool, String) {
        let port = self.theirs.port.to_string();
        self.kiln(&[
            "service",
            "attach",
            "mongodb",
            "--port",
            &port,
            "--name",
            "theirs",
            "--user",
            "root",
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
        self.kiln(&[&["migrate", "databases", "theirs", "mongodb-9"], args].concat())
    }

    fn migrations(&self) -> PathBuf {
        self.root.path().join(r"Local\Kiln\migrations")
    }

    /// Looks through every file under `folder` but the servers' own.
    fn no_password_in(&self, folder: &Path) {
        let mut folders = vec![folder.to_path_buf()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder)
                .into_iter()
                .flatten()
                .map(Result::unwrap)
            {
                let path = entry.path();
                let kind = entry.file_type().unwrap();
                if kind.is_dir() && !self.links.contains(&path) && !path.ends_with("data") {
                    folders.push(path);
                } else if kind.is_file() && entry.metadata().unwrap().len() < 10_000_000 {
                    let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
                    let named = path.display();
                    assert!(
                        !text.contains("p%40ss") && !text.contains("p@ss"),
                        "{named}"
                    );
                }
            }
        }
    }

    fn left(&self) -> Vec<String> {
        std::fs::read_dir(self.migrations())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        // The links themselves, never what they lead to.
        for link in &self.links {
            let _ = std::fs::remove_dir(link);
        }
    }
}

/// What a developer's database can hold that a careless copy gets wrong.
const AWKWARD: &str = "
db.users.insertMany([
  { _id: 1, whole: Int32(5), long: Long(5), double: Double(5), money: Decimal128('0.10'), text: '日本 🔥 é', raw: new Binary(Buffer.from([0, 255, 10, 13])), nothing: null, at: new Date(0), like: /a/i, nested: { b: 1, a: [1, { x: 2 }] }, nan: NaN },
  { _id: 'x', id: UUID('00112233-4455-6677-8899-aabbccddeeff') },
  { _id: ObjectId('507f1f77bcf86cd799439011'), name: 'plain' },
]);
db.users.createIndex({ name: 1 }, { unique: true, sparse: true });
db.users.createIndex({ text: 'text' });
db.createCollection('log', { capped: true, size: 4096, max: 3 });
for (let i = 0; i < 5; i++) db.log.insertOne({ i });
db.createCollection('strict', { validator: { $jsonSchema: { required: ['a'] } }, collation: { locale: 'de' } });
db.strict.insertOne({ a: 1 });
db.createCollection('empty');
db.createView('named', 'users', [{ $match: { name: { $exists: true } } }]);
db.createCollection('heat', { timeseries: { timeField: 't', metaField: 'm' } });
db.heat.insertMany([{ t: new Date(1e12), m: 'a', v: 1 }, { t: new Date(1e12 + 6e4), m: 'a', v: 2 }]);
db.getCollection('a/b c.bson').insertOne({ odd: true });
db.getSiblingDB('my-blog').posts.insertOne({ _id: 1 });
";

const READ: &str = "print(EJSON.stringify([db.users.find().sort({ _id: 1 }).toArray(), db.users.getIndexes().map((i) => i.name).sort(), db.log.find().toArray().length, db.log.isCapped(), db.named.countDocuments(), db.heat.find().sort({ t: 1 }).toArray().map((d) => d.v), db.getCollectionInfos({ name: 'strict' })[0].options, db.getCollection('a/b c.bson').countDocuments()], { relaxed: false }))";

#[test]
#[ignore = "needs MongoDB: see the top of this file"]
fn mongodb_databases_are_copied_compared_and_never_put_over_others() {
    let desk = Desk::new();
    desk.theirs.js(AWKWARD);
    let before = desk.theirs.js(READ);

    let (_, scan) = desk.kiln(&["migrate", "scan"]);
    let found = format!("MongoDB on port {}", desk.theirs.port);
    assert!(
        scan.contains(&found) && scan.contains("attached as theirs"),
        "{scan}"
    );
    let (_, listed) = desk.kiln(&["db", "list", "theirs"]);
    assert!(
        listed.contains("shop") && !listed.contains("admin"),
        "{listed}"
    );

    // The plan changes nothing, and downloads nothing.
    let (_, out) = desk.migrate(&["--json"]);
    let last: Value = serde_json::from_str(out.lines().last().unwrap()).unwrap();
    assert_eq!(last["needs_confirmation"], true, "{out}");
    let plan = last["data"]["databases"].as_array().unwrap();
    let notes = last["data"]["notes"].to_string();
    assert!(
        notes.contains("stop what writes to theirs first"),
        "{notes}"
    );
    let shop = plan.iter().find(|d| d["database"] == "shop").unwrap();
    assert_eq!(
        (&shop["collections"], &shop["state"]),
        (&json!(7), &json!("ready")),
        "{shop}"
    );
    assert!(!desk.kiln(&["db", "list", "mongodb-9"]).1.contains("shop"));

    let (ok, out) = desk.migrate(&["--yes"]);
    assert!(ok, "{out}");
    assert!(
        out.contains("shop: copied and verified: 7 collection(s), 9 document(s)"),
        "{out}"
    );
    assert!(
        out.contains("my-blog: copied and verified: 1 collection(s), 1 document(s)"),
        "{out}"
    );
    assert_eq!(
        out.matches("can't tell whether something wrote to theirs")
            .count(),
        2,
        "{out}"
    );
    assert_eq!(desk.ours.js(READ), before);
    assert_eq!(desk.theirs.js(READ), before, "the source is as it was");

    // Again: what is there now is the user's, under other capitals too.
    desk.ours.js("db.users.deleteMany({})");
    for name in ["shop", "SHOP"] {
        let (ok, out) = desk.migrate(&["shop", "--as", name, "--yes"]);
        assert!(!ok && out.contains("won't replace"), "{out}");
    }
    assert_eq!(desk.ours.js("print(db.users.countDocuments())"), "0");
    let (ok, out) = desk.migrate(&["shop", "--as", "shop2", "--yes"]);
    assert!(ok && out.contains("copied and verified"), "{out}");
    let (ok, out) = desk.migrate(&["shop", "--as", "a$b", "--yes"]);
    assert!(!ok && out.contains("with a $"), "{out}");
    assert_eq!(desk.left(), [] as [String; 0], "nothing left behind");

    // The password went to no file that stays.
    desk.no_password_in(&desk.root.path().join("Local"));
    desk.no_password_in(&kilns().join("shell-home"));
}

#[test]
#[ignore = "needs MongoDB: see the top of this file"]
fn a_copy_that_fails_or_was_cut_off_leaves_nothing_in_the_way() {
    let desk = Desk::new();
    desk.theirs.js("db.users.insertOne({ _id: 1 }); db.getSiblingDB('twice').users.insertOne({}); db.getSiblingDB('twice').Users.insertOne({}); db.getSiblingDB('blog').posts.insertOne({ _id: 1 });");
    // One can't be written on Windows; the good ones are copied all the same.
    let (ok, out) = desk.migrate(&["--yes"]);
    assert!(ok, "{out}");
    assert!(out.contains("differ only in capitals"), "{out}");
    assert!(out.contains("blog: copied and verified"), "{out}");
    let there = desk.kiln(&["db", "list", "mongodb-9"]).1;
    assert!(
        there.contains("shop") && !there.contains("twice"),
        "{there}"
    );

    // A copy whose kiln was killed half way, and somebody used it since: theirs, not Kiln's.
    let note = desk.migrations().join("mongodb-9--shop.unfinished");
    std::fs::write(&note, "").unwrap();
    desk.ours.js("db.half.insertOne({ mine: 'kept' })");
    let (ok, out) = desk.migrate(&["shop", "--yes"]);
    assert!(!ok && out.contains("something else may use it"), "{out}");
    assert_eq!(
        desk.ours
            .js("print(db.half.countDocuments(), db.users.countDocuments())"),
        "1 1"
    );
    // Only a part of the original in it: made anew.
    desk.ours
        .js("db.half.drop(); db.users.drop(); db.createCollection('users')");
    let (_, listed) = desk.kiln(&["--json", "db", "list", "mongodb-9"]);
    assert_eq!(
        listed.matches(r#""unfinished":true"#).count(),
        1,
        "{listed}"
    );
    let running = std::fs::File::options().write(true).open(&note).unwrap();
    running.try_lock().unwrap();
    let (ok, out) = desk.migrate(&["shop", "--yes"]);
    assert!(!ok && out.contains("is running"), "{out}");
    drop(running);
    let (ok, out) = desk.migrate(&["shop", "--yes"]);
    assert!(ok && out.contains("shop: copied and verified"), "{out}");
    assert_eq!(desk.ours.js("print(db.users.countDocuments())"), "1");
    assert_eq!(desk.left(), [] as [String; 0]);
}

/// What an app writes between the look at a copy that broke off and its drop isn't dropped with it.
#[test]
#[ignore = "needs MongoDB: see the top of this file"]
fn a_database_is_only_dropped_as_it_was_looked_at() {
    let desk = Desk::new();
    let services = desk.root.path().join(r"Local\Kiln\services");
    let dirs = kiln_services::InstanceDirs::new(&services, "mongodb", "test", "mongodb-9");
    let address = tools::address(desk.ours.port, None);
    let ask = |launch: kiln_services::Launch| {
        let out = Command::new(&launch.program)
            .args(&launch.args)
            .envs(&launch.env)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    desk.ours.js("const app = db.getSiblingDB('app'); app.users.insertOne({}); app.createView('v', 'users', []); app.createCollection('heat', { timeseries: { timeField: 't' } });");
    let held = || tools::read_held(&ask(tools::held(&dirs, &address, "app"))).unwrap();
    let drop_it = |held: &str| {
        let launch = tools::drop_database(&dirs, &address, "app", held).unwrap();
        tools::dropped(&ask(launch))
    };
    for write in [
        "users.insertOne({})",
        "createCollection('more')",
        "heat.insertOne({ t: new Date() })",
    ] {
        let before = held();
        desk.ours.js(&format!("db.getSiblingDB('app').{write}"));
        assert_eq!(drop_it(&before), Ok(false), "{write}");
    }
    let count = "print(db.getSiblingDB('app').users.countDocuments())";
    assert_eq!(desk.ours.js(count), "2");
    assert_eq!(drop_it(&held()), Ok(true));
    assert_eq!(desk.ours.js(count), "0");
}

/// Some 150 MB, made by the server itself, so that loading them takes a while.
const BIG: &str = "db.seed.insertOne({ text: 'x'.repeat(1e6) });
db.seed.aggregate([{ $project: { text: 1, i: { $range: [0, 150] } } }, { $unwind: '$i' }, { $project: { _id: '$i', text: 1 } }, { $out: 'big' }]);
db.seed.drop();";

impl Desk {
    /// Starts copying everything as the app does, and gives back what it said once it is `at` a state,
    /// told as a word of its lines.
    fn copy_until(&self, at: &str) -> (Child, Lines<BufReader<ChildStdout>>) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_kiln"))
            .args([
                "--json",
                "--confirmed",
                "migrate",
                "databases",
                "theirs",
                "mongodb-9",
            ])
            .env("APPDATA", self.root.path().join("Roaming"))
            .env("LOCALAPPDATA", self.root.path().join("Local"))
            .env("KILN_STOP_ON_STDIN", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let state = format!(r#""state":"{at}""#);
        let line = lines.find(|l| l.as_ref().unwrap().contains(&state));
        assert!(line.is_some(), "it never was {at}");
        (child, lines)
    }
}

/// Stopped from the app while it loads: what was made of it is taken away, and the rest waits. What
/// an app wrote into it meanwhile isn't Kiln's to take away.
#[test]
#[ignore = "needs MongoDB: see the top of this file"]
fn a_copy_that_is_stopped_while_it_loads_is_taken_away_but_never_what_an_app_wrote() {
    let desk = Desk::new();
    desk.theirs.js(BIG);
    desk.theirs.js("db.getSiblingDB('zoo').a.insertOne({})");
    for writes in [false, true] {
        // An app that writes as soon as there is something to write to.
        let app = "while (!db.getMongo().getDBNames().includes('shop')) sleep(2); db.orders.insertOne({ mine: 1 })";
        std::thread::scope(|scope| {
            let app = writes.then(|| scope.spawn(|| desk.ours.js(app)));
            if writes {
                // Its shell takes a moment to start.
                std::thread::sleep(Duration::from_secs(2));
            }
            let (mut child, lines) = desk.copy_until("loading");
            if let Some(app) = app {
                app.join().unwrap();
            }
            child.stdin.take().unwrap().write_all(b"\n").unwrap();
            let said: Vec<String> = lines.map(Result::unwrap).collect();
            let said = said.join("\n");
            assert!(!child.wait().unwrap().success());
            assert!(said.contains(r#""state":"failed""#), "{said}");
            assert!(said.contains(r#""state":"skipped""#), "{said}");
            let words = if writes {
                "Something else wrote into shop"
            } else {
                "Nothing of it was kept"
            };
            assert!(said.contains(words), "{said}");
        });
        let there = desk.kiln(&["db", "list", "mongodb-9"]).1;
        assert_eq!(there.contains("shop"), writes, "{there}");
        assert!(!there.contains("zoo"), "{there}");
        let left: &[&str] = if writes {
            &["mongodb-9--shop.unfinished"]
        } else {
            &[]
        };
        assert_eq!(desk.left(), left);
    }
    assert_eq!(
        desk.ours.js("print(db.orders.countDocuments({ mine: 1 }))"),
        "1"
    );
}

/// Ended from outside while it loads, as Ctrl+C does: no password stays anywhere, the tool ends with
/// it, and the next copy clears up.
#[test]
#[ignore = "needs MongoDB: see the top of this file"]
fn a_copy_that_is_ended_leaves_no_password_and_no_tool_behind() {
    let desk = Desk::new();
    desk.theirs.js(BIG);
    let (mut child, _lines) = desk.copy_until("loading");
    child.kill().unwrap();
    child.wait().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let count = || desk.ours.js("print(db.big.countDocuments())");
    let then = count();
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(count(), then, "mongorestore went on by itself");
    desk.no_password_in(&desk.migrations());
    assert!(desk.left().iter().any(|f| f.contains(".part")));

    let (ok, out) = desk.migrate(&["shop", "--yes"]);
    assert!(
        ok && out.contains("shop: copied and verified: 1 collection(s), 150 document(s)"),
        "{out}"
    );
    assert_eq!(desk.left(), [] as [String; 0]);
}

/// MongoDB's own databases are never a place for a copy: taking a failed one away would take them.
#[test]
#[ignore = "needs MongoDB: see the top of this file"]
fn mongodbs_own_databases_are_never_touched_and_nothing_is_taken_for_kilns() {
    let mut desk = Desk::new();
    // Older than the rule of its collection, which is no reason not to copy it.
    desk.theirs.js("db.users.insertOne({ _id: 1 }); db.runCommand({ collMod: 'users', validator: { name: { $exists: true } } })");
    let own = "print(['admin', 'config', 'local'].map((d) => db.getSiblingDB(d).getCollectionNames().sort().join()).join(';'))";
    let before = desk.ours.js(own);
    for name in ["admin", "config", "local", "Local"] {
        let (ok, out) = desk.migrate(&["shop", "--as", name, "--yes"]);
        assert!(!ok && out.contains("MongoDB's own databases"), "{out}");
    }
    assert_eq!(desk.ours.js(own), before);
    let (ok, out) = desk.migrate(&["--yes"]);
    assert!(ok && out.contains("shop: copied and verified"), "{out}");

    // The destination goes away before anything is made: no note that would call the next database
    // of that name a copy of Kiln's.
    desk.theirs
        .js(BIG.replace("db.", "db.getSiblingDB('large').").as_str());
    let (mut child, lines) = desk.copy_until("reading");
    desk.ours.child.kill().unwrap();
    assert_eq!(
        lines
            .map(Result::unwrap)
            .filter(|l| l.contains(r#""state":"loading""#))
            .count(),
        0
    );
    child.wait().unwrap();
    assert_eq!(desk.left(), [] as [String; 0]);
}
