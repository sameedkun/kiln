//! Databases copied out of real containers into Kiln, as with Docker Desktop on Windows: found by
//! `kiln migrate scan`, attached with the login the container was started with, copied through the
//! published port, compared. GitHub's Linux machines have Docker; run there by
//! `tests/ci/containers.sh`:
//!
//! ```sh
//! cargo test -p kiln-cli --test containers -- --ignored
//! ```
//!
//! `MySQL` and `MariaDB` go into servers Kiln itself downloads and runs. It has no `PostgreSQL` for
//! Linux: there the machine's own one stands in for Kiln's, its programs and a server of it. Nor has it
//! a Redis or a `MongoDB`: a second container stands in for those, behind a [`Door`], and `MongoDB`'s
//! programs come out of its image.

#![cfg(target_os = "linux")]

mod postgres;

use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use postgres::Postgres;

/// Public ones, asked in turn: each gives a machine only so much. The last part of a name,
/// which Kiln goes by, is the same in all.
const REGISTRIES: [&str; 3] = [
    "public.ecr.aws/docker/library",
    "mirror.gcr.io/library",
    "docker.io/library",
];
const PASSWORD: &str = "s3cret pass+word!";

fn output(command: &mut Command) -> (bool, String) {
    let out = command.stdin(Stdio::null()).output().unwrap();
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text)
}

fn docker(args: &[&str]) -> String {
    let (ok, text) = output(Command::new("docker").args(args));
    assert!(ok, "docker {args:?}:\n{text}");
    text
}

/// A container, gone again at the end.
struct Container {
    name: String,
    port: u16,
}

impl Container {
    /// `image` with `env`, its port `inside` on a free one of 127.0.0.1.
    fn start(name: &str, image: &str, env: &str, inside: u16) -> Self {
        Self::start_with(name, image, Some(env), inside, &[])
    }

    /// The same with a command of its own.
    fn start_with(
        name: &str,
        image: &str,
        env: Option<&str>,
        inside: u16,
        command: &[&str],
    ) -> Self {
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let name = format!("kiln-test-{name}");
        // A registry that is away, or has given this runner its share, isn't Kiln's failure.
        let mut said = String::new();
        let image = (1..=6)
            .zip(REGISTRIES.iter().cycle())
            .find_map(|(tries, registry)| {
                let image = format!("{registry}/{image}");
                let (ok, text) = output(Command::new("docker").args(["pull", "-q", &image]));
                if !ok {
                    said += &text;
                    std::thread::sleep(Duration::from_secs(tries * 3));
                }
                ok.then_some(image)
            })
            .unwrap_or_else(|| panic!("{said}"));
        let publish = format!("127.0.0.1:{port}:{inside}");
        let mut run = vec!["run", "-d", "--name", &name, "-p", &publish];
        if let Some(env) = env {
            run.extend(["-e", env]);
            // MongoDB's image makes a user only when it is given both.
            if env.starts_with("MONGO_") {
                run.extend(["-e", "MONGO_INITDB_ROOT_USERNAME=root"]);
            }
        }
        run.push(&image);
        run.extend(command);
        docker(&run);
        Self { name, port }
    }

    /// Runs `command` in it with `input`, trying again until its server takes it.
    fn fill(&self, command: &[&str], input: &str) {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            let (ok, text) = self.try_in(command, input);
            if ok {
                return;
            }
            if Instant::now() > deadline || text.contains("is not running") {
                let (_, log) = output(Command::new("docker").args(["logs", &self.name]));
                panic!("{}: {text}\n{log}", self.name);
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    }

    fn ask(&self, command: &[&str], input: &str) -> String {
        let (ok, text) = self.try_in(command, input);
        assert!(ok, "{}: {text}", self.name);
        text
    }

    fn try_in(&self, command: &[&str], input: &str) -> (bool, String) {
        let mut child = Command::new("docker")
            .args(["exec", "-i", &self.name])
            .args(command)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // One that can't log in ends without reading.
        let _ = std::io::Write::write_all(&mut child.stdin.take().unwrap(), input.as_bytes());
        let out = child.wait_with_output().unwrap();
        let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&out.stderr));
        (out.status.success(), text)
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        let _ = output(Command::new("docker").args(["rm", "-f", "-v", &self.name]));
    }
}

/// `kiln` with folders of its own.
struct Kiln {
    dir: tempfile::TempDir,
}

