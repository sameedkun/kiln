//! What `kilnd` does ([ADR 0026] §2, §5): answers the API, keeps the web stack running, and
//! logs to a rotating file. Changes are made by running the `kiln` program next to it, so
//! there is one implementation of each operation and the CLI's change lock applies.
//!
//! [ADR 0026]: ../../../docs/adr/0026-kilnd-daemon-and-local-api.md

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use kiln_sys::background::ProcStatus;
use serde_json::{Value, json};

use crate::allow::{self, Mode};
use crate::jobs::{self, Jobs};
use crate::proto::{API_VERSION, Hello, RpcError};
use crate::server::{Events, Handler};

/// Rotate the log at this size, keeping this many old files.
const LOG_LIMIT: u64 = 5 * 1024 * 1024;
const LOG_KEEP: u32 = 3;

/// How long a read method's `kiln --json` may take ([ADR 0053] §4).
///
/// [ADR 0053]: ../../../docs/adr/0053-api-v2-and-json-output.md
const READ_LIMIT: Duration = Duration::from_secs(120);
/// How long a job may take: long enough for the largest download on a slow line.
const JOB_LIMIT: Duration = Duration::from_hours(2);
/// Copying and loading databases takes as long as they are big, and stopping it half way helps nobody.
const COPY_LIMIT: Duration = Duration::from_hours(24);

/// Where the daemon's files are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// Kiln's local data folder (`%LOCALAPPDATA%\Kiln`, `~/.local/share/kiln`).
    pub local: PathBuf,
    /// The API socket.
    pub socket: PathBuf,
    /// Held while a daemon runs, so there is only ever one.
    pub lock: PathBuf,
    pub log: PathBuf,
    /// Kiln's CA (`<state>/ca`).
    pub ca: PathBuf,
    /// Kiln's state folder, with its database.
    pub state: PathBuf,
}

impl Paths {
    #[must_use]
    pub fn new(local: &Path, state: &Path) -> Self {
        Self {
            local: local.to_path_buf(),
            socket: local.join("kilnd.sock"),
            lock: state.join("kilnd.lock"),
            log: local.join("logs").join("kilnd.log"),
            ca: state.join("ca"),
            state: state.to_path_buf(),
        }
    }

    /// The user's real folders, or `None` without a home directory.
    #[must_use]
    pub fn for_user() -> Option<Self> {
        Some(Self::new(
            &kiln_state::default_local_dir()?,
            &kiln_state::default_state_dir()?,
        ))
    }
}

/// The daemon's program file next to `kiln` (`kilnd.exe` on Windows).
pub const EXE_NAME: &str = if cfg!(windows) { "kilnd.exe" } else { "kilnd" };
const KILN_EXE: &str = if cfg!(windows) { "kiln.exe" } else { "kiln" };

/// How often `kiln shims refresh` is tried again when one was in use.
const SHIMS_EVERY: Duration = Duration::from_mins(5);

/// What the notifier remembers of the state from one look to the next.
#[derive(Debug, Default)]
pub struct StateWatch {
    /// What was wrong the last time, how often in a row, and whether the app was told.
    wrong: Option<String>,
    times: u32,
    said: bool,
    shims_tried: Option<Instant>,
}

/// An append-only log that rotates at [`LOG_LIMIT`].
#[derive(Debug)]
pub struct Log {
    path: PathBuf,
    file: Mutex<Option<File>>,
}

impl Log {
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            file: Mutex::new(None),
        }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Appends a timestamped line. Logging never fails the daemon.
    pub fn line(&self, text: &str) {
        let mut slot = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.is_none() || fs::metadata(&self.path).is_ok_and(|m| m.len() > LOG_LIMIT) {
            *slot = None;
            self.rotate();
            *slot = self.open().ok();
        }
        if let Some(file) = slot.as_mut() {
            let now = time::OffsetDateTime::now_utc();
            let _ = writeln!(file, "{now} {text}");
        }
    }

    fn open(&self) -> io::Result<File> {
        if let Some(dir) = self.path.parent() {
            kiln_sys::background::create_private_dir(dir)?;
        }
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
    }

    fn rotate(&self) {
        if !fs::metadata(&self.path).is_ok_and(|m| m.len() > LOG_LIMIT) {
            return;
        }
        let numbered = |n: u32| self.path.with_extension(format!("log.{n}"));
        let _ = fs::remove_file(numbered(LOG_KEEP));
        for n in (1..LOG_KEEP).rev() {
            let _ = kiln_sys::rename_replace(&numbered(n), &numbered(n + 1));
        }
        let _ = kiln_sys::rename_replace(&self.path, &numbered(1));
    }
}

/// Renew the intermediate when fewer days than this are left: the rule `kiln ca renew` uses.
pub const RENEW_BEFORE_DAYS: i64 = 10;
/// How often the daemon checks the intermediate (and once when it starts).
pub const CA_CHECK_EVERY: Duration = Duration::from_hours(6);

/// A job that runs this long is told when it ends (ADR 0087 §1).
const LONG_JOB: Duration = Duration::from_secs(20);

/// How often kilnd looks for daily snapshots that are due (ADR 0086 §3).
pub const SNAPSHOT_CHECK_EVERY: Duration = Duration::from_hours(1);

/// Whether an intermediate with `days_left` is due for renewal ([ADR 0026] §2, P2-03).
/// Without one there is nothing to renew: `kiln web start` issues the first.
///
/// [ADR 0026]: ../../../docs/adr/0026-kilnd-daemon-and-local-api.md
#[must_use]
pub fn renewal_due(days_left: Option<i64>) -> bool {
    days_left.is_some_and(|days| days < RENEW_BEFORE_DAYS)
}

/// What the watchdog does about the web stack's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repair {
    Nothing,
    /// Caddy exited without `kiln web stop` (a crash or a reboot): `kiln web start`.
    Start,
    /// Caddy runs but the PHP supervisor exited: `kiln web restart`.
    Restart,
}

/// A PID file whose process has gone means it didn't stop through Kiln; a clean stop removes
/// the PID file. Only those are repaired, so a stopped server stays stopped.
#[must_use]
pub fn repair_for(caddy: &ProcStatus, supervisor: &ProcStatus) -> Repair {
    match (caddy, supervisor) {
        (ProcStatus::Stale { .. }, _) => Repair::Start,
        (ProcStatus::Running { .. }, ProcStatus::Stale { .. }) => Repair::Restart,
        _ => Repair::Nothing,
    }
}

/// Whether the services supervisor exited without being stopped through Kiln (a crash or a
/// reboot): a clean stop removes its PID file, so a stale one is the only case to repair.
#[must_use]
pub fn services_need_repair(state: &ProcStatus) -> bool {
    matches!(state, ProcStatus::Stale { .. })
}

/// Waits between repairs: none for the first, then longer each time, reset after a healthy
/// stretch, so a server that crashes at once doesn't restart in a tight loop.
#[derive(Debug, Default)]
pub struct Backoff {
    attempts: usize,
    next: Option<Instant>,
    healthy_since: Option<Instant>,
}

const DELAYS: [u64; 6] = [0, 30, 60, 120, 300, 600];
const HEALTHY_RESET: Duration = Duration::from_mins(10);

