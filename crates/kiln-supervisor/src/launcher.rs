//! Starting real workers: php-cgi processes ([ADR 0014] §3–5), PHP-FPM masters
//! ([ADR 0022]) and other programs, such as service instances ([ADR 0036]).
//!
//! [ADR 0014]: ../../../docs/adr/0014-php-cgi-supervisor.md
//! [ADR 0022]: ../../../docs/adr/0022-linux-php-runtimes-and-fpm.md
//! [ADR 0036]: ../../../docs/adr/0036-service-framework.md

use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread::JoinHandle;

use crate::logfile::{self, RotatingLog};
use crate::pools::{PoolKind, PoolSpec, StopSignal, WorkerSpec};
use crate::reconcile::{Launcher, Worker};

/// Starts `php-cgi -b 127.0.0.1:<port> -c <php.ini>` with the worker's recycle limit. On
/// Windows every worker joins a kill-on-close job held by this launcher, so workers can't
/// outlive the supervisor.
#[derive(Debug)]
pub struct PhpCgiLauncher {
    /// Every PHP's errors. They come through pipes, so the log is rotated while they run.
    errors: RotatingLog,
    #[cfg(windows)]
    job: kiln_sys::win::KillOnCloseJob,
}

impl PhpCgiLauncher {
    /// Worker stderr (PHP start-up errors) is appended to `error_log`.
    pub fn new(error_log: &Path) -> io::Result<Self> {
        Ok(Self {
            errors: RotatingLog::open(error_log)?,
            #[cfg(windows)]
            job: kiln_sys::win::KillOnCloseJob::new()?,
        })
    }
}

impl PhpCgiLauncher {
    /// `php-fpm --nodaemonize --fpm-config <conf> -c <php.ini>` ([ADR 0022] §5–6): one master
    /// on the pool's port, managing its own children. On Linux it gets SIGTERM if the
    /// supervisor dies, and shuts its children down with it.
    ///
    /// [ADR 0022]: ../../../docs/adr/0022-linux-php-runtimes-and-fpm.md
    fn launch_fpm(&self, pool: &PoolSpec) -> io::Result<Box<dyn Worker>> {
        let config = pool.fpm_config.as_ref().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "an FPM pool needs fpm_config")
        })?;
        let mut command = Command::new(&pool.program);
        command
            .arg("--nodaemonize")
            .arg("--fpm-config")
            .arg(config)
            .arg("-c")
            .arg(&pool.ini)
            .current_dir(pool.program.parent().unwrap_or_else(|| Path::new(".")))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(target_os = "linux")]
        kiln_sys::linux::terminate_with_parent(&mut command);
        let mut child = command.spawn()?;
        let _ = pump_output(&mut child, &self.errors);
        Ok(Box::new(FpmMaster(child)))
    }
}

/// `kiln-supervisor --console-of <pid>`: not a supervisor, but the companion of one app
/// ([`touch_console`]).
#[cfg(windows)]
pub const CONSOLE_OF: &str = "--console-of";