impl Kiln {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn run(&self, args: &[&str]) -> (bool, String) {
        let root = self.dir.path();
        output(
            Command::new(env!("CARGO_BIN_EXE_kiln"))
                .args(args)
                .env("HOME", root)
                .env("XDG_STATE_HOME", root.join("state"))
                .env("XDG_DATA_HOME", root.join("data"))
                .env("XDG_CONFIG_HOME", root.join("config")),
        )
    }

    fn ok(&self, args: &[&str]) -> String {
        let (ok, text) = self.run(args);
        assert!(ok, "kiln {args:?}:\n{text}");
        text
    }

    /// Finds the container among the servers, by its name, and attaches it as `theirs`.
    fn attach(&self, kind: &str, from: &Container) {
        let scan = self.ok(&["migrate", "scan"]);
        let line = format!(
            "on port {}: the container {:?} (Docker)",
            from.port, from.name
        );
        assert!(scan.contains(&line), "{line} in:\n{scan}");
        // Redis has one user, without a name; the others' images call theirs what Kiln does.
        let user: &[&str] = if kind == "mongodb" {
            &["--user", "root"]
        } else {
            &[]
        };
        let port = from.port.to_string();
        let attach = |password| {
            let args = [
                "service",
                "attach",
                kind,
                "--port",
                &port,
                "--name",
                "theirs",
                "--password",
                password,
            ];
            self.run(&[&args[..], user].concat())
        };
        let (ok, text) = attach("wrong");
        assert!(!ok && text.contains("couldn't log in"), "{text}");
        let (ok, text) = attach(PASSWORD);
        assert!(ok, "{text}");
    }
}

impl Drop for Kiln {
    fn drop(&mut self) {
        let (_, text) = self.run(&["shutdown"]);
        println!("{text}");
    }
}

/// What the copies are made from: text beyond ASCII, bytes, nothing, a view and a trigger.
const SHOP: &str = "
CREATE DATABASE shop CHARACTER SET utf8mb4;
USE shop;
CREATE TABLE users (id INT PRIMARY KEY AUTO_INCREMENT, name TEXT, raw BLOB, price DOUBLE) CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;
INSERT INTO users (name, raw, price) VALUES ('O''Hara; (née) 日本 🔥', 0x00FF0A0D1A27, 0.1), (NULL, NULL, 1e300);
CREATE TABLE log (id INT) CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;
CREATE VIEW named AS SELECT id, name FROM users WHERE name IS NOT NULL;
CREATE TRIGGER noted AFTER INSERT ON users FOR EACH ROW INSERT INTO log VALUES (NEW.id);
";

const FLOATS: &str = "
CREATE DATABASE floats;
CREATE TABLE floats.t (id INT, f FLOAT, twice FLOAT AS (f * 2), fixed FLOAT(10,2));
INSERT INTO floats.t (id, f, fixed) VALUES (1, 10000.78, 10000.78), (2, 0.1, 0.1), (3, 67108904, 1), (4, 1024, NULL), (5, 0, 0);
";

/// Copies out of `image` into `to`, the last of Kiln's own servers of the `versions`.
fn mysql_like(kind: &str, image: &str, client: &str, versions: &[&str], later: &[&str], to: &str) {
    let env = format!(
        "{}_ROOT_PASSWORD={PASSWORD}",
        if kind == "mysql" { "MYSQL" } else { "MARIADB" }
    );
    let theirs = Container::start(kind, image, &env, 3306);
    let password = format!("--password={PASSWORD}");
    // Through its port: while it sets itself up, a server without one answers on the socket.
    let client = [
        client,
        "--host=127.0.0.1",
        "--user=root",
        &password,
        "--default-character-set=utf8mb4",
        "-N",
    ];
    theirs.fill(&client, "SELECT 1;");
    theirs.fill(&client, SHOP);
    theirs.fill(&client, FLOATS);
    let rows = "SELECT id, name, HEX(raw), price FROM shop.users ORDER BY id; SELECT COUNT(*) FROM shop.log;";
    let before = theirs.ask(&client, rows);

    let kiln = Kiln::new();
    for version in versions {
        kiln.ok(&["service", "add", kind, "--version", version]);
    }
    kiln.attach(kind, &theirs);
    if !later.is_empty() {
        // The programs that logged in go on being used once there are newer ones (I-183).
        for version in later {
            kiln.ok(&["service", "add", kind, "--version", version]);
        }
        let there = kiln.ok(&["db", "list", "theirs"]);
        assert!(there.contains("shop"), "{there}");
        // And with both there, the one that can is found.
        kiln.ok(&["service", "detach", "theirs"]);
        kiln.attach(kind, &theirs);
    }
    let out = kiln.ok(&["migrate", "databases", "theirs", to, "shop", "--yes"]);
    assert!(
        out.contains("shop: copied and verified: 2 table(s), 2 row(s)"),
        "{out}"
    );
    let (ok, again) = kiln.run(&["migrate", "databases", "theirs", to, "shop", "--yes"]);
    assert!(!ok && again.contains("won't replace"), "{again}");
    // Each version writes a FLOAT with six digits, and Kiln finds them on each (I-180).
    let (ok, out) = kiln.run(&["migrate", "databases", "theirs", to, "floats", "--yes"]);
    let what = "2 value(s) with more than six digits in FLOAT columns (t.f) were rounded";
    assert!(!ok && out.contains(what), "{out}");
    assert!(out.contains("Everything else is the same"), "{out}");
    assert_eq!(theirs.ask(&client, rows), before, "the source is as it was");
    // The copy works by itself, the container gone.
    drop(theirs);
    let file = kiln.dir.path().join("copy.sql");
    kiln.ok(&["db", "dump", to, "shop", "--output", file.to_str().unwrap()]);
    // Its bytes are in it as they are.
    let dump = String::from_utf8_lossy(&std::fs::read(&file).unwrap()).into_owned();
    assert!(dump.contains("日本 🔥") && dump.contains("noted"), "{dump}");
    // MariaDB's trigger has the mode it was made under (I-182).
    if kind == "mariadb" {
        assert!(dump.contains("NO_AUTO_CREATE_USER"), "{dump}");
    }
}