impl Backoff {
    /// Whether a repair may run at `now`; if so, it counts as an attempt.
    pub fn try_repair(&mut self, now: Instant) -> bool {
        if self.next.is_some_and(|next| now < next) {
            return false;
        }
        self.healthy_since = None;
        let delay = DELAYS[(self.attempts + 1).min(DELAYS.len() - 1)];
        self.attempts += 1;
        self.next = Some(now + Duration::from_secs(delay));
        true
    }

    /// Records a healthy check; after [`HEALTHY_RESET`] of them the delays start over.
    pub fn healthy(&mut self, now: Instant) {
        let since = *self.healthy_since.get_or_insert(now);
        if now.duration_since(since) >= HEALTHY_RESET {
            self.attempts = 0;
            self.next = None;
        }
    }

    #[must_use]
    pub fn attempts(&self) -> usize {
        self.attempts
    }
}

/// The running daemon: its API methods and its watchdog.
#[derive(Debug)]
pub struct Daemon {
    paths: Paths,
    log: Arc<Log>,
    events: Arc<Events>,
    started: SystemTime,
    shutdown: Mutex<Option<Sender<()>>>,
    repairs: Mutex<Vec<Value>>,
    /// Restarts of the services supervisor ([ADR 0048]).
    ///
    /// [ADR 0048]: ../../../docs/adr/0048-kilnd-and-services.md
    service_repairs: Mutex<Vec<Value>>,
    /// When the intermediate was last checked, and the renewals made since the daemon started.
    ca_checked: Mutex<Option<Instant>>,
    /// When daily snapshots were last looked for, and whether a run is going (ADR 0086 §3).
    snapshots_checked: Mutex<Option<Instant>>,
    snapshots_running: Arc<std::sync::atomic::AtomicBool>,
    shims_running: Arc<std::sync::atomic::AtomicBool>,
    renewals: Mutex<Vec<Value>>,
    /// Jobs started through the API ([ADR 0053] §4).
    ///
    /// [ADR 0053]: ../../../docs/adr/0053-api-v2-and-json-output.md
    jobs: Arc<Jobs>,
    /// Notifications (ADR 0087).
    notices: Arc<crate::notify::Notices>,
    /// The `kiln` program next to the daemon.
    kiln: PathBuf,
    /// The logs `kiln logs` listed, and when: a follow reads every second or so, and the
    /// list changes only when a service or site does ([ADR 0059] §3).
    ///
    /// [ADR 0059]: ../../../docs/adr/0059-log-viewer.md
    log_sources: Mutex<Option<(Instant, LogPaths)>>,
}

/// Each log's id and path.
type LogPaths = Vec<(String, PathBuf)>;

/// How long the list of logs is reused by `logs.tail`.
const LOG_SOURCES_FOR: Duration = Duration::from_secs(10);

impl Daemon {
    #[must_use]
    pub fn new(paths: Paths, log: Arc<Log>, events: Arc<Events>, shutdown: Sender<()>) -> Self {
        let notices = Arc::new(crate::notify::Notices::load(
            paths.state.join(crate::notify::FILE),
        ));
        Self {
            paths,
            log,
            events,
            started: SystemTime::now(),
            shutdown: Mutex::new(Some(shutdown)),
            repairs: Mutex::new(Vec::new()),
            service_repairs: Mutex::new(Vec::new()),
            ca_checked: Mutex::new(None),
            snapshots_checked: Mutex::new(None),
            snapshots_running: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            shims_running: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            renewals: Mutex::new(Vec::new()),
            jobs: Arc::new(Jobs::default()),
            notices,
            log_sources: Mutex::new(None),
            kiln: std::env::current_exe().map_or_else(
                |_| PathBuf::from(KILN_EXE),
                |me| me.with_file_name(KILN_EXE),
            ),
        }
    }

    /// The methods [`Handler::call`] answers, besides `events.subscribe`.
    pub const METHODS: &[&str] = &[
        "kiln.hello",
        "daemon.status",
        "daemon.shutdown",
        "web.status",
        "services.status",
        "service.start",
        "service.stop",
        "service.restart",
        "ca.status",
        "ca.renew",
        "events.subscribe",
        // Version 2 (ADR 0053).
        "sites.list",
        "php.list",
        "php.available",
        "php.extensions",
        "node.list",
        "node.available",
        "services.list",
        "services.catalog",
        "services.definition",
        "history.list",
        "doctor.report",
        "jobs.start",
        "jobs.get",
        "jobs.list",
        "services.logs",
        "env.show",
        "setup.status",
        "settings.get",
        "logs.sources",
        "logs.tail",
        "footprint.get",
        "updates.check",
        "updates.kiln",
        "updates.check_now",
        "requests.get",
        "queries.get",
        "queue.get",
        "services.databases",
        "git.branches",
        "services.snapshots",
        "site.doctor",
        "jobs.stop",
        "site.commands",
        "editor.get",
        "snapshots.settings",
        "notifications.list",
        "notifications.clear",
        "xdebug.status",
        "config.show",
        "config.stage",
        "services.updates",
        "migrate.scan",
        "migrate.sites",
    ];

    /// Days the web server's intermediate certificate has left, or `None` without one.
    /// Reads the certificate only; the CA's key stays locked.
    pub fn intermediate_days_left(&self) -> Result<Option<i64>, String> {
        let ca = kiln_pki::CaStore::new(self.paths.ca.clone(), kiln_pki::default_protector());
        Ok(ca
            .intermediate()
            .map_err(|e| e.to_string())?
            .map(|i| (i.not_after - time::OffsetDateTime::now_utc()).whole_days()))
    }

