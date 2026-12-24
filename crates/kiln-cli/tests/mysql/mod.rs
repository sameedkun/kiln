//! A throwaway `MySQL` server and a sandbox for `kiln`, for the tests that need both.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

pub struct Server {
    dir: tempfile::TempDir,
    bin: PathBuf,
    port: u16,
    child: Child,
}

impl Server {
    /// A new, empty server that `kiln` in the sandbox has attached as `name`; `None`, and the
    /// test passes without checking anything, where there is no `MySQL` to run.
    pub fn start(name: &str) -> Option<Self> {
        let Some(bin) = std::env::var_os("KILN_TEST_MYSQL").map(PathBuf::from) else {
            eprintln!("skipped: KILN_TEST_MYSQL isn't set");
            return None;
        };
        let dir = tempfile::tempdir().unwrap();
        let (port, child) = serve(&bin, &dir.path().join(name));
        let server = Self {
            dir,
            bin,
            port,
            child,
        };
        server.kiln_ok(&[
            "service",
            "attach",
            "mysql",
            "--port",
            &port.to_string(),
            "--name",
            name,
            "--bin",
            server.bin.to_str().unwrap(),
        ]);
        Some(server)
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
    }
}

/// Sets up `data` and serves it on a free port of 127.0.0.1.
fn serve(bin: &Path, data: &Path) -> (u16, Child) {
    let mysqld = ["kiln-mysqld.exe", "mysqld.exe"]
        .map(|name| bin.join("bin").join(name))
        .into_iter()
        .find(|p| p.is_file())
        .expect("KILN_TEST_MYSQL has no bin\\mysqld.exe");
    let datadir = format!("--datadir={}", data.display());
    let made = Command::new(&mysqld)
        .args(["--no-defaults", "--initialize-insecure", &datadir])
        .output()
        .unwrap();
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let port = std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let child = Command::new(&mysqld)
        .args([
            "--no-defaults",
            "--no-monitor",
            "--mysqlx=OFF",
            "--bind-address=127.0.0.1",
            &datadir,
            &format!("--port={port}"),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(Instant::now() < deadline, "the test's MySQL never answered");
        std::thread::sleep(Duration::from_millis(200));
    }
    (port, child)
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
