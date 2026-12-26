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
//! Linux: there the machine's own one stands in for Kiln's, its programs and a server of it.

#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Public, without Docker Hub's limit on how often a machine may ask. The last part of the name,
/// which Kiln goes by, is the same.
const REGISTRY: &str = "public.ecr.aws/docker/library";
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
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let name = format!("kiln-test-{name}");
        let image = format!("{REGISTRY}/{image}");
        // A registry that is away for a moment isn't Kiln's failure.
        for tries in 1..=4 {
            let (ok, text) = output(Command::new("docker").args(["pull", "-q", &image]));
            if ok {
                break;
            }
            assert!(tries < 4, "{text}");
            std::thread::sleep(Duration::from_secs(tries * 5));
        }
        let publish = format!("127.0.0.1:{port}:{inside}");
        docker(&[
            "run", "-d", "--name", &name, "-e", env, "-p", &publish, &image,
        ]);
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
        let attach = |password| {
            self.run(&[
                "service",
                "attach",
                kind,
                "--port",
                &from.port.to_string(),
                "--name",
                "theirs",
                "--password",
                password,
            ])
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

/// Copies out of `image` into `to`, the last of Kiln's own servers of the `versions`.
fn mysql_like(kind: &str, image: &str, client: &str, versions: &[&str], to: &str) {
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
    let rows = "SELECT id, name, HEX(raw), price FROM shop.users ORDER BY id; SELECT COUNT(*) FROM shop.log;";
    let before = theirs.ask(&client, rows);

    let kiln = Kiln::new();
    for version in versions {
        kiln.ok(&["service", "add", kind, "--version", version]);
    }
    kiln.attach(kind, &theirs);
    let out = kiln.ok(&["migrate", "databases", "theirs", to, "--yes"]);
    assert!(
        out.contains("shop: copied and verified: 2 table(s), 2 row(s)"),
        "{out}"
    );
    let (ok, again) = kiln.run(&["migrate", "databases", "theirs", to, "--yes"]);
    assert!(!ok && again.contains("won't replace"), "{again}");
    assert_eq!(theirs.ask(&client, rows), before, "the source is as it was");
    // The copy works by itself, the container gone.
    drop(theirs);
    let file = kiln.dir.path().join("copy.sql");
    kiln.ok(&["db", "dump", to, "shop", "--output", file.to_str().unwrap()]);
    let dump = std::fs::read_to_string(&file).unwrap();
    assert!(dump.contains("日本 🔥") && dump.contains("noted"), "{dump}");
}

#[test]
#[ignore = "needs Docker: see the top of this file"]
fn a_mysql_container_is_copied_into_kilns_mysql() {
    mysql_like("mysql", "mysql:8.4", "mysql", &["9.7"], "mysql-9.7");
}

#[test]
#[ignore = "needs Docker: see the top of this file"]
fn an_old_mysql_container_is_copied_with_the_tools_that_can_log_in_to_it() {
    mysql_like("mysql", "mysql:5.7", "mysql", &["9.7", "8.4"], "mysql-8.4");
}

#[test]
#[ignore = "needs Docker: see the top of this file"]
fn a_mariadb_container_is_copied_into_kilns_mariadb() {
    mysql_like(
        "mariadb",
        "mariadb:11.4",
        "mariadb",
        &["11.8"],
        "mariadb-11.8",
    );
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

struct Postgres {
    bin: PathBuf,
    data: PathBuf,
}

impl Postgres {
    /// A server of the machine's `PostgreSQL`, recorded as Kiln's own service `ours`.
    fn as_kilns(kiln: &Kiln, programs: &Path) -> Self {
        let services = kiln.dir.path().join("data/kiln/services");
        let kilns_bin = services.join("bin/postgres/test/bin");
        std::fs::create_dir_all(&kilns_bin).unwrap();
        std::fs::create_dir_all(services.join("ours")).unwrap();
        let (bin, data) = (programs.join("bin"), services.join("ours/data"));
        for (program, name) in [
            ("postgres", "kiln-postgres"),
            ("psql", "psql"),
            ("pg_dump", "pg_dump"),
        ] {
            std::os::unix::fs::symlink(bin.join(program), kilns_bin.join(name)).unwrap();
        }
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let run = |program: &str, args: &[&str]| {
            let (ok, text) = output(
                Command::new(bin.join(program))
                    .arg("-D")
                    .arg(&data)
                    .args(args),
            );
            assert!(ok, "{program}: {text}");
        };
        run(
            "initdb",
            &[
                "--username=postgres",
                "--auth=trust",
                "--encoding=UTF8",
                "--locale=C",
            ],
        );
        let options =
            format!("-p {port} -c listen_addresses=127.0.0.1 -c unix_socket_directories=");
        let log = services.join("ours/ours.log");
        run(
            "pg_ctl",
            &["-w", "-l", log.to_str().unwrap(), "-o", &options, "start"],
        );
        let (mut store, _) =
            kiln_state::StateStore::open_dir(&kiln.dir.path().join("state/kiln")).unwrap();
        store
            .put_service(&kiln_state::ServiceRecord {
                name: "ours".to_owned(),
                kind: "postgres".to_owned(),
                version: "test".to_owned(),
                ports: [("postgres".to_owned(), port)].into(),
                enabled: true,
                project: None,
                data_root: None,
            })
            .unwrap();
        Self { bin, data }
    }
}

impl Drop for Postgres {
    fn drop(&mut self) {
        let _ = output(
            Command::new(self.bin.join("pg_ctl"))
                .arg("-D")
                .arg(&self.data)
                .args(["-m", "immediate", "stop"]),
        );
    }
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
    let _ours = Postgres::as_kilns(&kiln, &programs);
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