    /// The renewal timer: every [`CA_CHECK_EVERY`] (and on the first pass), renews the
    /// intermediate through `kiln ca renew` if it is due. A failure, such as a locked keyring,
    /// is logged and published, and tried again at the next check.
    /// Kiln's TLD, as the CLI records it (`tld`), `test` by default.
    #[must_use]
    pub fn tld(&self) -> String {
        kiln_state::StateStore::open_dir(&self.paths.state)
            .ok()
            .and_then(|(store, _)| store.setting("tld").ok().flatten())
            .filter(|t| !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
            .unwrap_or_else(|| "test".to_owned())
            .to_ascii_lowercase()
    }

    /// Whether kilnd answers the TLD's names itself (ADR 0078): Windows' rule is in place.
    #[must_use]
    pub fn wildcard_dns_on(&self) -> bool {
        kiln_state::StateStore::open_dir(&self.paths.state)
            .ok()
            .and_then(|(store, _)| store.setting(crate::dns::ON_KEY).ok().flatten())
            .is_some_and(|v| v == "on")
    }

    /// Writes a line to kilnd's log.
    pub fn log(&self, line: &str) {
        self.log.line(line);
    }

    /// Daily snapshots (ADR 0086 §3): every [`SNAPSHOT_CHECK_EVERY`] while `snapshots.daily` is
    /// on, `kiln db snapshot-due` on a thread of its own, so a slow dump never delays watching.
    pub fn check_snapshots(&self, now: Instant) {
        use std::sync::atomic::Ordering;
        {
            let mut checked = self
                .snapshots_checked
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if checked.is_some_and(|at| now.duration_since(at) < SNAPSHOT_CHECK_EVERY) {
                return;
            }
            *checked = Some(now);
        }
        let on = kiln_state::StateStore::open_dir(&self.paths.state)
            .ok()
            .and_then(|(store, _)| store.setting("snapshots.daily").ok().flatten())
            .is_some_and(|v| v == "on");
        if !on || self.snapshots_running.swap(true, Ordering::SeqCst) {
            return;
        }
        let (running, log) = (Arc::clone(&self.snapshots_running), Arc::clone(&self.log));
        std::thread::spawn(move || {
            let outcome = run_kiln(&["db", "snapshot-due"]);
            match &outcome {
                Ok(output) | Err(output) => {
                    for line in output.lines() {
                        log.line(&format!("snapshots: {line}"));
                    }
                }
            }
            running.store(false, Ordering::SeqCst);
        });
    }

    /// Those in terminals are an older Kiln's, and can't read what is there now. On a thread of its own:
    /// it waits for whatever else is changing something.
    fn refresh_the_shims(&self) {
        use std::sync::atomic::Ordering;
        if self.shims_running.swap(true, Ordering::SeqCst) {
            return;
        }
        let (running, log) = (Arc::clone(&self.shims_running), Arc::clone(&self.log));
        std::thread::spawn(move || {
            log.line(&match run_kiln(&["shims", "refresh"]) {
                Ok(text) => format!("shims: {}", text.trim_end()),
                Err(e) => format!("shims not brought up to date: {e}"),
            });
            running.store(false, Ordering::SeqCst);
        });
    }

    /// Looks at the state (ADR 0114): brings it to a new format if it must, as any opening does, and tells
    /// the app of that once, or of what is wrong with it. Elsewhere a state that can't be opened looks like
    /// one with nothing in it. It waits until the app is there to say it.
    fn look_at_the_state(&self, watch: &mut StateWatch, now: Instant) {
        let mut store = match kiln_state::StateStore::open_dir(&self.paths.state) {
            Ok((store, _)) => store,
            Err(e) => {
                let why = e.to_string();
                if watch.wrong.as_ref() != Some(&why) {
                    self.log.line(&format!("the state can't be used: {why}"));
                    watch.wrong = Some(why.clone());
                }
                watch.times += 1;
                // A lock is mostly gone the next time.
                let lasts = watch.times >= 3 || !why.contains("locked");
                if lasts && !watch.said && self.events.has_subscribers() {
                    watch.said = true;
                    self.notice("state", "Kiln can't use its records", &why);
                }
                return;
            }
        };
        // Told again only when it was fine in between.
        (watch.wrong, watch.times, watch.said) = (None, 0, false);
        let tried_lately = watch
            .shims_tried
            .is_some_and(|at| now.duration_since(at) < SHIMS_EVERY);
        if store.shims_due().unwrap_or(false) && !tried_lately {
            watch.shims_tried = Some(now);
            self.refresh_the_shims();
        }
        if !self.events.has_subscribers() {
            return;
        }
        if let Ok(Some(upgrade)) = store.take_unsaid_upgrade() {
            self.notice("state", "A copy of Kiln's records", &upgrade.to_string());
        }
    }

    /// One pass of the notifier (ADR 0087 §1): Mailpit's counts, and the services
    /// supervisor's log for programs that failed.
    pub fn watch_notices(&self, watch: &mut crate::notify::Watch, now: Instant) {
        self.look_at_the_state(&mut watch.state, now);
        if let Ok((store, _)) = kiln_state::StateStore::open_dir(&self.paths.state) {
            let mailpits = store
                .services()
                .unwrap_or_default()
                .into_iter()
                .filter(|r| r.enabled && r.kind == "mailpit");
            for record in mailpits {
                let Some(count) = record
                    .ports
                    .get("http")
                    .and_then(|p| crate::notify::mailpit(*p))
                else {
                    continue;
                };
                if let Some((title, body)) = watch.mail(&record.name, count) {
                    self.notice("mail", &title, &body);
                }
            }
        }
        self.watch_programs(self.services_supervisor(), watch, now);
    }

    /// The same for projects' own apps, of whose supervisor `watch` is a memory of its own.
    pub fn watch_app_notices(&self, watch: &mut crate::notify::Watch, now: Instant) {
        self.watch_programs(self.apps_supervisor(), watch, now);
    }

    /// Tells of a supervisor's programs that failed, and that they came or went.
    fn watch_programs(
        &self,
        supervisor: io::Result<kiln_supervisor::SupervisorHandle>,
        watch: &mut crate::notify::Watch,
        now: Instant,
    ) {
        if let Ok(supervisor) = supervisor {
            if supervisor
                .workers()
                .ok()
                .flatten()
                .is_some_and(|workers| watch.workers(&workers))
            {
                self.state_changed(&["services"]);
            }
            for name in watch.log(&supervisor.log_path(), now) {
                self.notice(
                    "process",
                    &format!("{name} failed"),
                    "Kiln's supervisor restarts it; its log on the Logs page says why.",
                );
            }
        }
    }

    /// `config.stage` (ADR 0089 §5): text the app will save, written to Kiln's `staged`
    /// folder so it never goes on a command line; answers its token. Staged texts a day old
    /// are cleared.
    fn stage(&self, params: &Value) -> Result<Value, RpcError> {
        let text = params["text"]
            .as_str()
            .ok_or_else(|| RpcError::kiln("params.text is missing"))?;
        if text.len() > STAGE_MOST {
            return Err(RpcError::kiln(
                "that's more than 1 MB: too big for a config file",
            ));
        }
        let dir = self.paths.local.join("staged");
        std::fs::create_dir_all(&dir).map_err(|e| RpcError::kiln(e.to_string()))?;
        for entry in std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
        {
            let old = entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age > Duration::from_hours(24));
            if old {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        let token = stage_token();
        std::fs::write(dir.join(format!("{token}.txt")), text)
            .map_err(|e| RpcError::kiln(e.to_string()))?;
        Ok(json!({ "token": token }))
    }

    /// Records a notification and publishes it (ADR 0087).
    fn notice(&self, kind: &str, title: &str, body: &str) {
        self.log.line(&format!("notification ({kind}): {title}"));
        let notice = self.notices.push(kind, title, body);
        self.events.publish("notification", notice);
    }

    pub fn check_ca(&self, now: Instant) {
        {
            let mut checked = self
                .ca_checked
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if checked.is_some_and(|at| now.duration_since(at) < CA_CHECK_EVERY) {
                return;
            }
            *checked = Some(now);
        }
        match self.intermediate_days_left() {
            Ok(days) if renewal_due(days) => {
                self.log.line(&format!(
                    "renewal: the intermediate certificate has {} day(s) left; running `kiln ca renew`",
                    days.unwrap_or_default()
                ));
                // Logged and published inside; the next check tries again if it failed.
                let _ = self.renew(false);
            }
            Ok(_) => {}
            Err(e) => self.log.line(&format!(
                "renewal: cannot read the intermediate certificate: {e}"
            )),
        }
    }

    /// Runs `kiln ca renew` (with `--force` if asked), logs and publishes the outcome.
    fn renew(&self, force: bool) -> Result<String, String> {
        let args: &[&str] = if force {
            &["ca", "renew", "--force"]
        } else {
            &["ca", "renew"]
        };
        let outcome = run_kiln(args);
        match &outcome {
            Ok(output) | Err(output) => {
                for line in output.lines() {
                    self.log.line(&format!("  {line}"));
                }
            }
        }
        let record = json!({
            "at": time::OffsetDateTime::now_utc().to_string(),
            "ok": outcome.is_ok(),
            "days_left": self.intermediate_days_left().ok().flatten(),
        });
        self.renewals
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(record.clone());
        let event = if outcome.is_ok() {
            "ca.renewed"
        } else {
            "ca.renewal_failed"
        };
        self.events.publish(event, record);
        outcome
    }

    fn ca_status(&self) -> Value {
        let renewals = self
            .renewals
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        json!({
            "intermediate_days_left": self.intermediate_days_left().ok().flatten(),
            "renew_before_days": RENEW_BEFORE_DAYS,
            "check_every_hours": CA_CHECK_EVERY.as_secs() / 3600,
            "renewals": renewals,
        })
    }

    fn web_server(&self) -> kiln_web::WebServer {
        kiln_web::WebServer::new(
            self.paths.local.join("bin").join(kiln_web::EXE_NAME),
            self.paths.local.join("caddy"),
        )
    }

    fn supervisor(&self) -> io::Result<kiln_supervisor::SupervisorHandle> {
        Ok(kiln_supervisor::SupervisorHandle::new(
            kiln_supervisor::handle::default_exe()?,
            self.paths.local.join("supervisor"),
        ))
    }

    /// The web server's and the PHP supervisor's state.
    pub fn web_states(&self) -> Result<(ProcStatus, ProcStatus), String> {
        let caddy = self.web_server().status().map_err(|e| e.to_string())?;
        let supervisor = self
            .supervisor()
            .and_then(|s| s.status())
            .map_err(|e| e.to_string())?;
        Ok((caddy, supervisor))
    }

    /// One watchdog pass: repairs the web stack if it exited on its own.
    pub fn watch(&self, backoff: &mut Backoff, now: Instant) {
        let (caddy, supervisor) = match self.web_states() {
            Ok(states) => states,
            Err(e) => {
                self.log.line(&format!(
                    "watchdog: cannot read the web server's state: {e}"
                ));
                return;
            }
        };
        let repair = repair_for(&caddy, &supervisor);
        if repair == Repair::Nothing {
            backoff.healthy(now);
            return;
        }
        if !backoff.try_repair(now) {
            return;
        }
        let args: &[&str] = match repair {
            Repair::Start => &["web", "start"],
            Repair::Restart => &["web", "restart"],
            Repair::Nothing => return,
        };
        self.log.line(&format!(
            "watchdog: {} (web server {caddy:?}, PHP supervisor {supervisor:?}); running `kiln {}` (attempt {})",
            match repair {
                Repair::Start => "the web server exited on its own",
                _ => "the PHP supervisor exited on its own",
            },
            args.join(" "),
            backoff.attempts()
        ));
        let outcome = run_kiln(args);
        let ok = outcome.is_ok();
        match &outcome {
            Ok(output) | Err(output) => {
                for line in output.lines() {
                    self.log.line(&format!("  {line}"));
                }
            }
        }
        let record = json!({
            "at": time::OffsetDateTime::now_utc().to_string(),
            "command": format!("kiln {}", args.join(" ")),
            "ok": ok,
        });
        self.repairs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(record.clone());
        self.events.publish("web.repaired", record);
        self.state_changed(args);
    }

    fn services_supervisor(&self) -> io::Result<kiln_supervisor::SupervisorHandle> {
        Ok(kiln_supervisor::SupervisorHandle::for_programs(
            kiln_supervisor::handle::default_exe()?,
            self.paths.local.join("services").join("supervisor"),
            "services",
            Duration::from_mins(1),
        ))
    }

    /// The supervisor of projects' own apps (ADR 0102).
    fn apps_supervisor(&self) -> io::Result<kiln_supervisor::SupervisorHandle> {
        Ok(kiln_supervisor::SupervisorHandle::for_programs(
            kiln_supervisor::handle::default_exe()?,
            self.paths.local.join("processes").join("supervisor"),
            "apps",
            Duration::from_secs(10),
        ))
    }

    /// [`Self::watch_services`] for projects' own apps, which run by themselves: `kiln app resume`.
    pub fn watch_apps(&self, backoff: &mut Backoff, now: Instant) {
        let state = self.apps_supervisor().and_then(|s| s.status());
        self.repair(
            "apps",
            state.map_err(|e| e.to_string()),
            &["app", "resume"],
            backoff,
            now,
        );
    }

    /// The services supervisor's state ([ADR 0048] §1).
    ///
    /// [ADR 0048]: ../../../docs/adr/0048-kilnd-and-services.md
    pub fn services_state(&self) -> Result<ProcStatus, String> {
        self.services_supervisor()
            .and_then(|s| s.status())
            .map_err(|e| e.to_string())
    }

    /// One watchdog pass for services: if their supervisor exited on its own (a crash or a
    /// reboot), `kiln services resume` brings back what was running. One that was stopped
    /// through Kiln, or never started, stays as it is.
    pub fn watch_services(&self, backoff: &mut Backoff, now: Instant) {
        self.repair(
            "services",
            self.services_state(),
            &["services", "resume"],
            backoff,
            now,
        );
    }

    /// Runs `args` when the supervisor of `what` exited on its own, with longer and longer waits.
    fn repair(
        &self,
        what: &str,
        state: Result<ProcStatus, String>,
        args: &[&str],
        backoff: &mut Backoff,
        now: Instant,
    ) {
        let state = match state {
            Ok(state) => state,
            Err(e) => {
                self.log.line(&format!(
                    "watchdog: cannot read the {what} supervisor's state: {e}"
                ));
                return;
            }
        };
        if !services_need_repair(&state) {
            backoff.healthy(now);
            return;
        }
        if !backoff.try_repair(now) {
            return;
        }
        self.log.line(&format!(
            "watchdog: the {what} supervisor exited on its own ({state:?}); running `kiln {}` (attempt {})",
            args.join(" "),
            backoff.attempts()
        ));
        let record = self.run_and_record(args);
        if what == "services" {
            self.service_repairs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(record.clone());
        }
        self.events.publish("services.repaired", record);
        self.state_changed(args);
    }

    /// Tells readers to look again after a change no job made (I-109).
    fn state_changed(&self, command: &[&str]) {
        self.events
            .publish("state.changed", json!({ "command": command }));
    }

    /// Runs `kiln <args>`, logs what it printed, and returns a record of the run.
    fn run_and_record(&self, args: &[&str]) -> Value {
        let outcome = run_kiln(args);
        match &outcome {
            Ok(output) | Err(output) => {
                for line in output.lines() {
                    self.log.line(&format!("  {line}"));
                }
            }
        }
        json!({
            "at": time::OffsetDateTime::now_utc().to_string(),
            "command": format!("kiln {}", args.join(" ")),
            "ok": outcome.is_ok(),
        })
    }

    /// The supervisor's state and every instance, from Kiln's state: name, kind, version,
    /// ports, whether it should run and whether its main port answers.
    fn services_status(&self) -> Result<Value, String> {
        let supervisor = self.services_state()?;
        let (store, _) =
            kiln_state::StateStore::open_dir(&self.paths.state).map_err(|e| e.to_string())?;
        let instances: Vec<Value> = store
            .services()
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|record| {
                let main = kiln_services::provider(&record.kind)
                    .and_then(|p| p.ports().first())
                    .and_then(|role| record.ports.get(role.role).copied());
                // A process that listens on nothing (a queue worker) runs with the supervisor.
                let portless =
                    kiln_services::provider(&record.kind).is_some_and(|p| p.ports().is_empty());
                let answers = (portless && matches!(supervisor, ProcStatus::Running { .. }))
                    || main.is_some_and(|port| {
                        std::net::TcpStream::connect_timeout(
                            &(std::net::Ipv4Addr::LOCALHOST, port).into(),
                            Duration::from_millis(300),
                        )
                        .is_ok()
                    });
                json!({
                    "name": record.name,
                    "kind": record.kind,
                    "version": record.version,
                    "ports": record.ports,
                    "enabled": record.enabled,
                    "project": record.project,
                    "answers": record.enabled && answers,
                })
            })
            .collect();
        Ok(json!({"supervisor": state_json(&supervisor), "instances": instances}))
    }

    /// `service.start|stop|restart` through the CLI, for an instance that exists: the name is
    /// checked against Kiln's state first, so nothing else reaches the command line.
    fn service_command(&self, action: &str, params: &Value) -> Result<Value, RpcError> {
        let name = params["name"]
            .as_str()
            .ok_or_else(|| RpcError::kiln("params.name (an instance) is missing"))?;
        let (store, _) = kiln_state::StateStore::open_dir(&self.paths.state)
            .map_err(|e| RpcError::kiln(e.to_string()))?;
        if store
            .service(name)
            .map_err(|e| RpcError::kiln(e.to_string()))?
            .is_none()
        {
            return Err(RpcError::kiln(format!("no service called {name}")));
        }
        drop(store);
        self.log.line(&format!(
            "services: `kiln service {action} {name}` asked through the API"
        ));
        run_kiln(&["service", action, name])
            .map(|output| json!({"ok": true, "output": output}))
            .map_err(RpcError::kiln)
    }

    /// A read method: `kiln --json <args>`, answered with its data ([ADR 0053] §4).
    ///
    /// [ADR 0053]: ../../../docs/adr/0053-api-v2-and-json-output.md
    fn read(&self, args: &[&str]) -> Result<Value, RpcError> {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        let outcome = jobs::run(&self.kiln, &args, false, READ_LIMIT, &mut |_| {});
        if outcome.ok {
            Ok(outcome.last.get("data").cloned().unwrap_or(Value::Null))
        } else {
            Err(RpcError::kiln(
                outcome.last["message"].as_str().unwrap_or("kiln failed"),
            ))
        }
    }

    /// `requests.get` ([ADR 0065] §2): every site's request timing, or one site's. A site's
    /// name only reaches the command line.
    ///
    /// [ADR 0065]: ../../../docs/adr/0065-request-timing.md
    fn requests(&self, params: &Value) -> Result<Value, RpcError> {
        match params["host"].as_str() {
            Some(host)
                if !host.is_empty()
                    && !host.starts_with(['-', '.'])
                    && host
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') =>
            {
                self.read(&["requests", host])
            }
            Some(host) => Err(RpcError::kiln(format!("{host:?} isn't a site's name"))),
            None => self.read(&["requests"]),
        }
    }

    /// `queries.get` (ADR 0105): what the requests to a site did, or one of them in full. Only a
    /// site's name and a request's id reach the command line.
    fn queries(&self, params: &Value) -> Result<Value, RpcError> {
        let host = params["host"].as_str().unwrap_or_default();
        let plain = !host.is_empty()
            && !host.starts_with(['-', '.'])
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
        if !plain {
            return Err(RpcError::kiln(format!("{host:?} isn't a site's name")));
        }
        match params["request"].as_str() {
            None => self.read(&["queries", host]),
            Some(id) if !id.is_empty() && id.chars().all(|c| c.is_ascii_hexdigit()) => {
                self.read(&["queries", host, id])
            }
            Some(id) => Err(RpcError::kiln(format!("{id:?} isn't a request's id"))),
        }
    }

    /// `queue.get` ([ADR 0107]): a Laravel site's queue and its failed jobs, or with `job` one of
    /// those in full. Only a site's name and an id reach the command line.
    ///
    /// [ADR 0107]: ../../../docs/adr/0107-the-queue.md
    fn queue(&self, params: &Value) -> Result<Value, RpcError> {
        let plain = |s: &str, dot: bool| {
            !s.is_empty()
                && !s.starts_with(['-', '.'])
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || (dot && c == '.'))
        };
        let host = params["host"]
            .as_str()
            .ok_or_else(|| RpcError::kiln("params.host (a site) is missing"))?;
        if !plain(host, true) {
            return Err(RpcError::kiln(format!("{host:?} isn't a site's name")));
        }
        match params["job"].as_str() {
            Some(id) if plain(id, false) => self.read(&["queue", "show", host, id]),
            Some(id) => Err(RpcError::kiln(format!("{id:?} isn't a failed job's id"))),
            None => self.read(&["queue", "show", host]),
        }
    }