#[test]
#[ignore = "needs Docker: see the top of this file"]
fn a_mysql_container_is_copied_into_kilns_mysql() {
    mysql_like("mysql", "mysql:8.4", "mysql", &["9.7"], &[], "mysql-9.7");
}

#[test]
#[ignore = "needs Docker: see the top of this file"]
fn an_old_mysql_container_is_copied_with_the_tools_that_can_log_in_to_it() {
    mysql_like(
        "mysql",
        "mysql:5.7",
        "mysql",
        &["8.4"],
        &["9.7"],
        "mysql-8.4",
    );
}

#[test]
#[ignore = "needs Docker: see the top of this file"]
fn a_mariadb_container_is_copied_into_kilns_mariadb() {
    mysql_like(
        "mariadb",
        "mariadb:11.4",
        "mariadb",
        &["11.8"],
        &[],
        "mariadb-11.8",
    );
}

impl Kiln {
    /// Records a server that is there as the service `ours` this `kiln` runs itself.
    fn takes(&self, kind: &str, port: u16) {
        // It makes its folders and state by itself first.
        self.ok(&["service", "list"]);
        let state = self.dir.path().join("state/kiln");
        let (mut store, _) = kiln_state::StateStore::open_dir(&state).unwrap();
        store
            .put_service(&kiln_state::ServiceRecord {
                name: "ours".to_owned(),
                kind: kind.to_owned(),
                version: "test".to_owned(),
                ports: [(kind.to_owned(), port)].into(),
                enabled: true,
                project: None,
                data_root: None,
            })
            .unwrap();
    }
}

/// Says to this test's own program which port to listen on, and which to pass on to.
const DOOR: &str = "KILN_TEST_DOOR";

/// Kiln takes a server for its own only when it runs from Kiln's folder, which a container's doesn't.
/// So this test's own program does, and passes on what it is sent.
struct Door {
    child: Child,
    port: u16,
}

