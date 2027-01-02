//! Starting, updating and stopping the supervisor from the CLI ([ADR 0014] §1–2, §10–11).
//!
//! [ADR 0014]: ../../../docs/adr/0014-php-cgi-supervisor.md

use std::fmt::Write as _;
use std::fs;
use std::io;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use kiln_sys::background::{self, PidFile, ProcStatus, Started};

use crate::pools::Pools;

pub const POOLS_FILE: &str = "pools.json";
pub const PID_FILE: &str = "supervisor.pid";
pub const LOG_FILE: &str = "supervisor.log";
/// Each worker's state, written by the supervisor when it changes.
pub const STATUS_FILE: &str = "status.json";
pub const ERRORS_FILE: &str = "php-errors.log";
pub const EXE_NAME: &str = if cfg!(windows) {
    "kiln-supervisor.exe"
} else {
    "kiln-supervisor"
};

/// How long PHP workers get to start listening.
pub const READY_TIMEOUT: Duration = Duration::from_secs(15);
/// How long the PHP supervisor gets to stop its workers and exit.
const STOP_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a supervisor of programs gets: each program may take its stop command, a wait
/// and SIGTERM, about 30 s, before it is killed.
pub const PROGRAM_STOP_TIMEOUT: Duration = Duration::from_secs(45);

#[derive(Debug, thiserror::Error)]
pub enum SupervisorError {
    #[error("{context}: {source}")]
    Io { context: String, source: io::Error },
    #[error("{} is missing; build or install kiln-supervisor next to kiln", .0.display())]
    MissingBinary(PathBuf),
    #[error("the supervisor exited during start-up:\n{0}")]
    Exited(String),
    #[error("{what} didn't start listening within {seconds} s:\n{log}")]
    NotReady {
        what: &'static str,
        seconds: u64,
        log: String,
    },
}

fn io_err(context: impl Into<String>) -> impl FnOnce(io::Error) -> SupervisorError {
    let context = context.into();
    move |source| SupervisorError::Io { context, source }
}

/// A turn to start `what`, which there is none of while Kiln is being stopped (ADR 0117).
fn to_start(what: &str) -> Result<kiln_sys::stopping::Starting, SupervisorError> {
    kiln_sys::stopping::to_start().map_err(io_err(format!("cannot start {what}")))
}

/// `kiln-supervisor` next to the running executable.
pub fn default_exe() -> io::Result<PathBuf> {
    let me = std::env::current_exe()?;
    Ok(me.with_file_name(EXE_NAME))
}

/// The supervisor of one run directory.
#[derive(Debug, Clone)]
pub struct SupervisorHandle {
    exe: PathBuf,
    dir: PathBuf,
    /// What it runs, for messages: "PHP workers" or "services".
    what: &'static str,
    ready_timeout: Duration,
    stop_timeout: Duration,
    /// Started without administrator rights (ADR 0040 §3): services are, PHP workers aren't.
    without_admin: bool,
}

impl SupervisorHandle {
    /// The PHP supervisor of `dir`.
    #[must_use]
    pub fn new(exe: PathBuf, dir: PathBuf) -> Self {
        Self {
            exe,
            dir,
            what: "PHP workers",
            ready_timeout: READY_TIMEOUT,
            stop_timeout: STOP_TIMEOUT,
            without_admin: false,
        }
    }

    /// A supervisor of programs, such as services ([ADR 0036] §1): `what` names them in
    /// messages, and they get `ready_timeout` to start listening.
    ///
    /// [ADR 0036]: ../../../docs/adr/0036-service-framework.md
    #[must_use]
    pub fn for_programs(
        exe: PathBuf,
        dir: PathBuf,
        what: &'static str,
        ready_timeout: Duration,
    ) -> Self {
        Self {
            exe,
            dir,
            what,
            ready_timeout,
            stop_timeout: PROGRAM_STOP_TIMEOUT,
            without_admin: true,
        }
    }

    #[must_use]
    pub fn pools_path(&self) -> PathBuf {
        self.dir.join(POOLS_FILE)
    }

    #[must_use]
    pub fn status_path(&self) -> PathBuf {
        self.dir.join(STATUS_FILE)
    }