    /// `git.branches` ([ADR 0075]): a site's branches and worktrees. Only a site's name
    /// reaches the command line.
    ///
    /// [ADR 0075]: ../../../docs/adr/0075-git-branches-and-worktrees.md
    fn git_branches(&self, params: &Value) -> Result<Value, RpcError> {
        match params["host"].as_str() {
            Some(host)
                if !host.is_empty()
                    && !host.starts_with(['-', '.'])
                    && host
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') =>
            {
                self.read(&["git", "branches", host])
            }
            Some(host) => Err(RpcError::kiln(format!("{host:?} isn't a site's name"))),
            None => Err(RpcError::kiln("params.host (a site) is missing")),
        }
    }

    /// `site.doctor` ([ADR 0081] §8): one site's checks. Only a site's name reaches the
    /// command line, never a folder.
    ///
    /// [ADR 0081]: ../../../docs/adr/0081-site-doctor.md
    fn site_doctor(&self, params: &Value) -> Result<Value, RpcError> {
        self.read(&["doctor", site_name(params)?])
    }

    /// `site.commands` ([ADR 0084] §3): what a site can run, for its Commands tab.
    ///
    /// [ADR 0084]: ../../../docs/adr/0084-site-commands.md
    fn site_commands(&self, params: &Value) -> Result<Value, RpcError> {
        self.read(&["run", site_name(params)?, "--list"])
    }

