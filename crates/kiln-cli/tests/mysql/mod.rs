//! A throwaway `MySQL` server and a sandbox for `kiln`, for the tests that need both.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

pub struct Server {
    dir: tempfile::TempDir,
    bin: PathBuf,
    kilns_programs: PathBuf,
    port: u16,
    child: Child,
    /// Kiln's own server in the sandbox, if there is one.
    kilns: Option<(u16, Child)>,
}

impl Server {
    /// A new, empty server that `kiln` in the sandbox has attached as `name`.
    pub fn start(name: &str) -> Self {
        let bin = std::env::var_os("KILN_TEST_MYSQL").expect("KILN_TEST_MYSQL isn't set");
        // Components joined again: `mklink` takes a forward slash for an option.
        let kilns: PathBuf = Path::new(&bin).components().collect();
        // Another tool's programs for the source, an older version for one: DBngin's, Herd's.
        let bin = std::env::var_os("KILN_TEST_MYSQL_SOURCE").map_or_else(
            || kilns.clone(),
            |bin| Path::new(&bin).components().collect(),
        );
        let dir = tempfile::tempdir().unwrap();
        let (port, child) = serve(&bin, &dir.path().join(name));
        let server = Self {
            dir,
            bin,
            kilns_programs: kilns,
            port,
            child,
            kilns: None,
        };
        server.kiln_ok(&[
            "service",
            "attach",
            "mysql",
            "--port",
            &port.to_string(),
            "--name",
            name,
        ]);
        server
    }

    /// A second server, which `kiln` in the sandbox takes for its own service `name`.
    pub fn with_kilns(mut self, name: &str) -> Self {
        let local = self.root().join("Local").join("Kiln");
        let bin = self.kilns_bin();
        std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
        // A junction to the programs: they are 300 MB. Taken away first in `drop`.
        let made = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&bin)
            .arg(&self.kilns_programs)
            .output()
            .unwrap();
        assert!(made.status.success());
        let (port, child) = serve(
            &self.kilns_programs,
            &local.join("services").join(name).join("data"),
        );
        let (mut store, _) =
            kiln_state::StateStore::open_dir(&self.root().join("Roaming").join("Kiln")).unwrap();
        store
            .put_service(&kiln_state::ServiceRecord {
                name: name.to_owned(),
                kind: "mysql".to_owned(),
                version: "test".to_owned(),
                ports: [("mysql".to_owned(), port)].into(),
                enabled: true,
                project: None,
                data_root: None,
            })
            .unwrap();
        self.kilns = Some((port, child));
        self
    }

    fn kilns_bin(&self) -> PathBuf {
        self.root().join(r"Local\Kiln\services\bin\mysql\test")
    }

    /// [`Self::sql`], on Kiln's own server.
    pub fn kilns_sql(&self, sql: &str) -> String {
        query(&self.kilns_programs, self.kilns.as_ref().unwrap().0, sql)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn kilns_port(&self) -> u16 {
        self.kilns.as_ref().unwrap().0
    }

    pub fn root(&self) -> &Path {
        self.dir.path()
    }

    pub fn kiln(&self, args: &[&str]) -> (bool, String) {
        let output = Command::new(env!("CARGO_BIN_EXE_kiln"))
            .args(args)
            .env("APPDATA", self.root().join("Roaming"))
            .env("LOCALAPPDATA", self.root().join("Local"))
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        (output.status.success(), text)
    }

    pub fn kiln_ok(&self, args: &[&str]) -> String {
        let (ok, out) = self.kiln(args);
        assert!(ok, "kiln {args:?}:\n{out}");
        out
    }

    /// Runs statements; the answer, rows by line and columns by tab.
    pub fn sql(&self, sql: &str) -> String {
        query(&self.bin, self.port, sql)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some((_, child)) = &mut self.kilns {
            let _ = child.kill();
            let _ = child.wait();
            // The junction itself, never what it leads to.
            let _ = std::fs::remove_dir(self.kilns_bin());
        }
    }
}

/// The data of a new, empty server of each program, made once: a copy takes a second, and making it ten
/// or more on a slow disk. It goes when no test uses it any more.
static EMPTY: Mutex<BTreeMap<PathBuf, Weak<tempfile::TempDir>>> = Mutex::new(BTreeMap::new());

thread_local! {
    /// Kept by the test that runs here, so that those beside it needn't make it again.
    static USED: RefCell<Vec<Arc<tempfile::TempDir>>> = const { RefCell::new(Vec::new()) };
}

fn empty_data(mysqld: &Path) -> Arc<tempfile::TempDir> {
    let mut all = EMPTY.lock().unwrap_or_else(PoisonError::into_inner);
    let kept = all.get(mysqld).and_then(Weak::upgrade);
    let made = kept.unwrap_or_else(|| {
        let dir = tempfile::tempdir().unwrap();
        let datadir = format!("--datadir={}", dir.path().join("data").display());
        let made = Command::new(mysqld)
            .args(["--no-defaults", "--initialize-insecure", &datadir])
            .output()
            .unwrap();
        assert!(
            made.status.success(),
            "{}",
            String::from_utf8_lossy(&made.stderr)
        );
        Arc::new(dir)
    });
    all.insert(mysqld.to_owned(), Arc::downgrade(&made));
    USED.with(|used| used.borrow_mut().push(Arc::clone(&made)));
    made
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

/// Sets up `data` and serves it on a free port of 127.0.0.1.
fn serve(bin: &Path, data: &Path) -> (u16, Child) {
    let mysqld = ["kiln-mysqld.exe", "mysqld.exe"]
        .map(|name| bin.join("bin").join(name))
        .into_iter()
        .find(|p| p.is_file())
        .expect("KILN_TEST_MYSQL has no bin\\mysqld.exe");
    let empty = empty_data(&mysqld);
    copy_tree(&empty.path().join("data"), data);
    // Who it is: the server gives itself a new one.
    std::fs::remove_file(data.join("auto.cnf")).unwrap();
    let datadir = format!("--datadir={}", data.display());
    // A port that is free now can be somebody's before the server gets to it, such as a client's own
    // end of a connection: then it ends, and another one is tried.
    for _ in 0..5 {
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut child = Command::new(&mysqld)
            .args([
                "--no-defaults",
                "--no-monitor",
                "--mysqlx=OFF",
                // Nothing here has to outlive the machine: no write waits for the disk.
                "--innodb-flush-log-at-trx-commit=0",
                "--innodb-doublewrite=0",
                "--bind-address=127.0.0.1",
                &datadir,
                &format!("--port={port}"),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        // Several start at once on a slow disk.
        let deadline = Instant::now() + Duration::from_secs(120);
        while child.try_wait().unwrap().is_none() {
            if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
                return (port, child);
            }
            assert!(Instant::now() < deadline, "the test's MySQL never answered");
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    panic!("the test's MySQL ended five times as it started");
}

fn query(bin: &Path, port: u16, sql: &str) -> String {
    let mut client = Command::new(bin.join("bin").join("mysql.exe"))
        .args([
            "--no-defaults",
            "--host=127.0.0.1",
            "--user=root",
            "--batch",
            "--skip-column-names",
            "--default-character-set=utf8mb4",
            &format!("--port={port}"),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    client
        .stdin
        .take()
        .unwrap()
        .write_all(sql.as_bytes())
        .unwrap();
    let output = client.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{sql}:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .replace('\r', "")
        .trim_end()
        .to_owned()
}
