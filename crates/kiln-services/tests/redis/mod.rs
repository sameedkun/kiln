//! A throwaway Redis, for the tests that need one.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use kiln_services::resp::{Connection, Reply};

pub struct Redis {
    child: Child,
    pub port: u16,
    pub password: String,
}

/// The folder a variable names, with a Redis server in it; `other` when it isn't set.
pub fn programs(name: &str, other: Option<&str>) -> PathBuf {
    std::env::var_os(name)
        .or_else(|| std::env::var_os(other?))
        .map_or_else(|| panic!("{name} isn't set"), PathBuf::from)
}

impl Redis {
    /// Serves the empty folder `data` on a free port of 127.0.0.1, with a password unless it is
    /// empty.
    pub fn serve(programs: &Path, data: &Path, password: &str) -> Self {
        let exe = std::env::consts::EXE_SUFFIX;
        // Under its own name first: that is how `kiln migrate scan` knows another tool's.
        let server = ["redis-server", "kiln-redis"]
            .map(|name| programs.join(format!("{name}{exe}")))
            .into_iter()
            .find(|p| p.is_file())
            .unwrap_or_else(|| panic!("no redis-server in {}", programs.display()));
        std::fs::create_dir_all(data).unwrap();
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut command = Command::new(server);
        command
            // It reads a full path as one of its own kind: it runs in its folder instead.
            .current_dir(data)
            .args(["--bind", "127.0.0.1", "--save", ""])
            .args(["--port", &port.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if !password.is_empty() {
            command.args(["--requirepass", password]);
        }
        let server = Self {
            child: command.spawn().unwrap(),
            port,
            password: password.to_owned(),
        };
        let deadline = Instant::now() + Duration::from_secs(30);
        while Connection::open(port, "", password).is_err() {
            assert!(Instant::now() < deadline, "the test's Redis never answered");
            std::thread::sleep(Duration::from_millis(50));
        }
        server
    }

    pub fn open(&self) -> Connection {
        Connection::open(self.port, "", &self.password).unwrap()
    }

    /// Runs commands, a line each and words apart by a space, in the database `number`.
    #[allow(dead_code)] // not each test file uses it
    pub fn run(&self, number: u32, commands: &str) -> Vec<Reply> {
        let mut connection = self.open();
        connection
            .ask(&[b"SELECT", number.to_string().as_bytes()])
            .unwrap();
        commands
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(|line| {
                let words: Vec<&[u8]> = line.split(' ').map(str::as_bytes).collect();
                connection
                    .ask(&words)
                    .unwrap_or_else(|e| panic!("{line}: {e}"))
            })
            .collect()
    }

    #[allow(dead_code)]
    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Redis {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