    /// `logs.tail` ([ADR 0059] §3): a log's last lines, or what was written since `after`.
    /// Only a log `kiln logs` lists can be read.
    ///
    /// [ADR 0059]: ../../../docs/adr/0059-log-viewer.md
    fn log_tail(&self, params: &Value) -> Result<Value, RpcError> {
        let id = params["source"]
            .as_str()
            .ok_or_else(|| RpcError::kiln("params.source (a log, from logs.sources) is missing"))?;
        let after = params["after"].as_u64();
        let lines = params["lines"]
            .as_u64()
            .map_or(200, |n| usize::try_from(n.clamp(1, 5000)).unwrap_or(200));
        let find = |sources: &[(String, PathBuf)]| {
            sources
                .iter()
                .find(|(s, _)| s == id)
                .map(|(_, p)| p.clone())
        };
        let cached = self
            .log_sources
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .filter(|(at, _)| at.elapsed() < LOG_SOURCES_FOR)
            .and_then(|(_, sources)| find(sources));
        let path = if let Some(path) = cached {
            path
        } else {
            let sources = log_paths(&self.read(&["logs"])?);
            let path = find(&sources);
            *self
                .log_sources
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some((Instant::now(), sources));
            path.ok_or_else(|| RpcError::kiln(format!("no log called {id}")))?
        };
        let tail = crate::logs::read(&path, after, lines)
            .map_err(|e| RpcError::kiln(format!("cannot read {}: {e}", path.display())))?;
        Ok(json!({
            "source": id,
            "path": path,
            "lines": tail.lines,
            "offset": tail.offset,
            "reset": tail.reset,
        }))
    }

