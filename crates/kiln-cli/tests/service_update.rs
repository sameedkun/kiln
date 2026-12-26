//! A service moved to a newer patch and back again (ADR 0090), with real servers and data in them.
//!
//! Kiln's pins haven't changed since the first public release, so nobody had updated a service when
//! this was written. Each instance here is made as an older Kiln would have made it, from an
//! older patch its maker still offers; from there on it is the real `kiln`. It downloads both patches, so
//! it is ignored unless asked for:
//!
//! ```powershell
//! cargo test -p kiln-cli --test service_update -- --ignored
//! ```
//!
//! The Scenario runs Redis and `MariaDB`; `MySQL` and `PostgreSQL` are 1.3 GB, so by hand.
//! `KILN_TEST_DOWNLOADS` names a folder with archives to use instead of downloading them.

#![cfg(windows)]

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use kiln_services::{InstanceDirs, Release, ServiceProvider, provider};

/// A `kiln` with folders of its own, and one instance on an older patch.
struct Kiln {
    dir: tempfile::TempDir,
    name: String,
}

/// An older patch of the series `Release` is of, with what differs.
struct Older {
    kind: &'static str,
    version: &'static str,
    archive: &'static str,
    url: &'static str,
    sha256: &'static str,
    tree: &'static str,
}

const REDIS: Older = Older {
    kind: "redis",
    version: "8.10.2",
    archive: "Redis-8.10.2-Windows-x64-msys2.zip",
    url: "https://github.com/redis-windows/redis-windows/releases/download/8.10.2/Redis-8.10.2-Windows-x64-msys2.zip",
    sha256: "7c8cebd50347eaa1d9e784da842ed47a4f33394637835531d6614777b950ee85",
    tree: "Redis-8.10.2-Windows-x64-msys2",
};
const MYSQL: Older = Older {
    kind: "mysql",
    version: "8.4.11",
    archive: "mysql-8.4.11-winx64.zip",
    url: "https://cdn.mysql.com/archives/mysql-8.4/mysql-8.4.11-winx64.zip",
    sha256: "a492371d687d2bab088b0062581144a0044b8964baefdf4faa579292b423d25c",
    tree: "mysql-8.4.11-winx64",
};
const MARIADB: Older = Older {
    kind: "mariadb",
    version: "11.8.8",
    archive: "mariadb-11.8.8-winx64.zip",
    url: "https://archive.mariadb.org/mariadb-11.8.8/winx64-packages/mariadb-11.8.8-winx64.zip",
    sha256: "20871a79964e1819ddaad9247b676b9d08c958c345e5e3d4748242b2b2965ff1",
    tree: "mariadb-11.8.8-winx64",
};
const POSTGRES: Older = Older {
    kind: "postgres",
    version: "17.10",
    archive: "postgresql-17.10-1-windows-x64-binaries.zip",
    url: "https://get.enterprisedb.com/postgresql/postgresql-17.10-1-windows-x64-binaries.zip",
    sha256: "f9aafca58e7026a1ef2caeee711acf761671e57904d430adc85f468374f5a821",
    tree: "pgsql",
};

/// The pin the older patch is updated to.
fn pinned(older: &Older) -> &'static Release {
    let provider = provider(older.kind).unwrap();
    let series = provider.series(older.version);
    kiln_services::release_for_this_platform(provider, Some(&series)).unwrap()
}

/// `archive` in `downloads`, from the folder given or its maker.
fn fetch(downloads: &Path, archive: &str, url: &str) -> PathBuf {
    std::fs::create_dir_all(downloads).unwrap();
    let to = downloads.join(archive);
    if let Some(given) = std::env::var_os("KILN_TEST_DOWNLOADS") {
        let given = Path::new(&given).join(archive);
        if given.is_file() {
            std::fs::copy(given, &to).unwrap();
            return to;
        }
    }
    let status = Command::new("curl.exe")
        .args(["-fsSL", "--retry", "3", "--max-time", "600", "-o"])
        .arg(&to)
        .arg(url)
        .status()
        .unwrap();
    assert!(status.success(), "{url}");
    to
}