impl Door {
    fn open(kiln: &Kiln, kind: &str, to: &Container) -> Self {
        let bin = kiln.dir.path().join("data/kiln/services/bin");
        let bin = bin.join(kind).join("test");
        std::fs::create_dir_all(&bin).unwrap();
        let program = bin.join("door");
        std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
        let free = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        let child = Command::new(program)
            .args(["--ignored", "--exact", "the_door_to_a_container"])
            .env(DOOR, format!("{port} {}", to.port))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let door = Self { child, port };
        let deadline = Instant::now() + Duration::from_secs(20);
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            assert!(Instant::now() < deadline, "the door never opened");
            std::thread::sleep(Duration::from_millis(50));
        }
        door
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
#[ignore = "a part of other tests: see `Door`"]
fn the_door_to_a_container() {
    let Ok(ports) = std::env::var(DOOR) else {
        return;
    };
    let ports: Vec<u16> = ports.split(' ').map(|p| p.parse().unwrap()).collect();
    for from in TcpListener::bind(("127.0.0.1", ports[0]))
        .unwrap()
        .incoming()
    {
        let from = from.unwrap();
        let Ok(to) = TcpStream::connect(("127.0.0.1", ports[1])) else {
            continue;
        };
        for (mut a, mut b) in [
            (from.try_clone().unwrap(), to.try_clone().unwrap()),
            (to, from),
        ] {
            std::thread::spawn(move || {
                let _ = std::io::copy(&mut a, &mut b);
                let _ = b.shutdown(std::net::Shutdown::Write);
            });
        }
    }
}

/// Until a server in a container takes a login, through its port on this machine.
fn wait_for(theirs: &Container, command: &[&str]) {
    theirs.fill(command, "");
}

#[test]
#[ignore = "needs Docker: see the top of this file"]
fn a_redis_container_is_copied_key_by_key() {
    let theirs = Container::start_with(
        "redis",
        "redis:7.2",
        None,
        6379,
        &["redis-server", "--requirepass", PASSWORD],
    );
    let ours = Container::start_with("redis-ours", "redis:8.8", None, 6379, &[]);
    let cli = ["redis-cli", "-a", PASSWORD, "--no-auth-warning"];
    wait_for(&theirs, &[&cli[..], &["ping"]].concat());
    theirs.fill(&cli, "SET name café\nRPUSH queues:default a b\nSET session x EX 5000\nHSET user name shop\nSELECT 1\nSET cache:a 1\n");
    wait_for(&ours, &["redis-cli", "ping"]);

    let kiln = Kiln::new();
    let door = Door::open(&kiln, "redis", &ours);
    kiln.takes("redis", door.port);
    kiln.attach("redis", &theirs);
    let out = kiln.ok(&["migrate", "databases", "theirs", "ours", "--yes"]);
    assert!(
        out.contains("database 0: copied and verified: 4 key(s)"),
        "{out}"
    );
    assert!(
        out.contains("database 1: copied and verified: 1 key(s)"),
        "{out}"
    );
    let there = ours.ask(
        &["redis-cli", "--raw"],
        "GET name\nLRANGE queues:default 0 -1\nTTL plain\n",
    );
    assert_eq!(there.trim(), "café\na\nb\n-2");
    let (ok, again) = kiln.run(&["migrate", "databases", "theirs", "ours", "--yes"]);
    assert!(!ok && again.contains("won't mix"), "{again}");
}

#[test]
#[ignore = "needs Docker: see the top of this file"]
fn a_mongodb_container_is_copied_with_mongodbs_own_tools() {
    let theirs = Container::start_with(
        "mongo",
        "mongo:7",
        Some(&format!("MONGO_INITDB_ROOT_PASSWORD={PASSWORD}")),
        27017,
        &[],
    );
    let ours = Container::start_with("mongo-ours", "mongo:8", None, 27017, &[]);
    // Not localhost: while it sets itself up, it only answers there.
    let login = [
        "mongosh",
        "--quiet",
        "--username",
        "root",
        "--password",
        PASSWORD,
    ];
    theirs.fill(
        &[&login[..], &["--eval", "db.adminCommand({ ping: 1 })"]].concat(),
        "",
    );
    std::thread::sleep(Duration::from_secs(3));
    let fill = "const shop = db.getSiblingDB('shop'); shop.users.insertMany([{ _id: 1, name: 'café', n: Long(5) }, { _id: 2 }]); shop.users.createIndex({ name: 1 }); shop.createView('named', 'users', [{ $match: { name: 'café' } }]); shop.createCollection('heat', { timeseries: { timeField: 't' } }); shop.heat.insertOne({ t: new Date(1e12), v: 1 });";
    theirs.fill(&[&login[..], &["--eval", fill]].concat(), "");
    ours.fill(
        &[
            "mongosh",
            "--quiet",
            "--eval",
            "db.adminCommand({ ping: 1 })",
        ],
        "",
    );

    let kiln = Kiln::new();
    // Kiln's folders for MongoDB's programs, with those of the image.
    let bin = kiln.dir.path().join("data/kiln/services/bin");
    for (program, folder) in [
        ("mongosh", "mongodb/test/mongosh-2.14.1-win32-x64/bin"),
        (
            "mongodump",
            "mongodb-tools/mongodb-database-tools-windows-x86_64-100.20.1/bin",
        ),
        (
            "mongorestore",
            "mongodb-tools/mongodb-database-tools-windows-x86_64-100.20.1/bin",
        ),
    ] {
        let folder = bin.join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        // The shell's file ends in .exe wherever it is looked for: Kiln has it for Windows only.
        let name = if program == "mongosh" {
            "mongosh.exe"
        } else {
            program
        };
        let from = format!("{}:/usr/bin/{program}", ours.name);
        docker(&["cp", "-L", &from, folder.join(name).to_str().unwrap()]);
    }
    std::fs::create_dir_all(bin.join("mongodb/test/bin")).unwrap();
    std::fs::write(bin.join("mongodb/test/bin/kiln-mongod"), "").unwrap();
    let door = Door::open(&kiln, "mongodb", &ours);
    kiln.takes("mongodb", door.port);
    kiln.attach("mongodb", &theirs);
    let out = kiln.ok(&["migrate", "databases", "theirs", "ours", "--yes"]);
    assert!(
        out.contains("shop: copied and verified: 3 collection(s), 3 document(s)"),
        "{out}"
    );
    let read = "const shop = db.getSiblingDB('shop'); print(shop.users.getIndexes().length, EJSON.stringify(shop.named.findOne(), { relaxed: false }))";
    let there = ours.ask(&["mongosh", "--quiet", "--eval", read], "");
    assert!(
        there.contains("2 ") && there.contains("\"$numberLong\":\"5\""),
        "{there}"
    );
    let (ok, again) = kiln.run(&["migrate", "databases", "theirs", "ours", "--yes"]);
    assert!(!ok && again.contains("won't replace"), "{again}");
}

/// The newest `PostgreSQL` this machine has, whole, and its major version.
fn machines_postgres() -> (PathBuf, u32) {
    std::fs::read_dir("/usr/lib/postgresql")
        .expect("this machine has no PostgreSQL")
        .filter_map(|e| {
            let dir = e.ok()?.path();
            let major = dir.file_name()?.to_str()?.parse().ok()?;
            dir.join("bin/initdb").is_file().then_some((dir, major))
        })
        .max_by_key(|(_, major)| *major)
        .expect("this machine has no PostgreSQL server")
}

#[test]
#[ignore = "needs Docker and PostgreSQL: see the top of this file"]
fn a_postgres_container_is_copied_into_a_postgres_of_kilns() {
    let (programs, major) = machines_postgres();
    println!("PostgreSQL {major} stands in for Kiln's");
    let theirs = Container::start(
        "postgres",
        &format!("postgres:{}", major.min(17)),
        &format!("POSTGRES_PASSWORD={PASSWORD}"),
        5432,
    );
    // By its address: while it sets itself up, only its socket answers.
    let psql = [
        "psql",
        "--host=127.0.0.1",
        "--username=postgres",
        "--quiet",
        "--no-align",
        "--tuples-only",
        "--set=ON_ERROR_STOP=1",
    ];
    theirs.fill(&psql, "SELECT 1;");
    theirs.fill(&psql, "CREATE DATABASE shop;");
    let shop = [&psql[..], &["--dbname=shop"]].concat();
    theirs.fill(
        &shop,
        "CREATE EXTENSION pg_trgm;
         CREATE TABLE users (id SERIAL PRIMARY KEY, name TEXT, raw BYTEA, doc JSONB);
         INSERT INTO users (name, raw, doc) VALUES ('O''Hara; (née) 日本 🔥', '\\x00FF0A0D1A27', '{\"a\": [1]}'), (NULL, NULL, NULL);
         CREATE INDEX ON users USING gin (name gin_trgm_ops);
         CREATE VIEW named AS SELECT id, name FROM users WHERE name IS NOT NULL;",
    );
    let before = theirs.ask(&shop, "SELECT * FROM users ORDER BY id;");

    let kiln = Kiln::new();
    // `kiln` makes its folders and state by itself first.
    kiln.ok(&["service", "list"]);
    let services = kiln.dir.path().join("data/kiln/services");
    let _ours = Postgres::serve(
        &programs,
        &services.join("ours/data"),
        &["--encoding=UTF8", "--locale=C"],
    )
    .for_kiln(&kiln.dir.path().join("state/kiln"), &services, "ours");
    kiln.attach("postgres", &theirs);
    let out = kiln.ok(&["migrate", "databases", "theirs", "ours", "--yes"]);
    assert!(
        out.contains("shop: copied and verified: 1 table(s), 2 row(s)"),
        "{out}"
    );
    let (ok, again) = kiln.run(&["migrate", "databases", "theirs", "ours", "--yes"]);
    assert!(!ok && again.contains("won't replace"), "{again}");
    assert_eq!(
        theirs.ask(&shop, "SELECT * FROM users ORDER BY id;"),
        before
    );
}