    /// `services.logs` (ADR 0056 §2): an instance's last lines, for an instance Kiln has.
    fn service_logs(&self, params: &Value) -> Result<Value, RpcError> {
        let name = self.instance_param(params)?;
        let lines = params["lines"]
            .as_u64()
            .unwrap_or(200)
            .clamp(1, 5000)
            .to_string();
        self.read(&["service", "logs", name, "--lines", &lines])
    }

    /// `params.name`, an instance Kiln has or an attached server: only then does it reach the
    /// command line.
    fn instance_param<'a>(&self, params: &'a Value) -> Result<&'a str, RpcError> {
        let name = params["name"]
            .as_str()
            .ok_or_else(|| RpcError::kiln("params.name (an instance) is missing"))?;
        let (store, _) = kiln_state::StateStore::open_dir(&self.paths.state)
            .map_err(|e| RpcError::kiln(e.to_string()))?;
        if !is_there(&store, name).map_err(RpcError::kiln)? {
            return Err(RpcError::kiln(format!("no service called {name}")));
        }
        Ok(name)
    }

    /// `services.databases` ([ADR 0068] §1): an instance's databases, their size and the sites
    /// using each.
    ///
    /// [ADR 0068]: ../../../docs/adr/0068-service-pages.md
    fn service_databases(&self, params: &Value) -> Result<Value, RpcError> {
        let name = self.instance_param(params)?;
        self.read(&["db", "list", name])
    }

    /// `env.show` (ADR 0056 §2): a project's `.env`, only for the folder of one of Kiln's
    /// sites.
    fn env_show(&self, params: &Value) -> Result<Value, RpcError> {
        let project = params["project"]
            .as_str()
            .ok_or_else(|| RpcError::kiln("params.project (a site's folder) is missing"))?;
        let sites = self.read(&["sites"])?;
        let known = sites["sites"]
            .as_array()
            .is_some_and(|all| all.iter().any(|site| site["project"] == project));
        if !known {
            return Err(RpcError::kiln(format!(
                "{project} isn't the folder of one of Kiln's sites"
            )));
        }
        self.read(&["env", "show", "--project", project])
    }

    /// `jobs.start`: checks the command, answers with the job's id, and runs it on its own
    /// thread, sending each line as `job.event` and the end as `job.finished`.
    fn start_job(&self, params: &Value) -> Result<Value, RpcError> {
        let args: Vec<String> = params["args"]
            .as_array()
            .and_then(|list| list.iter().map(|a| a.as_str().map(str::to_owned)).collect())
            .ok_or_else(|| RpcError::kiln("params.args must be a list of strings"))?;
        let mode =
            Mode::parse(params["mode"].as_str().unwrap_or_default()).map_err(RpcError::kiln)?;
        allow::check(&args, mode).map_err(RpcError::kiln)?;
        if let Some(project) = allow::project_of_service_add(&args).map_err(RpcError::kiln)? {
            // A process runs in that folder with the user's rights: only a Kiln site's
            // (ADR 0060 §5), as for env.show.
            let sites = self.read(&["sites"])?;
            let known = sites["sites"]
                .as_array()
                .is_some_and(|all| all.iter().any(|site| site["project"] == project));
            if !known {
                return Err(RpcError::kiln(format!(
                    "{project} isn't the folder of one of Kiln's sites"
                )));
            }
        }
        let id = self.jobs.add(
            args.clone(),
            mode,
            time::OffsetDateTime::now_utc().to_string(),
        );
        self.log.line(&format!(
            "job {id}: kiln {} ({})",
            args.join(" "),
            mode.name()
        ));
        let (jobs, events, log, kiln, notices) = (
            Arc::clone(&self.jobs),
            Arc::clone(&self.events),
            Arc::clone(&self.log),
            self.kiln.clone(),
            Arc::clone(&self.notices),
        );
        let began = Instant::now();
        let limit = if matches!(args[0].as_str(), "migrate" | "db") {
            COPY_LIMIT
        } else {
            JOB_LIMIT
        };
        let stop = self.jobs.stop_handle(id);
        std::thread::spawn(move || {
            let outcome = jobs::run_stoppable(
                &kiln,
                &args,
                mode == Mode::Apply,
                limit,
                stop.as_deref(),
                &mut |event| {
                    jobs.event(id, event.clone());
                    events.publish("job.event", json!({"job": id, "event": event}));
                },
            );
            let finished = json!({
                "job": id,
                "ok": outcome.ok,
                "exit": outcome.exit,
                "needs_confirmation": outcome.needs_confirmation,
                "last": outcome.last,
            });
            let how = if outcome.ok {
                "done"
            } else if outcome.needs_confirmation {
                "stopped at its confirmation"
            } else {
                "failed"
            };
            log.line(&format!("job {id}: {how}"));
            jobs.finish(id, finished.clone());
            // A long one is told when it ends (ADR 0087 §1): the user has moved on meanwhile.
            if mode == Mode::Apply && began.elapsed() >= LONG_JOB {
                let command = format!("kiln {}", args.join(" "));
                let stopped = stop.as_deref().is_some_and(jobs::Stop::was_stopped);
                let (title, body) = if outcome.ok {
                    (format!("Done: {command}"), "It worked.".to_owned())
                } else if stopped {
                    (format!("Stopped: {command}"), "You stopped it.".to_owned())
                } else {
                    (
                        format!("Failed: {command}"),
                        outcome.last["message"]
                            .as_str()
                            .unwrap_or("it failed")
                            .to_owned(),
                    )
                };
                let notice = notices.push("job", &title, &body);
                events.publish("notification", notice);
            }
            events.publish("job.finished", finished);
            if mode == Mode::Apply {
                let command: Vec<_> = args.iter().take(2).cloned().collect();
                events.publish("state.changed", json!({"job": id, "command": command}));
            }
        });
        Ok(json!({"job": id}))
    }

    fn status(&self) -> Value {
        let uptime = self.started.elapsed().map_or(0, |d| d.as_secs());
        let started = time::OffsetDateTime::from(self.started).to_string();
        let repairs = self
            .repairs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        json!({
            "pid": std::process::id(),
            "version": env!("CARGO_PKG_VERSION"),
            "started": started,
            "uptime_secs": uptime,
            "log": self.log.path(),
            "socket": self.paths.socket,
            "repairs": repairs,
            "service_repairs": self
                .service_repairs
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
            "ca": self.ca_status(),
        })
    }
}