impl Kiln {
    /// An instance of the older patch, running, as `kiln service add` of that time left it.
    fn with(older: &Older) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().join("Local").join("Kiln");
        let provider: &dyn ServiceProvider = provider(older.kind).unwrap();
        let pin = pinned(older);
        assert_ne!(pin.version, older.version);
        // The old one's, checked and unpacked as Kiln does it.
        let release: &'static Release = Box::leak(Box::new(Release {
            version: older.version,
            archive: older.archive,
            url: older.url,
            sha256: older.sha256,
            tree: Some(older.tree),
            ..*pin
        }));
        let archive = fetch(&local.join("downloads"), older.archive, older.url);
        // The new one's is where Kiln looks before it downloads, if there is one to save the time.
        if std::env::var_os("KILN_TEST_DOWNLOADS").is_some() {
            fetch(&local.join("downloads"), pin.archive, pin.url);
        }
        let name = format!("{}-{}", older.kind, provider.series(older.version));
        let services = local.join("services");
        let dirs = InstanceDirs::new(&services, older.kind, older.version, &name);
        kiln_services::install(provider, release, &archive, &dirs.bin).unwrap();
        provider.check(&dirs.bin).unwrap();
        let ports: BTreeMap<String, u16> = provider
            .ports()
            .iter()
            .map(|role| {
                let free = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
                (role.role.to_owned(), free.local_addr().unwrap().port())
            })
            .collect();
        std::fs::create_dir_all(dirs.instance()).unwrap();
        if let Some(text) = provider.config(&dirs, &ports) {
            std::fs::write(dirs.config(), text).unwrap();
            if let Some(user) = provider.user_config(&dirs)
                && user.parent() == Some(dirs.instance())
            {
                // What a user may have in it.
                std::fs::write(user, "[mysqld]\nmax_connections=77\n").unwrap();
            }
        }
        provider.init_data(&dirs, &ports).unwrap();
        let state = dir.path().join("Roaming").join("Kiln");
        let (mut store, _) = kiln_state::StateStore::open_dir(&state).unwrap();
        store
            .put_service(&kiln_state::ServiceRecord {
                name: name.clone(),
                kind: older.kind.to_owned(),
                version: older.version.to_owned(),
                ports,
                enabled: true,
                project: None,
                data_root: None,
            })
            .unwrap();
        drop(store);
        let kiln = Self { dir, name };
        kiln.ok(&["services", "up"]);
        kiln
    }

    fn run(&self, args: &[&str], input: &str) -> (bool, String) {
        let mut child = Command::new(env!("CARGO_BIN_EXE_kiln"))
            .args(args)
            .env("APPDATA", self.dir.path().join("Roaming"))
            .env("LOCALAPPDATA", self.dir.path().join("Local"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        (output.status.success(), text)
    }

    fn ok(&self, args: &[&str]) -> String {
        let (ok, text) = self.run(args, "");
        assert!(ok, "kiln {args:?}:\n{text}");
        text
    }

    /// What the server's own client answers.
    fn ask(&self, sql: &str) -> String {
        let (ok, text) = self.run(&["db", &self.name], sql);
        assert!(ok, "{sql}:\n{text}");
        text
    }

    /// The instance as `kiln service updates` has it: its version, the newer one, the one before.
    fn versions(&self) -> (String, Option<String>, Option<String>) {
        let text = self.ok(&["--json", "service", "updates"]);
        let last: serde_json::Value =
            serde_json::from_str(text.trim().lines().last().unwrap()).unwrap();
        let it = &last["data"]["instances"][0];
        assert_eq!(it["name"], self.name.as_str());
        let word = |key: &str| it[key].as_str().map(str::to_owned);
        (word("version").unwrap(), word("newer"), word("previous"))
    }

    fn port(&self) -> u16 {
        let state = self.dir.path().join("Roaming").join("Kiln");
        let (store, _) = kiln_state::StateStore::open_dir(&state).unwrap();
        *store
            .service(&self.name)
            .unwrap()
            .unwrap()
            .ports
            .values()
            .next()
            .unwrap()
    }
}

impl Drop for Kiln {
    fn drop(&mut self) {
        let _ = self.run(&["service", "stop", &self.name], "");
        let _ = self.run(&["shutdown"], "");
    }
}

/// Updated, used, taken back, used, updated again: `write(n)` adds a row, `read` gives all of them
/// and the version the server says it is.
fn there_and_back(older: &Older, prepare: &str, write: &dyn Fn(u32) -> String, read: &str) {
    let kiln = Kiln::with(older);
    let new = pinned(older).version;
    let port = kiln.port();
    let holds = |version: &str, rows: &[u32]| {
        let said = kiln.ask(read);
        assert!(said.contains(version), "not {version}: {said}");
        for n in 1..=9 {
            let there = said.contains(&format!("row-{n}"));
            assert_eq!(there, rows.contains(&n), "row {n} on {version}: {said}");
        }
        assert_eq!(kiln.port(), port);
    };
    kiln.ask(prepare);
    kiln.ask(&write(1));
    holds(older.version, &[1]);
    let old = older.version.to_owned();
    assert_eq!(kiln.versions(), (old.clone(), Some(new.to_owned()), None));

    // Asked first; without an answer it stays as it is.
    let (_, out) = kiln.run(&["--json", "service", "update", &kiln.name], "");
    assert!(out.contains("needs_confirmation"), "{out}");
    assert_eq!(kiln.versions().0, old);

    let out = kiln.ok(&["service", "update", &kiln.name, "--yes"]);
    assert!(
        out.contains(&format!(
            "runs {} {new} now",
            provider(older.kind).unwrap().display_name()
        )),
        "{out}"
    );
    holds(new, &[1]);
    assert_eq!(kiln.versions(), (new.to_owned(), None, Some(old.clone())));
    kiln.ask(&write(2));

    // Back, with what was written on the newer one.
    let out = kiln.ok(&["service", "rollback", &kiln.name, "--yes"]);
    assert!(out.contains(&format!("runs {old} again")), "{out}");
    holds(&old, &[1, 2]);
    assert_eq!(kiln.versions(), (old.clone(), Some(new.to_owned()), None));
    let (ok, out) = kiln.run(&["service", "rollback", &kiln.name, "--yes"], "");
    assert!(!ok && out.contains("no earlier version"), "{out}");
    kiln.ask(&write(3));

    kiln.ok(&["service", "update", "--all", "--yes"]);
    holds(new, &[1, 2, 3]);

    // Stopped, it is moved and stays stopped.
    kiln.ok(&["service", "stop", &kiln.name]);
    kiln.ok(&["service", "rollback", &kiln.name, "--yes"]);
    assert_eq!(kiln.versions().0, old);
    assert!(
        std::net::TcpStream::connect(("127.0.0.1", port)).is_err(),
        "it was started"
    );
    kiln.ok(&["service", "start", &kiln.name]);
    holds(&old, &[1, 2, 3]);
}

const TABLE: &str =
    "CREATE DATABASE shop; USE shop; CREATE TABLE t (v VARCHAR(20)); CREATE DATABASE `my-blog`;\n";
fn row(n: u32) -> String {
    format!("INSERT INTO shop.t VALUES ('row-{n}');\n")
}

#[test]
#[ignore = "downloads two patches of Redis: see the top of this file"]
fn redis_there_and_back() {
    there_and_back(
        &REDIS,
        "PING\n",
        &|n| format!("RPUSH rows row-{n}\n"),
        "LRANGE rows 0 -1\nINFO server\n",
    );
}

#[test]
#[ignore = "downloads two patches of MySQL: see the top of this file"]
fn mysql_there_and_back() {
    there_and_back(
        &MYSQL,
        TABLE,
        &row,
        "SELECT v FROM shop.t; SELECT VERSION(); SELECT @@max_connections;\n",
    );
}

#[test]
#[ignore = "downloads two patches of MariaDB: see the top of this file"]
fn mariadb_there_and_back() {
    there_and_back(
        &MARIADB,
        TABLE,
        &row,
        "SELECT v FROM shop.t; SELECT VERSION(); SELECT @@max_connections;\n",
    );
}

#[test]
#[ignore = "downloads two patches of PostgreSQL: see the top of this file"]
fn postgres_there_and_back() {
    there_and_back(
        &POSTGRES,
        "CREATE DATABASE shop;\nCREATE TABLE t (v TEXT);\n",
        &|n| format!("INSERT INTO t VALUES ('row-{n}');\n"),
        "SELECT v FROM t;\nSELECT version();\n",
    );
}

/// The databases are kept first, every one, and a patch that doesn't serve is taken back by itself.
#[test]
#[ignore = "downloads two patches of MySQL: see the top of this file"]
fn snapshots_come_first_and_a_patch_that_does_not_start_is_taken_back() {
    let kiln = Kiln::with(&MYSQL);
    let new = pinned(&MYSQL).version;
    kiln.ask(TABLE);
    kiln.ask(&row(1));
    // The new patch's folder is there and answers `--version`, as a broken one can; it doesn't serve.
    let bin = |version: &str| {
        let services = kiln.dir.path().join("Local").join("Kiln").join("services");
        InstanceDirs::new(&services, "mysql", version, "x").bin
    };
    let (old_bin, new_bin) = (bin(MYSQL.version), bin(new));
    copy_tree(&old_bin, &new_bin);
    let programs = new_bin.join("bin");
    std::fs::copy(programs.join("mysql.exe"), programs.join("kiln-mysqld.exe")).unwrap();

    let (ok, out) = kiln.run(&["service", "update", &kiln.name, "--yes"], "");
    assert!(
        !ok && out.contains(&format!("it's back on {}", MYSQL.version)),
        "{out}"
    );
    assert_eq!(
        kiln.versions(),
        (MYSQL.version.to_owned(), Some(new.to_owned()), None)
    );
    let said = kiln.ask("SELECT v FROM shop.t; SELECT VERSION();\n");
    assert!(
        said.contains("row-1") && said.contains(MYSQL.version),
        "{said}"
    );
    let kept = kiln.ok(&["db", "snapshots", &kiln.name]);
    for database in ["shop--", "my-blog--"] {
        assert!(
            kept.contains(database) && kept.contains("before-update"),
            "{kept}"
        );
    }
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}