/// Starts what keeps an app's console awake ([`kiln_sys::win::keep_console_awake`]), so a reloader's
/// Ctrl+C reaches its worker (I-171). It is in the app's job, and ends with it.
#[cfg(windows)]
fn touch_console(app: &Child, tree: &kiln_sys::win::KillOnCloseJob) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    // No console of its own: it is to use the app's.
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    let mut companion = Command::new(std::env::current_exe()?)
        .args([CONSOLE_OF, &app.id().to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(DETACHED_PROCESS)
        .spawn()?;
    // Never one that could outlive the app.
    if let Err(e) = tree.assign(&companion) {
        let _ = companion.kill();
        let _ = companion.wait();
        return Err(e);
    }
    Ok(())
}

impl PhpCgiLauncher {
    /// Any other program ([ADR 0036] §1), such as a service instance: its own arguments,
    /// environment and working folder, its output read from pipes and appended to its own
    /// log, which is rotated as it grows ([ADR 0092] §1). It joins the
    /// same kill-on-close job as php-cgi on Windows, and gets SIGTERM if the supervisor dies
    /// on Linux.
    ///
    /// [ADR 0036]: ../../../docs/adr/0036-service-framework.md
    /// [ADR 0092]: ../../../docs/adr/0092-process-logs-and-folders.md
    #[cfg_attr(not(windows), allow(clippy::unused_self))] // the job exists on Windows only
    fn launch_program(&self, pool: &PoolSpec) -> io::Result<Box<dyn Worker>> {
        let spec = pool.program_spec.clone().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "a program needs program_spec")
        })?;
        if let Some(folder) = spec.log.parent() {
            std::fs::create_dir_all(folder)?;
        }
        // Opened for each run, so a log removed with its instance is made afresh.
        let log = RotatingLog::open(&spec.log)?;
        let cwd = spec
            .cwd
            .clone()
            .or_else(|| pool.program.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| ".".into());
        let mut command = Command::new(&pool.program);
        command
            .args(&spec.args)
            .envs(&spec.env)
            .current_dir(&cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        #[cfg(target_os = "linux")]
        kiln_sys::linux::terminate_with_parent(&mut command);
        // Reloaders tell their worker with Ctrl+C that it is to make room (uvicorn): one that
        // ignores it would never be replaced (I-171). The app has a console of its own, so none of
        // it gets here.
        #[cfg(windows)]
        if spec.app {
            kiln_sys::win::heed_ctrl_c()?;
        }
        // What `go run` or npm starts goes with it: on Windows by the job below.
        #[cfg(unix)]
        if spec.app {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command.spawn()?;
        let pumps = pump_output(&mut child, &log);
        #[cfg(windows)]
        if let Err(e) = self.job.assign(&child) {
            let mut child = child;
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
        // Its own job too, nested in the supervisor's, so stopping it ends what it started
        // (a queue worker's job processes, Vite's helpers) and not only itself ([ADR 0060]
        // §3). Without one, it still ends with the supervisor.
        //
        // [ADR 0060]: ../../../docs/adr/0060-dev-processes.md
        #[cfg(windows)]
        let tree = kiln_sys::win::KillOnCloseJob::new()
            .ok()
            .filter(|job| job.assign(&child).is_ok());
        // Without it the app runs all the same; its reloader may not.
        #[cfg(windows)]
        if spec.app
            && let Some(tree) = &tree
        {
            let _ = touch_console(&child, tree);
        }
        Ok(Box::new(ProgramWorker {
            child,
            spec,
            cwd,
            log,
            pumps,
            asked: false,
            #[cfg(windows)]
            tree,
        }))
    }
}

/// The name of the `OPcache` a pool's workers share (I-157). On Windows every PHP of one version that
/// one user runs shares a cache unless told otherwise, and it only works for those loaded at the same
/// place: beside Herd's PHP of the same version, or another copy of Kiln, none of Kiln's would
/// start. PHP looks at the first 20 letters.
fn cache_id(pool: &PoolSpec) -> String {
    use std::hash::{Hash, Hasher};
    // Its `php.ini` too: the debug and recording workers have settings of their own.
    let mut hasher = std::hash::DefaultHasher::new();
    for path in [&pool.program, &pool.ini] {
        path.to_string_lossy().to_lowercase().hash(&mut hasher);
    }
    format!("kiln{:016x}", hasher.finish())
}

/// Whether the `php.ini` itself says how soon `OPcache` sees that a file changed: the user's choice.
fn decides_freshness(ini: &str) -> bool {
    ini.lines().any(|line| {
        line.split_once('=').is_some_and(|(key, _)| {
            matches!(
                key.trim(),
                "opcache.revalidate_freq" | "opcache.validate_timestamps"
            )
        })
    })
}

impl Launcher for PhpCgiLauncher {
    fn launch(&mut self, pool: &PoolSpec, worker: &WorkerSpec) -> io::Result<Box<dyn Worker>> {
        match pool.kind {
            PoolKind::Fpm => return self.launch_fpm(pool),
            PoolKind::Program => return self.launch_program(pool),
            PoolKind::Cgi => {}
        }
        let mut command = Command::new(&pool.program);
        command
            .arg("-d")
            .arg(format!("opcache.cache_id={}", cache_id(pool)));
        // An edit shows on the next request, not up to two seconds later (I-158).
        let ini = std::fs::read_to_string(&pool.ini).unwrap_or_default();
        if !decides_freshness(&ini) {
            command.args(["-d", "opcache.revalidate_freq=0"]);
        }
        command
            .arg("-b")
            .arg(format!("127.0.0.1:{}", worker.port))
            .arg("-c")
            .arg(&pool.ini)
            .env("PHP_FCGI_MAX_REQUESTS", worker.max_requests.to_string())
            .current_dir(pool.program.parent().unwrap_or_else(|| Path::new(".")))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn()?;
        let errors = pump_output(&mut child, &self.errors);
        #[cfg(windows)]
        if let Err(e) = self.job.assign(&child) {
            // Never run a worker that could outlive the supervisor.
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
        Ok(Box::new(ChildWorker { child, errors }))
    }
}

struct ChildWorker {
    child: Child,
    /// What copies its errors into their log.
    errors: Vec<JoinHandle<()>>,
}

/// How long a PHP's last words get to reach their log: others wait to be looked after, and something
/// it started may hold its pipe open for as long as it likes.
const ERRORS_DRAIN: std::time::Duration = std::time::Duration::from_millis(100);

impl Worker for ChildWorker {
    fn exit_status(&mut self) -> Option<bool> {
        let ended = match self.child.try_wait() {
            Ok(None) => return None,
            Ok(Some(status)) => status.success(),
            // The handle is unusable: treat the worker as gone, and as a failure.
            Err(_) => false,
        };
        // Why it failed is there by the time somebody is told that it did.
        if !ended {
            logfile::drain(&mut self.errors, ERRORS_DRAIN);
        }
        Some(ended)
    }

    fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A PHP-FPM master. Killing it outright would leave its children serving on, so it is
/// asked to stop (SIGTERM, which FPM passes on to its children) and only killed if it hasn't
/// exited within [`FPM_STOP_TIMEOUT`].
struct FpmMaster(Child);

/// How long a PHP-FPM master gets to stop its children and exit.
const FPM_STOP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

impl Worker for FpmMaster {
    fn exit_status(&mut self) -> Option<bool> {
        match self.0.try_wait() {
            Ok(None) => None,
            Ok(Some(status)) => Some(status.success()),
            Err(_) => Some(false),
        }
    }

    fn stop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(None)) {
            return;
        }
        if ask_to_terminate(&self.0) && exits_within(&mut self.0, FPM_STOP_TIMEOUT) {
            return;
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Sends SIGTERM through `kill`, like `kiln-sys::background`: no signal code of our own outside
/// kiln-sys. Returns whether it was sent. Not available on Windows.
fn ask_to_terminate(child: &Child) -> bool {
    if cfg!(windows) {
        return false;
    }
    Command::new("kill")
        .arg("-TERM")
        .arg(child.id().to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Sends `signal` to the process group `leader` leads (see [`ask_to_terminate`]).
#[cfg(unix)]
fn signal_group(signal: &str, leader: u32) -> bool {
    Command::new("kill")
        .args([signal, "--", &format!("-{leader}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Whether `child` exits within `timeout`.
fn exits_within(child: &mut Child, timeout: std::time::Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    while std::time::Instant::now() < deadline {
        if !matches!(child.try_wait(), Ok(None)) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    false
}

/// A program ([ADR 0036] §1). Stopping it runs its stop command first (a database's own
/// shutdown), then waits; on Linux it is then asked to terminate; only if it still runs is
/// it killed, since killing a database can cost it data.
///
/// [ADR 0036]: ../../../docs/adr/0036-service-framework.md
struct ProgramWorker {
    child: Child,
    spec: crate::pools::ProgramSpec,
    cwd: std::path::PathBuf,
    /// Its log, shared with its stop command.
    log: RotatingLog,
    /// The threads copying its output into the log.
    pumps: Vec<JoinHandle<()>>,
    /// Asked to stop by its [`StopSignal`]: it is only waited for.
    asked: bool,
    /// Its process tree: closed after it stops, ending anything it left running.
    #[cfg(windows)]
    tree: Option<kiln_sys::win::KillOnCloseJob>,
}

/// How long a stopped program's last output gets to reach its log.
const OUTPUT_DRAIN: std::time::Duration = std::time::Duration::from_secs(2);

/// How long a program gets to exit after each way of asking it to.
const PROGRAM_STOP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// The same for a project's own app (ADR 0102).
const APP_STOP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

/// The same once the Windows session is ending, for a stop command, which Windows most likely
/// won't start.
const LATE_STOP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

/// Asks the program with `pid` to stop.
fn send(signal: &StopSignal, pid: u32) -> io::Result<()> {
    match signal {
        StopSignal::Event(names) => {
            let mut result = Err(io::ErrorKind::NotFound.into());
            for name in names {
                result = kiln_sys::session::set_event(&name.replace("{pid}", &pid.to_string()));
                if result.is_ok() {
                    break;
                }
            }
            result
        }
        StopSignal::Line { port, text } => {
            let address = (std::net::Ipv4Addr::LOCALHOST, *port).into();
            let mut stream = std::net::TcpStream::connect_timeout(
                &address,
                std::time::Duration::from_millis(500),
            )?;
            stream.write_all(text.as_bytes())?;
            stream.write_all(b"\r\n")
        }
        StopSignal::PostgresPipe => {
            // What pg_ctl sends for a fast shutdown: SIGINT's number, answered with itself.
            const SIGINT: u8 = 2;
            let mut pipe = OpenOptions::new()
                .read(true)
                .write(true)
                .open(format!(r"\\.\pipe\pgsignal_{pid}"))?;
            pipe.write_all(&[SIGINT])?;
            pipe.read_exact(&mut [0])
        }
    }
}

impl Worker for ProgramWorker {
    fn exit_status(&mut self) -> Option<bool> {
        let ended = match self.child.try_wait() {
            Ok(None) => return None,
            Ok(Some(status)) => status.success(),
            Err(_) => false,
        };
        self.end_what_it_started();
        Some(ended)
    }

    fn pid(&self) -> Option<u32> {
        Some(self.child.id())
    }

    fn ask_to_stop(&mut self) -> bool {
        self.asked = self
            .spec
            .stop_signal
            .as_ref()
            .is_some_and(|signal| send(signal, self.child.id()).is_ok());
        self.asked
    }

    fn stop(&mut self) {
        self.stop_program();
        self.end_what_it_started();
        // Its last lines (a database's shutdown) are still in the pipes.
        logfile::drain(&mut self.pumps, OUTPUT_DRAIN);
    }
}

impl ProgramWorker {
    /// Once it has ended: what it started and left running, which could still hold its port.
    fn end_what_it_started(&mut self) {
        #[cfg(windows)]
        {
            self.tree = None;
        }
        #[cfg(unix)]
        if self.spec.app {
            signal_group("-KILL", self.child.id());
        }
    }

    /// Asks the program to stop (its stop command, then SIGTERM where there is one), and
    /// kills it if it doesn't.
    fn stop_program(&mut self) {
        if !matches!(self.child.try_wait(), Ok(None)) {
            return;
        }
        if self.asked && exits_within(&mut self.child, PROGRAM_STOP_TIMEOUT) {
            return;
        }
        let patience = if kiln_sys::session::ending() {
            LATE_STOP_TIMEOUT
        } else {
            PROGRAM_STOP_TIMEOUT
        };
        if let Some((program, args)) = self
            .spec
            .stop_command
            .as_ref()
            .and_then(|c| c.split_first())
        {
            let mut command = Command::new(program);
            command
                .args(args)
                .envs(&self.spec.env)
                .current_dir(&self.cwd)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                command.creation_flags(CREATE_NO_WINDOW);
            }
            match command.spawn() {
                Ok(mut stopper) => {
                    let mut pumps = pump_output(&mut stopper, &self.log);
                    if !exits_within(&mut stopper, patience) {
                        let _ = stopper.kill();
                        let _ = stopper.wait();
                    }
                    logfile::drain(&mut pumps, OUTPUT_DRAIN);
                    if exits_within(&mut self.child, patience) {
                        return;
                    }
                }
                // Not known otherwise: a database that is ended hard may have to repair its files.
                Err(e) => self.log.append(
                    format!("[kiln] its stop command can't be started, so it is ended without it: {program}: {e}\n")
                        .as_bytes(),
                ),
            }
        }
        // A project's app with all it started: `go run` wouldn't pass it on.
        #[cfg(unix)]
        let asked = if self.spec.app {
            signal_group("-TERM", self.child.id())
        } else {
            ask_to_terminate(&self.child)
        };
        #[cfg(not(unix))]
        let asked = ask_to_terminate(&self.child);
        // An app has nothing to flush, and the others wait for whoever is being stopped.
        let patience = if self.spec.app {
            APP_STOP_TIMEOUT
        } else {
            PROGRAM_STOP_TIMEOUT
        };
        if asked && exits_within(&mut self.child, patience) {
            return;
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Copies a child's stdout and stderr into its log, each on a thread of its own, until the
/// child (and anything it started that kept them) closes them.
fn pump_output(child: &mut Child, log: &RotatingLog) -> Vec<JoinHandle<()>> {
    let out = child.stdout.take().and_then(|out| log.pump(out));
    let err = child.stderr.take().and_then(|err| log.pump(err));
    out.into_iter().chain(err).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    use crate::pools::ProgramSpec;

    #[test]
    fn a_php_ini_that_says_how_soon_an_edit_counts_is_left_alone() {
        assert!(!decides_freshness(
            "memory_limit=1G\n;opcache.revalidate_freq=2\n"
        ));
        assert!(decides_freshness("opcache.revalidate_freq = 2\r\n"));
        assert!(decides_freshness("opcache.validate_timestamps=0"));
    }

    #[test]
    fn each_php_has_a_cache_of_its_own_and_its_workers_share_it() {
        let pool = |program: &str, ini: &str| {
            PoolSpec::new("8.5.14".into(), program.into(), ini.into(), &[1, 2], 0)
        };
        let ours = cache_id(&pool("C:/Kiln/php-cgi.exe", "C:/Kiln/php.ini"));
        assert_eq!(
            ours,
            cache_id(&pool("c:/kiln/PHP-CGI.exe", "C:/Kiln/php.ini"))
        );
        assert_eq!(ours.len(), 20, "PHP cuts a longer one off");
        for other in [
            pool("D:/copy/php-cgi.exe", "C:/Kiln/php.ini"),
            pool("C:/Kiln/php-cgi.exe", "C:/Kiln/record.ini"),
        ] {
            assert_ne!(cache_id(&other), ours);
        }
    }

    /// A shell that runs `script`: `cmd /c` on Windows, `sh -c` elsewhere.
    fn shell(script: &str) -> (PathBuf, Vec<String>) {
        if cfg!(windows) {
            (
                "cmd.exe".into(),
                vec!["/d".into(), "/c".into(), script.into()],
            )
        } else {
            ("/bin/sh".into(), vec!["-c".into(), script.into()])
        }
    }

    fn wait_for(path: &Path, text: &str) -> String {
        for _ in 0..100 {
            let got = std::fs::read_to_string(path).unwrap_or_default();
            if got.contains(text) {
                return got;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        std::fs::read_to_string(path).unwrap_or_default()
    }

    #[test]
    fn a_programs_stdout_and_stderr_reach_its_log_through_pipes() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("queue-shop").join("queue-shop.log");
        let mut launcher = PhpCgiLauncher::new(&dir.path().join("php-errors.log")).unwrap();
        let (program, args) = shell("echo processed && echo failed 1>&2");
        let pool = PoolSpec {
            id: "queue-shop".into(),
            kind: PoolKind::Program,
            program,
            ini: PathBuf::new(),
            fpm_config: None,
            program_spec: Some(ProgramSpec {
                args,
                cwd: Some(dir.path().to_path_buf()),
                log: log.clone(),
                ..ProgramSpec::default()
            }),
            workers: vec![WorkerSpec {
                port: 0,
                max_requests: 0,
            }],
        };
        let mut worker = launcher.launch(&pool, &pool.workers[0]).unwrap();
        let text = wait_for(&log, "failed");
        assert!(text.contains("processed"), "{text}");
        assert!(text.contains("failed"), "{text}");
        worker.stop();

        // Removed with its instance and added again: the new run writes a new log.
        std::fs::remove_dir_all(log.parent().unwrap()).unwrap();
        let mut worker = launcher.launch(&pool, &pool.workers[0]).unwrap();
        let text = wait_for(&log, "failed");
        assert!(text.contains("processed"), "{text}");
        worker.stop();
    }

    /// It was rotated only when the supervisor started, and grew without limit while it ran (I-199).
    #[test]
    fn phps_errors_are_bounded_while_it_runs() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("php-errors.log");
        let mut launcher = PhpCgiLauncher::new(&log).unwrap();
        launcher.errors = RotatingLog::with_limit(&log, 4096).unwrap();
        // Stands in for a php-cgi that never stops complaining. It gets `-b` and the rest as well.
        let noisy = dir
            .path()
            .join(if cfg!(windows) { "noisy.cmd" } else { "noisy" });
        let text = if cfg!(windows) {
            "@for /L %%n in (1,1,400) do @echo PHP Warning: number %%n of a great many lines 1>&2\r\n@ping -n 60 127.0.0.1 >nul\r\n"
        } else {
            "#!/bin/sh\nn=1\nwhile [ $n -le 400 ]; do echo \"PHP Warning: number $n of a great many lines\" 1>&2; n=$((n+1)); done\nsleep 60\n"
        };
        std::fs::write(&noisy, text).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&noisy, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let pool = PoolSpec {
            id: "8.5.1".into(),
            kind: PoolKind::Cgi,
            program: noisy,
            ini: PathBuf::new(),
            fpm_config: None,
            program_spec: None,
            workers: vec![WorkerSpec {
                port: 0,
                max_requests: 0,
            }],
        };
        let mut worker = launcher.launch(&pool, &pool.workers[0]).unwrap();
        wait_for(&log, "number 400 ");
        assert!(worker.exit_status().is_none(), "it still runs");
        for file in [
            log.clone(),
            logfile::older(&log, 1),
            logfile::older(&log, 2),
        ] {
            let bytes = std::fs::metadata(&file).unwrap().len();
            assert!((1..8192).contains(&bytes), "{}: {bytes}", file.display());
        }
        worker.stop();
    }

    /// It was silent, and a database then ended hard with nothing that said why (I-161).
    #[test]
    fn a_stop_command_that_isnt_there_is_said_in_the_log() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("nats.log");
        let mut launcher = PhpCgiLauncher::new(&dir.path().join("php-errors.log")).unwrap();
        let (program, args) = shell(if cfg!(windows) {
            "ping -n 60 127.0.0.1 >nul"
        } else {
            "sleep 60"
        });
        let pool = PoolSpec::program(
            "nats".into(),
            program,
            0,
            ProgramSpec {
                args,
                cwd: Some(dir.path().to_path_buf()),
                log: log.clone(),
                stop_command: Some(vec!["kiln-no-such-program".into(), "quit".into()]),
                ..ProgramSpec::default()
            },
        );
        let mut worker = launcher.launch(&pool, &pool.workers[0]).unwrap();
        worker.stop();
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.contains("stop command can't be started"), "{text}");
        assert!(text.contains("kiln-no-such-program"), "{text}");
    }

    /// What `go run` and npm do: the program Kiln starts is only the parent of the one that
    /// serves. Ended by a stop, or left behind when its parent ends, it never stays.
    #[test]
    fn an_apps_children_end_with_it() {
        for parent_ends in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let log = dir.path().join("app-shop.log");
            let mut launcher = PhpCgiLauncher::new(&dir.path().join("php-errors.log")).unwrap();
            // The child writes for as long as it lives.
            let (program, args) = if cfg!(windows) {
                let rest = if parent_ends {
                    "ping -n 2 127.0.0.1 >nul"
                } else {
                    "ping -n 60 127.0.0.1 >nul"
                };
                shell(&format!("start /b ping -n 60 127.0.0.1 & {rest}"))
            } else {
                let rest = if parent_ends { "sleep 1" } else { "wait" };
                shell(&format!(
                    "(while true; do echo tick; sleep 0.2; done) & {rest}"
                ))
            };
            let pool = PoolSpec::program(
                "app-shop".into(),
                program,
                0,
                ProgramSpec {
                    args,
                    cwd: Some(dir.path().to_path_buf()),
                    log: log.clone(),
                    app: true,
                    ..ProgramSpec::default()
                },
            );
            let mut worker = launcher.launch(&pool, &pool.workers[0]).unwrap();
            let started = std::time::Instant::now();
            let size = || std::fs::metadata(&log).map_or(0, |m| m.len());
            while size() == 0 && started.elapsed().as_secs() < 10 {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            assert!(size() > 0, "the child never wrote");
            if parent_ends {
                while worker.exit_status().is_none() && started.elapsed().as_secs() < 20 {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            } else {
                worker.stop();
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
            let after = size();
            std::thread::sleep(std::time::Duration::from_millis(1500));
            assert_eq!(
                size(),
                after,
                "the child still writes (parent ended: {parent_ends})"
            );
        }
    }

    #[test]
    fn a_line_asks_a_program_to_stop_on_its_port() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let signal = StopSignal::Line {
            port: server.local_addr().unwrap().port(),
            text: "SHUTDOWN".into(),
        };
        send(&signal, 1).unwrap();
        let mut got = String::new();
        server.accept().unwrap().0.read_to_string(&mut got).unwrap();
        assert_eq!(got, "SHUTDOWN\r\n");
        // Not the port just closed: another test can have been given it by now. Port 1 is
        // never handed out.
        let nobody = StopSignal::Line {
            port: 1,
            text: "SHUTDOWN".into(),
        };
        assert!(send(&nobody, 1).is_err(), "nobody there: not asked");
        // Programs that aren't running have made no event and no pipe.
        assert!(send(&StopSignal::Event(vec!["kiln-none{pid}".into()]), 1).is_err());
        assert!(send(&StopSignal::PostgresPipe, 0).is_err());
    }

    #[test]
    fn a_stopped_programs_last_lines_are_in_its_log_when_stop_returns() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("mysql.log");
        let launcher = PhpCgiLauncher::new(&dir.path().join("php-errors.log")).unwrap();
        let (program, args) = shell(if cfg!(windows) {
            "ping -n 3 127.0.0.1 >nul"
        } else {
            "sleep 2"
        });
        let (stopper, stop_args) = shell("echo shutdown complete");
        let pool = PoolSpec {
            id: "mysql".into(),
            kind: PoolKind::Program,
            program,
            ini: PathBuf::new(),
            fpm_config: None,
            program_spec: Some(ProgramSpec {
                args,
                cwd: Some(dir.path().to_path_buf()),
                log: log.clone(),
                stop_command: Some(
                    std::iter::once(stopper.to_string_lossy().into_owned())
                        .chain(stop_args)
                        .collect(),
                ),
                ..ProgramSpec::default()
            }),
            workers: vec![WorkerSpec {
                port: 0,
                max_requests: 0,
            }],
        };
        let mut worker = launcher.launch_program(&pool).unwrap();
        worker.stop();
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.contains("shutdown complete"), "{text:?}");
    }
}