    /// Each worker's state as the supervisor last wrote it; `None` from a supervisor too old
    /// to write it (or not started yet). None of them when the supervisor isn't running: a
    /// status left by one that died (a reboot, a kill) says nothing about now.
    pub fn workers(&self) -> io::Result<Option<Vec<crate::WorkerState>>> {
        if !matches!(self.status()?, ProcStatus::Running { .. }) {
            return Ok(Some(Vec::new()));
        }
        match std::fs::read(self.status_path()) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    #[must_use]
    pub fn log_path(&self) -> PathBuf {
        self.dir.join(LOG_FILE)
    }

    #[must_use]
    pub fn errors_path(&self) -> PathBuf {
        self.dir.join(ERRORS_FILE)
    }

    fn pid_file(&self) -> PidFile {
        PidFile::new(self.dir.join(PID_FILE), self.exe.clone())
    }

    /// This supervisor as whichever copy of Kiln started it, for stopping it (ADR 0093 §4):
    /// see [`PidFile::of_any_copy`].
    #[must_use]
    pub fn of_any_copy(self) -> Self {
        let exe = self.pid_file().of_any_copy().exe().to_owned();
        Self { exe, ..self }
    }

    pub fn status(&self) -> io::Result<ProcStatus> {
        self.pid_file().status()
    }

    /// The pools the supervisor is working towards, if it has any.
    pub fn pools(&self) -> io::Result<Option<Pools>> {
        Pools::read(&self.pools_path())
    }

    /// Starts the supervisor (or updates a running one) and waits until every worker in
    /// `pools` accepts connections. Returns the supervisor's PID.
    pub fn start(&self, pools: &Pools) -> Result<u32, SupervisorError> {
        let _turn = to_start(self.what)?;
        if let ProcStatus::Running { pid } = self
            .status()
            .map_err(io_err("cannot read supervisor.pid"))?
        {
            self.hand_over(pools)?;
            return Ok(pid);
        }
        if !self.exe.is_file() {
            return Err(SupervisorError::MissingBinary(self.exe.clone()));
        }
        background::create_private_dir(&self.dir)
            .map_err(io_err(format!("cannot create {}", self.dir.display())))?;
        // Its own logs, bounded as it starts, while nothing writes to them (ADR 0092 §1).
        for log in [self.log_path(), self.errors_path()] {
            let _ = crate::logfile::rotate_if_over(&log, crate::logfile::LIMIT);
        }
        let log_start = fs::metadata(self.log_path()).map_or(0, |m| m.len());
        pools
            .write(&self.pools_path())
            .map_err(io_err("cannot write pools.json"))?;
        let mut command = Command::new(&self.exe);
        command
            .arg("--dir")
            .arg(&self.dir)
            .current_dir(&self.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let spawned = if self.without_admin {
            background::spawn_background_without_admin(&mut command)
        } else {
            background::spawn_background(&mut command).map(Started::Child)
        };
        let mut child = spawned.map_err(io_err(format!("cannot start {}", self.exe.display())))?;
        let pid = child.id();
        self.pid_file()
            .write(pid)
            .map_err(io_err("cannot record the supervisor's PID"))?;
        if let Err(e) = self.wait_ready(pools, Some(&mut child), log_start) {
            let _ = self.stop();
            return Err(e);
        }
        Ok(pid)
    }

    /// Hands the supervisor new pools and waits until all of their workers are listening.
    pub fn update(&self, pools: &Pools) -> Result<(), SupervisorError> {
        let _turn = to_start(self.what)?;
        self.hand_over(pools)
    }

    fn hand_over(&self, pools: &Pools) -> Result<(), SupervisorError> {
        let log_start = fs::metadata(self.log_path()).map_or(0, |m| m.len());
        pools
            .write(&self.pools_path())
            .map_err(io_err("cannot write pools.json"))?;
        self.wait_ready(pools, None, log_start)
    }

    fn wait_ready(
        &self,
        pools: &Pools,
        mut child: Option<&mut Started>,
        log_start: u64,
    ) -> Result<(), SupervisorError> {
        let deadline = Instant::now() + self.ready_timeout;
        loop {
            if let Some(child) = child.as_deref_mut()
                && let Some(status) = child.exited()
            {
                return Err(SupervisorError::Exited(format!(
                    "{status}\n{}",
                    self.recent_log(log_start, pools)
                )));
            }
            let ready = pools
                .ready_addresses()
                .iter()
                .all(|addr| TcpStream::connect_timeout(addr, Duration::from_millis(200)).is_ok());
            if ready {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(SupervisorError::NotReady {
                    what: self.what,
                    seconds: self.ready_timeout.as_secs(),
                    log: self.recent_log(log_start, pools),
                });
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Stops the supervisor and its workers: gracefully by removing `pools.json`, by
    /// terminating the (verified) process only if it doesn't exit in time.
    pub fn stop(&self) -> io::Result<Option<u32>> {
        let status = self.status()?;
        match fs::remove_file(self.pools_path()) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let ProcStatus::Running { pid } = status else {
            self.pid_file().remove()?;
            return Ok(None);
        };
        let exited =
            background::wait_until(|| !background::is_ours(pid, &self.exe), self.stop_timeout);
        if !exited {
            background::terminate(pid, &self.exe, self.stop_timeout)?;
        }
        self.pid_file().remove()?;
        Ok(Some(pid))
    }

    /// Supervisor log lines written after byte `offset`, plus the tails of `php-errors.log`
    /// and of each program's own log in `pools`.
    fn recent_log(&self, offset: u64, pools: &Pools) -> String {
        let tail = |path: &Path, from: u64, lines: usize| {
            fs::read(path)
                .ok()
                .and_then(|b| b.get(usize::try_from(from).ok()?..).map(<[u8]>::to_vec))
                .map(|b| {
                    let text = String::from_utf8_lossy(&b).into_owned();
                    let all: Vec<&str> = text.lines().collect();
                    all[all.len().saturating_sub(lines)..].join("\n")
                })
                .unwrap_or_default()
        };
        let mut text = tail(&self.log_path(), offset, 10);
        let errors = tail(&self.errors_path(), 0, 5);
        if !errors.is_empty() {
            text.push_str("\nphp-errors.log:\n");
            text.push_str(&errors);
        }
        for pool in &pools.pools {
            let Some(spec) = &pool.program_spec else {
                continue;
            };
            let lines = tail(&spec.log, 0, 8);
            if !lines.is_empty() {
                let _ = write!(text, "\n{}:\n{lines}", pool.id);
            }
        }
        text
    }
}