/// Runs `kiln <args>` from the daemon's own folder; `Ok` if it succeeded. Either way the text
/// is what it printed.
fn run_kiln(args: &[&str]) -> Result<String, String> {
    let exe = std::env::current_exe()
        .map(|me| me.with_file_name(KILN_EXE))
        .map_err(|e| e.to_string())?;
    let mut command = Command::new(&exe);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command
        .output()
        .map_err(|e| format!("cannot run {}: {e}", exe.display()))?;
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    if output.status.success() {
        Ok(text)
    } else {
        Err(text)
    }
}

/// A PHP version as `php.extensions` takes it: 8.4 or 8.4.13, nothing else.
fn check_version(text: &str) -> Result<(), RpcError> {
    let fine = !text.is_empty()
        && text.len() <= 12
        && text
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
    if fine {
        Ok(())
    } else {
        Err(RpcError::kiln(format!(
            "{text:?} isn't a PHP version like 8.4"
        )))
    }
}

fn state_json(status: &ProcStatus) -> Value {
    match status {
        ProcStatus::Running { pid } => json!({"state": "running", "pid": pid}),
        ProcStatus::Stale { pid } => json!({"state": "exited", "pid": pid}),
        ProcStatus::Stopped => json!({"state": "stopped"}),
    }
}

impl Handler for Daemon {
    fn call(&self, method: &str, params: &Value) -> Result<Value, RpcError> {
        match method {
            "kiln.hello" => serde_json::to_value(Hello {
                api: API_VERSION,
                version: env!("CARGO_PKG_VERSION").into(),
                methods: Self::METHODS.iter().map(|m| (*m).to_owned()).collect(),
            })
            .map_err(|e| RpcError::kiln(e.to_string())),
            "daemon.status" => Ok(self.status()),
            "daemon.shutdown" => {
                self.log.line("stopping: asked through the API");
                if let Some(shutdown) = self
                    .shutdown
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take()
                {
                    let _ = shutdown.send(());
                }
                Ok(json!({"stopping": true}))
            }
            "web.status" => {
                let (caddy, supervisor) = self.web_states().map_err(RpcError::kiln)?;
                Ok(json!({"server": state_json(&caddy), "php_supervisor": state_json(&supervisor)}))
            }
            "services.status" => self.services_status().map_err(RpcError::kiln),
            "service.start" => self.service_command("start", params),
            "service.stop" => self.service_command("stop", params),
            "service.restart" => self.service_command("restart", params),
            "ca.status" => Ok(self.ca_status()),
            "ca.renew" => {
                let force = params["force"].as_bool().unwrap_or(false);
                self.log.line(&format!(
                    "renewal: asked through the API{}",
                    if force { " (forced)" } else { "" }
                ));
                self.renew(force)
                    .map(|output| json!({"ok": true, "output": output}))
                    .map_err(RpcError::kiln)
            }
            method if plain_read(method).is_some() => {
                self.read(plain_read(method).unwrap_or_default())
            }
            "php.extensions" => match params["php"].as_str() {
                Some(php) => {
                    check_version(php)?;
                    self.read(&["php", "ext", "list", "--php", php])
                }
                None => self.read(&["php", "ext", "list"]),
            },
            "history.list" => {
                if params["all"].as_bool().unwrap_or(false) {
                    self.read(&["history", "--all"])
                } else {
                    self.read(&["history"])
                }
            }
            "logs.sources" => {
                let data = self.read(&["logs"])?;
                *self
                    .log_sources
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) =
                    Some((Instant::now(), log_paths(&data)));
                Ok(data)
            }
            "logs.tail" => self.log_tail(params),
            "requests.get" => self.requests(params),
            "queries.get" => self.queries(params),
            "queue.get" => self.queue(params),
            "services.logs" => self.service_logs(params),
            "services.databases" => self.service_databases(params),
            "services.snapshots" => {
                let name = self.instance_param(params)?;
                self.read(&["db", "snapshots", name])
            }
            "git.branches" => self.git_branches(params),
            "site.doctor" => self.site_doctor(params),
            "site.commands" => self.site_commands(params),
            "config.show" => self.read(&["config", "show", config_target(params)?]),
            "config.stage" => self.stage(params),
            "services.definition" => self.read(&["service", "definition", own_kind(params)?]),
            "notifications.list" => Ok(self.notices.list()),
            "notifications.clear" => {
                self.notices.clear();
                Ok(json!({"cleared": true}))
            }
            "env.show" => self.env_show(params),
            "jobs.start" => self.start_job(params),
            "jobs.list" => Ok(self.jobs.list()),
            method @ ("jobs.get" | "jobs.stop") => {
                job_method(&self.jobs, &self.log, method, params)
            }
            other => Err(RpcError::method_not_found(other)),
        }
    }
}

/// `jobs.get`, and `jobs.stop` (ADR 0084 §4, 0109: `kiln run`, and a copy of databases).
fn job_method(jobs: &Jobs, log: &Log, method: &str, params: &Value) -> Result<Value, RpcError> {
    let id = params["job"]
        .as_u64()
        .ok_or_else(|| RpcError::kiln("params.job (a job id) is missing"))?;
    if method == "jobs.stop" {
        log.line(&format!("job {id}: stop asked"));
        return jobs
            .stop(id)
            .map(|()| json!({"stopping": true}))
            .map_err(RpcError::kiln);
    }
    jobs.get(id)
        .ok_or_else(|| RpcError::kiln(format!("no job {id}")))
}

/// The reads that are only `kiln --json <words>`, with nothing from the caller.
fn plain_read(method: &str) -> Option<&'static [&'static str]> {
    Some(match method {
        "sites.list" => &["sites"],
        "php.list" => &["php", "list"],
        "php.available" => &["php", "available"],
        "node.list" => &["node", "list"],
        "node.available" => &["node", "available"],
        "services.list" => &["service", "list"],
        "services.catalog" => &["service", "catalog"],
        "doctor.report" => &["doctor"],
        "setup.status" => &["setup"],
        "settings.get" => &["settings"],
        "footprint.get" => &["footprint"],
        "updates.check" => &["updates"],
        // A newer Kiln alone (ADR 0096): only when checking is on, or because the user asked.
        "updates.kiln" => &["updates", "kiln"],
        "updates.check_now" => &["updates", "check"],
        "editor.get" => &["editor"],
        "snapshots.settings" => &["db", "snapshot-settings"],
        "xdebug.status" => &["php", "xdebug", "status"],
        "services.updates" => &["service", "updates"],
        // Other tools' database servers on this PC (ADR 0097): looks, changes nothing.
        "migrate.scan" => &["migrate", "scan"],
        // Herd's sites and what Kiln would do with them (ADR 0101): changes nothing.
        "migrate.sites" => &["migrate", "sites", "--plan"],
        _ => return None,
    })
}

/// The most text `config.stage` takes.
const STAGE_MOST: usize = 1024 * 1024;

/// A staged text's name: 32 hex digits, from the clock and a counter.
fn stage_token() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| {
            u64::try_from(d.as_nanos() % u128::from(u64::MAX)).unwrap_or(0)
        });
    let count = COUNT.fetch_add(1, Ordering::SeqCst);
    format!(
        "{:016x}{:016x}",
        nanos,
        count ^ u64::from(std::process::id()) << 32
    )
}

/// `params.kind`, a service of the user's own (ADR 0115): a name, with nothing in it that could be an
/// option or a path.
fn own_kind(params: &Value) -> Result<&str, RpcError> {
    let kind = params["kind"]
        .as_str()
        .ok_or_else(|| RpcError::kiln("params.kind is missing"))?;
    let plain = !kind.is_empty()
        && !kind.starts_with('-')
        && kind
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if plain {
        Ok(kind)
    } else {
        Err(RpcError::kiln(format!(
            "{kind:?} isn't the name of a service of your own"
        )))
    }
}

/// `params.target` as `php:<version>`, `env:<site>` or `service:<instance>` (ADR 0089 §1),
/// with nothing in the name that could be an option or a path.
fn config_target(params: &Value) -> Result<&str, RpcError> {
    let target = params["target"]
        .as_str()
        .ok_or_else(|| RpcError::kiln("params.target is missing"))?;
    let ok = target.split_once(':').is_some_and(|(kind, name)| {
        matches!(kind, "php" | "env" | "service")
            && !name.is_empty()
            && !name.starts_with(['-', '.'])
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    });
    if ok {
        Ok(target)
    } else {
        Err(RpcError::kiln(format!("{target:?} isn't a config target")))
    }
}

/// `params.host` as a site's name only: letters, digits, `.` and `-`, never an option or a
/// folder, since it reaches the command line.
fn site_name(params: &Value) -> Result<&str, RpcError> {
    match params["host"].as_str() {
        Some(host)
            if !host.is_empty()
                && !host.starts_with(['-', '.'])
                && host
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') =>
        {
            Ok(host)
        }
        Some(host) => Err(RpcError::kiln(format!("{host:?} isn't a site's name"))),
        None => Err(RpcError::kiln("params.host (a site) is missing")),
    }
}

/// Each log's id and path, from `kiln logs`'s data.
fn log_paths(data: &Value) -> LogPaths {
    data["sources"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|s| {
            Some((
                s["id"].as_str()?.to_owned(),
                PathBuf::from(s["path"].as_str()?),
            ))
        })
        .collect()
}

/// Whether `name` is one of Kiln's instances or a server attached to it (ADR 0091): the app lists
/// what is on either (I-192).
fn is_there(store: &kiln_state::StateStore, name: &str) -> Result<bool, String> {
    if store.service(name).map_err(|e| e.to_string())?.is_some() {
        return Ok(true);
    }
    let attached = store
        .setting(kiln_services::ATTACHED_KEY)
        .map_err(|e| e.to_string())?;
    Ok(attached
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .is_some_and(|all| all.get(name).is_some()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_attached_server_is_there_as_kilns_own_are() {
        let mut store = kiln_state::StateStore::open_in_memory().unwrap();
        assert_eq!(is_there(&store, "theirs"), Ok(false));
        let attached = r#"{"theirs": {"kind": "mysql", "port": 3306, "user": "root"}}"#;
        store
            .set_setting(kiln_services::ATTACHED_KEY, attached)
            .unwrap();
        assert_eq!(is_there(&store, "theirs"), Ok(true));
        assert_eq!(is_there(&store, "--help"), Ok(false));
    }

    const RUNNING: ProcStatus = ProcStatus::Running { pid: 1 };
    const EXITED: ProcStatus = ProcStatus::Stale { pid: 1 };
    const STOPPED: ProcStatus = ProcStatus::Stopped;

    #[test]
    fn only_a_stack_that_exited_on_its_own_is_repaired() {
        assert_eq!(
            repair_for(&EXITED, &EXITED),
            Repair::Start,
            "crash or reboot"
        );
        assert_eq!(repair_for(&EXITED, &STOPPED), Repair::Start);
        assert_eq!(repair_for(&RUNNING, &EXITED), Repair::Restart);
        assert_eq!(repair_for(&RUNNING, &RUNNING), Repair::Nothing);
        assert_eq!(
            repair_for(&RUNNING, &STOPPED),
            Repair::Nothing,
            "static sites only"
        );
        assert_eq!(
            repair_for(&STOPPED, &STOPPED),
            Repair::Nothing,
            "stopped by `kiln web stop`"
        );
        assert_eq!(repair_for(&STOPPED, &EXITED), Repair::Nothing);
    }

    #[test]
    fn only_a_services_supervisor_that_exited_on_its_own_is_restarted() {
        assert!(services_need_repair(&EXITED), "crash or reboot");
        assert!(!services_need_repair(&RUNNING));
        assert!(
            !services_need_repair(&STOPPED),
            "all stopped, or never started"
        );
    }

    #[test]
    fn the_intermediate_is_renewed_with_fewer_than_ten_days_left() {
        assert!(
            !renewal_due(None),
            "no intermediate yet: web start issues one"
        );
        assert!(!renewal_due(Some(30)));
        assert!(!renewal_due(Some(10)));
        assert!(renewal_due(Some(9)));
        assert!(renewal_due(Some(0)));
        assert!(renewal_due(Some(-3)), "already expired");
    }

    #[test]
    fn repairs_back_off_and_reset_after_a_healthy_stretch() {
        let start = Instant::now();
        let mut backoff = Backoff::default();
        assert!(backoff.try_repair(start), "the first repair runs at once");
        assert!(!backoff.try_repair(start + Duration::from_secs(10)));
        assert!(backoff.try_repair(start + Duration::from_secs(31)));
        assert!(
            !backoff.try_repair(start + Duration::from_secs(60)),
            "now 60 s apart"
        );
        assert!(backoff.try_repair(start + Duration::from_secs(92)));
        backoff.healthy(start + Duration::from_secs(100));
        backoff.healthy(start + Duration::from_secs(100) + HEALTHY_RESET);
        assert_eq!(backoff.attempts(), 0);
        assert!(backoff.try_repair(start + Duration::from_secs(101) + HEALTHY_RESET));
    }

    #[test]
    fn the_log_rotates_and_keeps_three_old_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("logs").join("kilnd.log");
        let log = Log::new(path.clone());
        log.line("first");
        assert!(fs::read_to_string(&path).unwrap().contains("first"));
        for n in 0..5 {
            fs::write(&path, vec![b'x'; usize::try_from(LOG_LIMIT).unwrap() + 1]).unwrap();
            log.line(&format!("after rotation {n}"));
        }
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("after rotation 4")
        );
        for n in 1..=LOG_KEEP {
            assert!(path.with_extension(format!("log.{n}")).exists(), "log.{n}");
        }
        assert!(
            !path
                .with_extension(format!("log.{}", LOG_KEEP + 1))
                .exists()
        );
    }
}
