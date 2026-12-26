//! `kiln app start|stop|restart|logs <site>` ([ADR 0102]): a project that serves itself, run by
//! Kiln and reached at its site's name.
//!
//! The app is a process in its project, like Vite's ([ADR 0060]): an instance of the kind `app`,
//! kept up by a supervisor. What sets it apart is that its command is the project's own, and may
//! take minutes, fail or never end. So apps have a supervisor to themselves, and nothing here can
//! stop, delay or block a database. And each runs only as the user agreed to it: the command is shown first, kept as agreed, and only what was kept is ever handed to the supervisor. When the project says another command
//! since, the app isn't started before the user has seen that one.
//!
//! [ADR 0060]: ../../../docs/adr/0060-dev-processes.md
//! [ADR 0102]: ../../../docs/adr/0102-sites-that-serve-themselves.md

use std::collections::{BTreeMap, HashMap};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kiln_services::devprocs::APP_PORT;
use kiln_sites::app::{self, Plan};
use kiln_sites::manifest::join_command;
use kiln_sites::{Driver, Site};
use kiln_state::{ServiceRecord, StateStore};
use kiln_supervisor::handle::SupervisorHandle;
use kiln_supervisor::pools::ProgramSpec;
use kiln_supervisor::{PoolSpec, Pools, WorkerState};
use kiln_sys::background::ProcStatus;
use serde_json::json;

use crate::coexist::Listeners;
use crate::toolchain::Tool;

/// The kind of these instances.
pub(crate) const KIND: &str = "app";
/// Its folder beside the processes' own, a name no instance may have.
const SUPERVISOR: &str = "supervisor";
/// The commands the user agreed to, by instance.
const AGREED_KEY: &str = "apps.agreed";
/// How long `start` waits for an app to answer. A first build can take longer: it goes on.
const PATIENCE: Duration = Duration::from_mins(5);
/// How long an app may be failing, or listen somewhere else, before `start` says so.
const SURE_AFTER: Duration = Duration::from_secs(3);
const ELSEWHERE_AFTER: Duration = Duration::from_secs(10);

/// What the user agreed to run, and with what.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Agreed {
    /// The site, for messages.
    host: String,
    project: PathBuf,
    /// Which folder that was: another one can come to be there, under the same name.
    folder: String,
    command: Vec<String>,
    env: BTreeMap<String, String>,
    scripts: Vec<(String, String)>,
    /// The program found for it then, so what runs doesn't depend on whose `PATH` a later
    /// command has.
    program: PathBuf,
    before: Vec<String>,
    path: String,
}

impl Agreed {
    fn new(host: &str, project: &Path, plan: &Plan, tool: &Tool) -> Self {
        Self {
            host: host.to_owned(),
            project: project.to_path_buf(),
            folder: kiln_sys::file_id(project).unwrap_or_default(),
            command: plan.command.clone(),
            env: plan.env.clone(),
            scripts: plan.scripts.clone(),
            program: tool.program.clone(),
            before: tool.before.clone(),
            path: tool.path.clone(),
        }
    }

    /// Whether `plan` is what was agreed to. The port isn't part of it: it only says where.
    fn covers(&self, project: &Path, plan: &Plan) -> bool {
        // A folder nobody can tell isn't the one agreed to.
        !self.folder.is_empty()
            && kiln_sys::file_id(project).is_ok_and(|id| id == self.folder)
            && self.project == project
            && self.command == plan.command
            && self.env == plan.env
            && self.scripts == plan.scripts
    }

    /// What a yes to this is a yes to.
    fn digest(&self) -> String {
        let all = serde_json::json!([
            self.project,
            self.folder,
            self.command,
            self.env,
            self.scripts,
            self.program,
            self.before,
        ]);
        kiln_pki::sha256_fingerprint(all.to_string().as_bytes()).replace(':', "")
    }

    /// How it is started on `port`.
    fn launch(&self, port: u16) -> kiln_services::Launch {
        let mut env = BTreeMap::from([
            // Asked to stay on this PC, where the app looks at it.
            ("HOST".to_owned(), "127.0.0.1".to_owned()),
            // Python keeps what it prints to itself for a while otherwise.
            ("PYTHONUNBUFFERED".to_owned(), "1".to_owned()),
            ("PATH".to_owned(), self.path.clone()),
        ]);
        env.extend(self.env.clone());
        env.insert("PORT".to_owned(), port.to_string());
        kiln_services::Launch {
            program: self.program.clone(),
            args: self
                .before
                .iter()
                .cloned()
                .chain(with_port(&self.command[1..], &port.to_string()))
                .collect(),
            env,
            cwd: Some(self.project.clone()),
            stop_command: None,
        }
    }
}

fn with_port(words: &[String], port: &str) -> Vec<String> {
    words.iter().map(|w| w.replace(app::PORT, port)).collect()
}

/// Every agreement. One that can't be read is none: nothing runs on a guess.
fn agreements(store: &StateStore) -> Result<BTreeMap<String, Agreed>, String> {
    match store.setting(AGREED_KEY).map_err(|e| e.to_string())? {
        None => Ok(BTreeMap::new()),
        Some(text) => serde_json::from_str(&text)
            .map_err(|e| format!("Kiln can't read which commands you agreed to: {e}")),
    }
}

fn keep(store: &mut StateStore, all: &BTreeMap<String, Agreed>) -> Result<(), String> {
    let text = serde_json::to_string(all).map_err(|e| e.to_string())?;
    store
        .set_setting(AGREED_KEY, &text)
        .map_err(|e| e.to_string())
}

/// Forgets what was agreed for an instance that is removed.
fn forget(store: &mut StateStore, name: &str) -> Result<(), String> {
    let mut all = agreements(store).unwrap_or_default();
    if all.remove(name).is_some() {
        keep(store, &all)?;
    }
    Ok(())
}

/// The agreement an instance can be started on as it is, among `all`: the project says the same
/// command, for the port it has, and its program is there.
fn still_holds(all: &BTreeMap<String, Agreed>, record: &ServiceRecord) -> Result<Agreed, String> {
    let project = record
        .project
        .as_deref()
        .ok_or("it has no project folder recorded")?;
    let agreed = all
        .get(&record.name)
        .filter(|a| a.project == project)
        .ok_or("you haven't agreed to its command yet: `kiln app start <site>` shows it")?;
    let host = &agreed.host;
    let plan = app::plan(project)?;
    // As an earlier Kiln read the same files: the update isn't the project's change (ADR 0112).
    let as_before =
        || app::plan_by_itself(project).is_ok_and(|earlier| agreed.covers(project, &earlier));
    if !agreed.covers(project, &plan) && !as_before() {
        return Err(format!(
            "its command is another one than you agreed to: `kiln app start {host}` shows it"
        ));
    }
    if let Some(port) = plan.port.filter(|p| port_of(record) != Some(*p)) {
        return Err(format!(
            "its kiln.toml asks for port {port}: `kiln app start {host}` moves it there"
        ));
    }
    if !agreed.program.is_file() {
        return Err(format!(
            "{} is gone: `kiln app start {host}` looks for it again",
            agreed.program.display()
        ));
    }
    Ok(agreed.clone())
}

/// `plan` with the command that is run: the one agreed to, where that still holds though Kiln would
/// now make another of the same files.
fn as_run(all: &BTreeMap<String, Agreed>, record: Option<&ServiceRecord>, plan: Plan) -> Plan {
    match record.map(|r| still_holds(all, r)) {
        Some(Ok(agreed)) => Plan {
            command: agreed.command,
            ..plan
        },
        _ => plan,
    }
}

/// [`still_holds`], and a site still leads to the project.
fn agreed(store: &StateStore, record: &ServiceRecord) -> Result<Agreed, String> {
    let agreed = still_holds(&agreements(store)?, record)?;
    let served = crate::web::resolved(store)?
        .sites
        .iter()
        .any(|s| s.project == agreed.project);
    if served {
        Ok(agreed)
    } else {
        Err(format!("no site serves {}", agreed.project.display()))
    }
}

/// The instances the supervisor was given, while it runs.
fn handed_over() -> Vec<String> {
    given().pools.into_iter().map(|p| p.id).collect()
}

fn given() -> Pools {
    let of = || {
        let supervisor = supervisor().ok()?;
        matches!(supervisor.status(), Ok(ProcStatus::Running { .. }))
            .then(|| supervisor.pools().ok().flatten())
            .flatten()
    };
    of().unwrap_or_default()
}

/// The supervisor that runs projects' own apps, and nothing else.
pub(crate) fn supervisor() -> Result<SupervisorHandle, String> {
    let exe = kiln_supervisor::handle::default_exe().map_err(|e| e.to_string())?;
    Ok(SupervisorHandle::for_programs(
        exe,
        crate::service::processes_dir()?.join(SUPERVISOR),
        "apps",
        // Apps are run on no port, so nothing is waited for (see [`run`]).
        Duration::from_secs(10),
    ))
}

/// Brings the apps that run in line with the ones that should. One that can't be started as it was
/// agreed to is left out, with a note. Each runs on "no port", as a queue worker does: its first
/// build may take minutes, which only `kiln app start` waits for.
fn run(store: &StateStore) -> Result<(), String> {
    let before = given();
    let mut pools = Pools::default();
    for record in store.services().map_err(|e| e.to_string())? {
        if record.kind != KIND || !record.enabled {
            continue;
        }
        let runs = before.pools.iter().any(|p| p.id == record.name);
        match launch(store, &record, runs) {
            Ok(launch) => pools.pools.push(PoolSpec::program(
                record.name.clone(),
                launch.program,
                0,
                ProgramSpec {
                    args: launch.args,
                    env: launch.env,
                    cwd: launch.cwd,
                    log: crate::service::dirs_of(&record)?.log,
                    app: true,
                    ..ProgramSpec::default()
                },
            )),
            Err(why) => say!("Note: {} isn't started: {why}.", record.name),
        }
    }
    let supervisor = supervisor()?;
    if pools.pools.is_empty() {
        supervisor.stop().map_err(|e| e.to_string())?;
    } else {
        supervisor.start(&pools).map_err(|e| e.to_string())?;
        wait_gone(&supervisor, &before, &pools);
    }
    Ok(())
}

/// Waits until the supervisor runs none of the apps that went from `before`, by what it says it
/// runs. Its log has no line for one that was taken back before it had seen it.
fn wait_gone(supervisor: &SupervisorHandle, before: &Pools, now: &Pools) {
    let gone: Vec<&str> = before
        .pools
        .iter()
        .map(|p| p.id.as_str())
        .filter(|id| !now.pools.iter().any(|n| n.id == *id))
        .collect();
    if gone.is_empty() {
        return;
    }
    let runs = || {
        supervisor
            .workers()
            .ok()
            .flatten()
            .is_none_or(|all| all.iter().any(|w| gone.contains(&w.pool.as_str())))
    };
    // It reads what it should run four times a second: gone for longer than that is gone.
    let mut since: Option<Instant> = None;
    let settled = || {
        if runs() {
            since = None;
            return false;
        }
        since.get_or_insert_with(Instant::now).elapsed() >= Duration::from_millis(600)
    };
    if !kiln_sys::background::wait_until(settled, Duration::from_secs(20)) {
        say!("Note: {} may still be ending.", gone.join(", "));
    }
}

/// [`run`], and the web server told: it forwards to an app only while it is meant to run.
pub(crate) fn apply(store: &StateStore) -> Result<(), String> {
    let ran = run(store);
    let told = crate::web::apply_site_change(store);
    ran?;
    told
}

/// `kiln app resume`, and part of `kiln services resume` ([ADR 0048]): the apps that should run,
/// started again under a new supervisor. Without any there is nothing to do, or to say.
///
/// [ADR 0048]: ../../../docs/adr/0048-kilnd-and-services.md
pub(crate) fn resume() -> Result<(), String> {
    let store = crate::web::open_store()?;
    let any = store
        .services()
        .map_err(|e| e.to_string())?
        .iter()
        .any(|r| r.kind == KIND);
    if any { apply(&store) } else { Ok(()) }
}

/// Whether the supervisor has every one of `apps`: one that was asked for and isn't there is a
/// failure.
pub(crate) fn were_given(store: &StateStore, apps: &[ServiceRecord]) -> Result<(), String> {
    let given = handed_over();
    match apps.iter().find(|a| !given.contains(&a.name)) {
        None => Ok(()),
        Some(app) => Err(format!(
            "{} isn't started: {}",
            app.name,
            check(store, app)
                .err()
                .as_deref()
                .unwrap_or("its supervisor didn't take it")
        )),
    }
}

/// `kiln service restart` of an app: as it was agreed to, or not at all.
pub(crate) fn restart(store: &mut StateStore, record: &ServiceRecord) -> Result<(), String> {
    check(store, record)?;
    store
        .set_service_enabled(&record.name, false)
        .map_err(|e| e.to_string())?;
    let stopped = run(store);
    // Marked to run again whatever became of the stop: a restart never leaves it off.
    store
        .set_service_enabled(&record.name, true)
        .map_err(|e| e.to_string())?;
    stopped?;
    wait_for_port(record);
    apply(store)?;
    were_given(store, std::slice::from_ref(record))?;
    say!("Restarted {}.", record.name);
    Ok(())
}

/// Stops an app and forgets it, with its log. The web server is the caller's to tell.
pub(crate) fn remove(store: &mut StateStore, record: &ServiceRecord) -> Result<(), String> {
    let dirs = crate::service::dirs_of(record)?;
    store
        .set_service_enabled(&record.name, false)
        .map_err(|e| e.to_string())?;
    run(store).map_err(|e| {
        format!(
            "its app may still run: {e}\n`kiln service remove {}` stops and forgets it",
            record.name
        )
    })?;
    store
        .remove_service(&record.name)
        .map_err(|e| e.to_string())?;
    forget(store, &record.name)?;
    let _ = std::fs::remove_dir_all(dirs.instance());
    Ok(())
}

/// Nobody has the port of an instance that is about to start: whoever has it would be shown under
/// the project's name.
fn port_is_free(record: &ServiceRecord, host: &str) -> Result<(), String> {
    let port = port_of(record).ok_or("it has no port recorded")?;
    let listeners = Listeners::now();
    if listeners.holder(port).is_none() {
        return Ok(());
    }
    Err(format!(
        "its port {port} is {}: `kiln app start {host}` gives it another",
        crate::coexist::why_busy(&listeners, port)
    ))
}

/// Gives an instance that was just stopped a moment to let go of its port.
fn wait_for_port(record: &ServiceRecord) {
    if let Some(port) = port_of(record) {
        kiln_sys::background::wait_until(
            || Listeners::now().holder(port).is_none(),
            Duration::from_secs(5),
        );
    }
}

/// Whether an instance may be started as it is.
///
/// # Errors
/// Why the user has to look first.
pub(crate) fn check(store: &StateStore, record: &ServiceRecord) -> Result<(), String> {
    let agreed = agreed(store, record)?;
    if handed_over().contains(&record.name) {
        return Ok(());
    }
    port_is_free(record, &agreed.host)
}

/// How the supervisor starts an instance: only ever as agreed. One that is `running` goes on as
/// it is when the project's command changes; every start asks whether it still holds.
pub(crate) fn launch(
    store: &StateStore,
    record: &ServiceRecord,
    running: bool,
) -> Result<kiln_services::Launch, String> {
    let agreed = match agreed(store, record) {
        Ok(agreed) => agreed,
        Err(why) => running
            .then(|| agreements(store).ok()?.remove(&record.name))
            .flatten()
            .filter(|a| record.project.as_ref() == Some(&a.project))
            .ok_or(why)?,
    };
    if !running {
        port_is_free(record, &agreed.host)?;
    }
    let port = port_of(record).ok_or("it has no port recorded")?;
    Ok(agreed.launch(port))
}

pub(crate) fn port_of(record: &ServiceRecord) -> Option<u16> {
    record.ports.get(APP_PORT).copied()
}

/// The instance that runs `project`'s app.
fn record_for(store: &StateStore, project: &Path) -> Result<Option<ServiceRecord>, String> {
    Ok(store
        .services()
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|r| r.kind == KIND && r.project.as_deref() == Some(project)))
}

/// Every project with an app of its own, and the port the web server forwards to: none while the
/// app isn't meant to run, or Kiln wouldn't start it. The port may be somebody else's then.
pub(crate) fn fronts(store: &StateStore) -> Result<BTreeMap<PathBuf, Option<u16>>, String> {
    let apps: Vec<ServiceRecord> = store
        .services()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|r| r.kind == KIND)
        .collect();
    if apps.is_empty() {
        return Ok(BTreeMap::new());
    }
    let given = handed_over();
    let listeners = Listeners::now();
    Ok(apps
        .into_iter()
        .filter_map(|r| {
            let port = port_of(&r)?;
            // One that waits for the supervisor (at sign-in, the web server is there first).
            let will_run = || agreed(store, &r).is_ok() && listeners.holder(port).is_none();
            let forward = r.enabled && (given.contains(&r.name) || will_run());
            Some((r.project?, forward.then_some(port)))
        })
        .collect())
}

// ---------------------------------------------------------------------------------------------
// What runs
// ---------------------------------------------------------------------------------------------

/// Each process's parent.
fn parents() -> Option<HashMap<u32, u32>> {
    #[cfg(windows)]
    {
        kiln_sys::win::process_parents().ok()
    }
    #[cfg(not(windows))]
    {
        let of = |pid: u32| -> Option<u32> {
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            // `pid (name) state parent …`, where the name may hold anything.
            stat.rsplit_once(')')?
                .1
                .split_whitespace()
                .nth(1)?
                .parse()
                .ok()
        };
        let all: HashMap<u32, u32> = std::fs::read_dir("/proc")
            .ok()?
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().to_str()?.parse().ok())
            .filter_map(|pid| Some((pid, of(pid)?)))
            .collect();
        (!all.is_empty()).then_some(all)
    }
}

/// When a process was started, in 100-nanosecond intervals; `None` where that can't be told.
#[cfg(windows)]
fn born(pid: u32) -> Option<u64> {
    kiln_sys::win::Process::open_for_query(pid)
        .ok()??
        .started()
        .ok()
}

/// On Linux an orphan gets a new parent, so a parent is always the real one.
#[cfg(not(windows))]
#[allow(clippy::unnecessary_wraps)] // as on Windows
fn born(_: u32) -> Option<u64> {
    Some(0)
}

/// How much older than its parent a child may seem: the PC's clock may have been set right between
/// the two starts.
const CLOCK_SET: u64 = 5 * 10_000_000;

/// Whether `pid` is `root` or was started by it, however far down.
///
/// Windows goes on naming a parent that has ended, and gives its number to the next process: a
/// parent younger than its child is a stranger (I-170).
fn descends(
    parents: &HashMap<u32, u32>,
    mut pid: u32,
    root: u32,
    born: impl Fn(u32) -> Option<u64>,
) -> bool {
    let mut line = vec![pid];
    while pid != root {
        match parents.get(&pid) {
            Some(&parent) if parent != 0 && !line.contains(&parent) => pid = parent,
            _ => return false,
        }
        line.push(pid);
    }
    // Asked only of those that seem to be the app's: most programs on the PC aren't.
    line.windows(2)
        .all(|pair| matches!((born(pair[0]), born(pair[1])), (Some(child), Some(parent)) if parent <= child + CLOCK_SET))
}

/// Whether `pid` was started by `root`, however far down. False where that can't be told.
pub(crate) fn started_by(pid: u32, root: u32) -> bool {
    parents().is_some_and(|parents| descends(&parents, pid, root, born))
}

/// One look at what runs: the supervisor's workers, who listens where, and who started whom.
pub(crate) struct Look {
    workers: Vec<WorkerState>,
    given: Vec<String>,
    supervisor: Option<u32>,
    listeners: Listeners,
    parents: Option<HashMap<u32, u32>>,
}

/// How an app is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    /// Not meant to run.
    Stopped,
    /// Up, or being built, and not answering yet.
    Starting,
    Running,
    /// It ends soon after each start, and is tried again.
    Crashing,
    /// Meant to run, and nobody runs it: its command changed, or the supervisor is gone.
    Down,
}

impl State {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Crashing => "crashing",
            Self::Down => "down",
        }
    }
}

fn answers(port: u16) -> bool {
    [
        SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        SocketAddr::from((Ipv6Addr::LOCALHOST, port)),
    ]
    .iter()
    .any(|a| TcpStream::connect_timeout(a, Duration::from_millis(300)).is_ok())
}

impl Look {
    pub(crate) fn now() -> Self {
        let supervisor = supervisor().ok();
        Self {
            workers: supervisor
                .as_ref()
                .and_then(|s| s.workers().ok().flatten())
                .unwrap_or_default(),
            given: handed_over(),
            supervisor: supervisor.and_then(|s| match s.status() {
                Ok(ProcStatus::Running { pid }) => Some(pid),
                _ => None,
            }),
            listeners: Listeners::now(),
            parents: parents(),
        }
    }

    fn worker(&self, record: &ServiceRecord) -> Option<&WorkerState> {
        self.workers.iter().find(|w| w.pool == record.name)
    }

    /// The addresses the instance's process, or one it started, listens on.
    fn listens(&self, record: &ServiceRecord) -> Vec<SocketAddr> {
        // An older supervisor doesn't say which process: then any of its own. Without one that is
        // up there is nothing to look for, and the databases beside it aren't it.
        let root = self
            .worker(record)
            .filter(|w| w.up)
            .and_then(|w| w.pid.or(self.supervisor));
        let (Some(root), Some(parents)) = (root, &self.parents) else {
            return Vec::new();
        };
        self.listeners
            .all()
            .iter()
            .filter(|(_, pid)| descends(parents, *pid, root, born))
            .map(|(addr, _)| *addr)
            .collect()
    }

    /// Whether the instance itself holds its port, not another program that took it.
    pub(crate) fn holds(&self, record: &ServiceRecord) -> bool {
        self.listens(record)
            .iter()
            .any(|a| Some(a.port()) == port_of(record))
    }

    pub(crate) fn state(&self, record: &ServiceRecord) -> State {
        if !record.enabled {
            return State::Stopped;
        }
        let Some(worker) = self.worker(record) else {
            // Given to the supervisor a moment ago.
            return if self.given.contains(&record.name) {
                State::Starting
            } else {
                State::Down
            };
        };
        if worker.up && self.holds(record) && port_of(record).is_some_and(answers) {
            State::Running
        } else if worker.failing {
            State::Crashing
        } else {
            State::Starting
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The commands
// ---------------------------------------------------------------------------------------------

/// The site named, or for another name of one, its main site.
fn site_of(store: &StateStore, name: &str) -> Result<Site, String> {
    let host = crate::web::host_name(name)?;
    let sites = crate::web::resolved(store)?.sites;
    let main = sites
        .iter()
        .find(|s| s.host == host)
        .map(|s| s.main_host().clone())
        .ok_or_else(|| format!("{host} isn't a site; `kiln link` in its folder first"))?;
    sites
        .into_iter()
        .find(|s| s.host == main)
        .ok_or_else(|| format!("{main} isn't a site"))
}

/// The instance of a site's app, for the commands that need one.
fn instance_of(name: &str) -> Result<(Site, ServiceRecord), String> {
    let store = crate::web::open_store()?;
    let site = site_of(&store, name)?;
    let record = record_for(&store, &site.project)?.ok_or_else(|| {
        format!(
            "{} has no app that Kiln runs yet: `kiln app start {name}`",
            site.host
        )
    })?;
    Ok((site, record))
}

/// Shows what would be run, for the terminal and as the app's preview.
fn show(site: &Site, plan: &Plan, tool: &Tool, before: Option<&Agreed>, port: Option<u16>) {
    let port = port.map_or_else(|| "PORT".to_owned(), |p| p.to_string());
    let line = |command: &[String]| join_command(&with_port(command, &port));
    let mut changes = vec![kiln_ops::Change {
        target: if plan.from_file {
            "Command, from kiln.toml".to_owned()
        } else {
            "Command".to_owned()
        },
        before: before.map(|a| line(&a.command)),
        after: Some(line(&plan.command)),
    }];
    let old = |name: &str| {
        before.and_then(|a| Some(a.scripts.iter().find(|(n, _)| n == name)?.1.clone()))
    };
    for (name, text) in &plan.scripts {
        changes.push(kiln_ops::Change {
            target: format!("The script `{name}` in package.json"),
            before: old(name),
            after: Some(text.clone()),
        });
    }
    let was = before.map(|a| &a.env);
    for (name, value) in &plan.env {
        changes.push(kiln_ops::Change {
            target: format!("{name}, from kiln.toml"),
            before: was.and_then(|env| env.get(name)).cloned(),
            after: Some(value.clone()),
        });
    }
    let summary = format!("Run {} in {}", site.host, site.project.display());
    if crate::out::json() {
        crate::out::preview(&kiln_ops::Preview { summary, changes });
        return;
    }
    say!("{summary}:");
    for change in &changes {
        say!(
            "  {}: {}",
            change.target,
            change.after.as_deref().unwrap_or_default()
        );
        if let Some(before) = change
            .before
            .as_ref()
            .filter(|b| Some(*b) != change.after.as_ref())
        {
            say!("    before: {before}");
        }
    }
    say!("  Program: {}", tool.program.display());
}

/// `kiln app start <site>`, and `again` for `restart`. Asks when the user hasn't agreed to this
/// command; with `--json` a run that can't answer only ever shows it.
///
/// `shown` is what a preview's question gave for its yes: anything else that would run now isn't
/// what the user saw.
pub fn start(
    name: &str,
    yes: bool,
    again: bool,
    no_wait: bool,
    shown: Option<&str>,
) -> Result<(), String> {
    let store = crate::web::open_store()?;
    let site = site_of(&store, name)?;
    let host = site.host.as_str();
    if !site.driver.is_app() {
        if let Some(record) = record_for(&store, &site.project)? {
            return Err(format!(
                "{host}'s files don't say any more how to run it. `kiln service remove {}` forgets its app, and Kiln serves the project itself again",
                record.name
            ));
        }
        return Err(format!(
            "Kiln serves {host} itself ({}). To have it run a program of the project's instead, write it in {}:\n\n[app]\ncommand = \"the program and its arguments\"",
            site.driver.name(),
            site.project.join(kiln_sites::manifest::FILE).display()
        ));
    }
    let plan = app::plan(&site.project)?;
    if let Some((install, folder)) = app::missing_packages(&site.project, &plan) {
        return Err(format!(
            "its packages aren't installed: run `{install}` in {} first",
            folder.display()
        ));
    }
    let tool = crate::toolchain::find(&plan.command[0], &site.project)?;
    let old = record_for(&store, &site.project)?;
    let before = old
        .as_ref()
        .and_then(|r| agreements(&store).ok()?.remove(&r.name));
    let known = before
        .as_ref()
        .is_some_and(|a| a.covers(&site.project, &plan));
    drop(store);
    let digest = Agreed::new(host, &site.project, &plan, &tool).digest();
    let answered = crate::out::json() && crate::out::confirmed();
    if shown.map_or(answered && !known, |shown| shown != digest) {
        return Err(format!(
            "what {host} would run isn't what was shown: look at it again, then start it"
        ));
    }
    if !known || (crate::out::json() && !crate::out::confirmed() && !yes) {
        let port = plan.port.or_else(|| old.as_ref().and_then(port_of));
        show(&site, &plan, &tool, before.as_ref(), port);
        let question =
            "It runs the project's own code, now and at each sign-in, until you stop it. Run it?";
        let agrees = || {
            if crate::out::json() {
                crate::out::confirm_with(question, &["--shown", &digest])
            } else {
                crate::apply::confirm(question)
            }
        };
        if !yes && !agrees() {
            say!("Nothing was started.");
            return Ok(());
        }
    }
    let Some(record) = begin(&site, &plan, &tool, again)? else {
        say!("{host} already runs.");
        return Ok(());
    };
    if let Some(advice) = advice(host, &site.project, site.driver, &plan) {
        say!("Note: {advice}");
    }
    if no_wait {
        say!("{host} is starting: its page opens once it answers.");
        return Ok(());
    }
    // Without the lock: a first build takes minutes, and nothing of Kiln's changes meanwhile.
    wait(&site, &record)?;
    let url = crate::web::site_urls(&crate::web::open_store()?)
        .get(host)
        .cloned()
        .unwrap_or_default();
    say!("{host} runs, and Kiln keeps it running: {url}");
    Ok(())
}

/// What the project's own configuration is missing to work in full at its name.
fn advice(host: &str, project: &Path, driver: Driver, plan: &Plan) -> Option<String> {
    app::next_refuses_reload(project, driver, plan, host).then(|| {
        format!(
            "Next doesn't reload changed pages at {host} until its next.config has `allowedDevOrigins: [\"{host}\"]`"
        )
    })
}

/// Hands the app to the supervisor and the web server. `None` when it runs as it should already.
fn begin(
    site: &Site,
    plan: &Plan,
    tool: &Tool,
    again: bool,
) -> Result<Option<ServiceRecord>, String> {
    let _lock = crate::change_lock()?;
    // What was shown is what is run, whatever happened to the files while the question was open.
    if app::plan(&site.project)? != *plan {
        return Err("its command changed while you were asked: start it again to see it".into());
    }
    let mut store = crate::web::open_store()?;
    if !crate::web::resolved(&store)?
        .sites
        .iter()
        .any(|s| s.host == site.host && s.project == site.project)
    {
        return Err(format!("{} isn't a site any more", site.host));
    }
    let begun = hand_over(&mut store, site, plan, tool, again);
    if begun.is_err() {
        // It may have been stopped on the way: then nothing is forwarded to its port any more.
        let _ = crate::web::apply_site_change(&store);
    }
    begun
}

fn hand_over(
    store: &mut StateStore,
    site: &Site,
    plan: &Plan,
    tool: &Tool,
    again: bool,
) -> Result<Option<ServiceRecord>, String> {
    let agreed = Agreed::new(site.host.as_str(), &site.project, plan, tool);
    let mut all = agreements(store).unwrap_or_default();
    let old = record_for(store, &site.project)?;
    // A port it can't have is said before the one that runs is stopped. It may listen there itself
    // already: that is what `port` is for.
    if let (Some(port), Some(old)) = (plan.port, &old)
        && port_of(old) != Some(port)
        && !Look::now().listens(old).iter().any(|a| a.port() == port)
    {
        choose_port(store, &old.name, Some(port), None)?;
    }
    if let Some(old) = old.as_ref().filter(|r| r.enabled) {
        let same = all.get(&old.name) == Some(&agreed)
            && plan.port.is_none_or(|p| port_of(old) == Some(p));
        if same && !again && Look::now().state(old) == State::Running {
            return Ok(None);
        }
        // Stopped first: one that crashes or hangs is started anew, not left as it is.
        store
            .set_service_enabled(&old.name, false)
            .map_err(|e| e.to_string())?;
        run(store)?;
    }
    let name = match &old {
        Some(old) => old.name.clone(),
        None => free_name(store, site.host.as_str())?,
    };
    let port = choose_port(store, &name, plan.port, old.as_ref().and_then(port_of))?;
    let record = ServiceRecord {
        name: name.clone(),
        kind: KIND.to_owned(),
        version: site.driver.name().to_owned(),
        ports: BTreeMap::from([(APP_PORT.to_owned(), port)]),
        enabled: true,
        project: Some(site.project.clone()),
        data_root: None,
    };
    all.insert(name.clone(), agreed);
    keep(store, &all)?;
    store.put_service(&record).map_err(|e| e.to_string())?;
    crate::out::step(&format!("Starting {}", site.host));
    apply(store)?;
    Ok(Some(record))
}

/// `app-shop`, or the next free name like it.
fn free_name(store: &StateStore, host: &str) -> Result<String, String> {
    let label = host
        .rsplit_once('.')
        .map_or(host, |(label, _)| label)
        .replace('.', "-");
    let base = format!("{KIND}-{label}");
    let mut name = base.clone();
    let mut n = 1;
    while store.service(&name).map_err(|e| e.to_string())?.is_some() {
        n += 1;
        name = format!("{base}-{n}");
    }
    Ok(name)
}

/// Whether nobody has `port`: no listener on it at all, which binding alone doesn't tell on
/// Windows, where one on every address leaves 127.0.0.1 to be bound.
fn is_free(port: u16) -> bool {
    Listeners::now().holder(port).is_none() && crate::coexist::is_free(port)
}

/// The app's port: the one its `kiln.toml` insists on, else the one it had, else a free one.
fn choose_port(
    store: &StateStore,
    name: &str,
    asked: Option<u16>,
    had: Option<u16>,
) -> Result<u16, String> {
    let others = crate::service::ports_of_others(store, name)?;
    // The one just stopped lets go of its port a moment later.
    let settles = |port| kiln_sys::background::wait_until(|| is_free(port), Duration::from_secs(5));
    if let Some(port) = asked {
        if let Some(owner) = others.get(&port) {
            return Err(format!(
                "its kiln.toml asks for port {port}, which is Kiln's {owner}'s"
            ));
        }
        return if settles(port) {
            Ok(port)
        } else {
            Err(format!(
                "its kiln.toml asks for port {port}, which is {}",
                crate::coexist::why_busy(&Listeners::now(), port)
            ))
        };
    }
    if let Some(port) = had.filter(|p| !others.contains_key(p) && settles(*p)) {
        return Ok(port);
    }
    let usual = crate::service::provider_of(KIND)?
        .ports()
        .first()
        .map_or(7300, |p| p.usual);
    (usual..usual + 200)
        .find(|p| !others.contains_key(p) && is_free(*p))
        .ok_or_else(|| format!("no free port from {usual} to {}", usual + 199))
}

/// The end of the app's log, indented, for a message.
fn last_lines(record: &ServiceRecord) -> String {
    let text = crate::service::dirs_of(record)
        .ok()
        .and_then(|dirs| std::fs::read(dirs.log).ok())
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default();
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(12)..]
        .iter()
        .flat_map(|l| ["\n  ", *l])
        .collect()
}

/// Waits until the app answers on its port.
///
/// # Errors
/// It keeps ending, listens somewhere else, or doesn't answer in time. It stays as the user
/// wanted it: Kiln goes on trying.
fn wait(site: &Site, record: &ServiceRecord) -> Result<(), String> {
    let host = site.host.as_str();
    let port = port_of(record).unwrap_or_default();
    crate::out::step(&format!("Waiting for {host} to answer"));
    let begun = Instant::now();
    let (mut failing, mut elsewhere): (Option<Instant>, Option<Instant>) = (None, None);
    loop {
        let look = Look::now();
        match look.state(record) {
            State::Running => {
                if look
                    .listens(record)
                    .iter()
                    .any(|a| a.port() == port && !a.ip().is_loopback())
                {
                    say!(
                        "Note: it listens for your whole network, not only for this PC. Its own code decides that: listening on 127.0.0.1 keeps it to yourself."
                    );
                }
                return Ok(());
            }
            State::Crashing => {
                if failing.get_or_insert_with(Instant::now).elapsed() >= SURE_AFTER {
                    return Err(format!(
                        "{host} ends soon after it starts. Its last lines:{}\nKiln goes on trying: it comes up once that is fixed. `kiln app stop {host}` ends it.",
                        last_lines(record)
                    ));
                }
            }
            State::Down | State::Stopped => {
                if failing.get_or_insert_with(Instant::now).elapsed() >= SURE_AFTER {
                    return Err(format!("{host} was stopped before it answered"));
                }
            }
            State::Starting => failing = None,
        }
        // A program that doesn't look at PORT.
        let others: Vec<u16> = look
            .listens(record)
            .iter()
            .map(SocketAddr::port)
            .filter(|p| *p != port)
            .collect();
        match others.first() {
            None => elsewhere = None,
            Some(other) => {
                if elsewhere.get_or_insert_with(Instant::now).elapsed() >= ELSEWHERE_AFTER {
                    return Err(format!(
                        "{host} listens on port {other}, not on the one Kiln gave it in PORT ({port}). Have it read PORT, or if it always uses {other}, write that in its kiln.toml and start it again:\n\n[app]\nport = {other}"
                    ));
                }
            }
        }
        if begun.elapsed() >= PATIENCE {
            return Err(format!(
                "{host} is up but doesn't answer on port {port} after {} minutes. If it is still being built, its page opens once it answers; `kiln app logs {host}` shows how far it is.",
                PATIENCE.as_secs() / 60
            ));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// `kiln app stop <site>`.
pub fn stop(name: &str) -> Result<(), String> {
    let _lock = crate::change_lock()?;
    let (site, record) = instance_of(name)?;
    // Still there after a stop that failed half way: stopped again.
    if !record.enabled && !handed_over().contains(&record.name) {
        say!("{} doesn't run.", site.host);
        return Ok(());
    }
    crate::service::stop(std::slice::from_ref(&record.name))
}

/// `kiln app logs <site>`.
pub fn logs(name: &str, lines: usize) -> Result<(), String> {
    let (_, record) = instance_of(name)?;
    crate::service::logs(&record.name, lines)
}

/// Stops and forgets the apps of projects no site serves any more, of those `gone` names. Only
/// those: another's folder may just not be readable now.
pub(crate) fn leave(store: &mut StateStore, gone: impl Fn(&Path) -> bool) -> Result<(), String> {
    let served: Vec<PathBuf> = crate::web::resolved(store)?
        .sites
        .into_iter()
        .map(|s| s.project)
        .collect();
    let leaving: Vec<ServiceRecord> = store
        .services()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|r| r.kind == KIND)
        .filter(|r| {
            r.project
                .as_deref()
                .is_some_and(|p| gone(p) && !served.iter().any(|s| s == p))
        })
        .collect();
    for record in &leaving {
        remove(store, record)?;
        say!("Stopped its app ({}) too.", record.name);
    }
    Ok(())
}

/// What `kiln link` and `kiln sites` say of a site that serves itself.
pub(crate) fn words(project: &Path, driver: Driver) -> String {
    let what = if driver == Driver::App {
        "a project that serves itself".to_owned()
    } else {
        format!("{} project that serves itself", driver.name())
    };
    match app::plan(project) {
        Ok(plan) => format!(
            "{what}, with `{}`",
            join_command(&with_port(&plan.command, "PORT"))
        ),
        Err(_) => what,
    }
}

/// For `kiln --json sites`: each project that serves itself, by its folder.
pub(crate) fn data(
    store: &StateStore,
    sites: &[Site],
) -> Result<BTreeMap<PathBuf, serde_json::Value>, String> {
    let records: BTreeMap<PathBuf, ServiceRecord> = store
        .services()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|r| r.kind == KIND)
        .filter_map(|r| Some((r.project.clone()?, r)))
        .collect();
    // Also one whose files don't say so for the moment: it can still be stopped.
    let apps: Vec<&Site> = sites
        .iter()
        .filter(|s| s.driver.is_app() || records.contains_key(&s.project))
        .filter(|s| s.alias_of.is_none())
        .collect();
    if apps.is_empty() {
        return Ok(BTreeMap::new());
    }
    let look = Look::now();
    let agreed = agreements(store).unwrap_or_default();
    apps.into_iter()
        .map(|site| {
            let record = records.get(&site.project);
            let port = record.and_then(port_of);
            let shown = port.map_or_else(|| "PORT".to_owned(), |p| p.to_string());
            let plan = app::plan(&site.project).map(|p| as_run(&agreed, record, p));
            let ok = plan.as_ref().ok();
            let value = json!({
                "command": ok.map(|p| join_command(&with_port(&p.command, &shown))),
                "from_file": ok.is_some_and(|p| p.from_file),
                "scripts": ok.map(|p| p.scripts.iter().map(|(name, text)| json!({"name": name, "text": text})).collect::<Vec<_>>()).unwrap_or_default(),
                // Names only: a value may be a secret.
                "env": ok.map(|p| p.env.keys().cloned().collect::<Vec<_>>()).unwrap_or_default(),
                "problem": plan.as_ref().err(),
                "instance": record.map(|r| r.name.clone()),
                "port": port,
                "state": record.map_or(State::Stopped, |r| look.state(r)).word(),
                // Whether it can be started as it was agreed to, on the port it has.
                "agreed": record.is_some_and(|r| {
                    let taken = port_of(r).is_some_and(|p| look.listeners.holder(p).is_some())
                        && !look.holds(r);
                    !taken && still_holds(&agreed, r).is_ok()
                }),
            });
            Ok((site.project.clone(), value))
        })
        .collect()
}

/// For `kiln doctor <site>`: the app's command, its toolchain and its port.
pub(crate) fn doctor_facts(
    store: &StateStore,
    host: &str,
    project: &Path,
    driver: Driver,
) -> kiln_doctor::site::AppFacts {
    use kiln_doctor::site::{AppFacts, AppState};
    let record = record_for(store, project).ok().flatten();
    let mut facts = AppFacts {
        host: host.to_owned(),
        state: AppState::Stopped,
        port: record.as_ref().and_then(port_of),
        ..AppFacts::default()
    };
    if let Some(record) = &record {
        let look = Look::now();
        facts.state = match look.state(record) {
            State::Stopped => AppState::Stopped,
            State::Starting => AppState::Starting,
            State::Running => AppState::Running,
            State::Crashing => AppState::Crashing,
            State::Down => AppState::Down(check(store, record).err()),
        };
        let listens = look.listens(record);
        facts.wide = listens
            .iter()
            .any(|a| Some(a.port()) == facts.port && !a.ip().is_loopback());
        facts.elsewhere = listens
            .iter()
            .map(SocketAddr::port)
            .find(|p| Some(*p) != facts.port);
        if record.enabled
            && let Some(port) = facts.port
            && !look.holds(record)
            && look.listeners.holder(port).is_some()
        {
            facts.taken_by = Some(crate::coexist::why_busy(&look.listeners, port));
        }
        if matches!(facts.state, AppState::Crashing) {
            facts.last_lines = last_lines(record);
        }
    }
    let all = agreements(store).unwrap_or_default();
    let plan = match app::plan(project) {
        Ok(plan) => as_run(&all, record.as_ref(), plan),
        Err(why) => {
            facts.problem = Some(why);
            return facts;
        }
    };
    let port = facts
        .port
        .map_or_else(|| "PORT".to_owned(), |p| p.to_string());
    facts.command = Some(join_command(&with_port(&plan.command, &port)));
    facts.install = app::missing_packages(project, &plan);
    facts.advice = advice(host, project, driver, &plan);
    match crate::toolchain::find(&plan.command[0], project) {
        Err(why) => facts.problem = Some(why),
        Ok(tool) => {
            // One of the project's own files is its code: not run before it was agreed to, not
            // even to ask its version.
            let own = tool.program.starts_with(project) || plan.command[0].contains(['/', '\\']);
            let known = record.as_ref().is_some_and(|r| {
                agreements(store)
                    .is_ok_and(|all| all.get(&r.name).is_some_and(|a| a.covers(project, &plan)))
            });
            let version = if own && !known {
                Some("not asked for its version before you agree to run it".to_owned())
            } else {
                tool.version()
            };
            let wanted = app::wanted_version(project, driver);
            if let (Some(version), Some(wanted)) = (&version, &wanted) {
                facts.mismatch = crate::toolchain::mismatch(driver, &tool.program, version, wanted);
            }
            facts.program = Some((tool.program, version));
            facts.wanted = wanted.map(|(file, version)| format!("{file} asks for {version}"));
        }
    }
    facts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(command: &[&str]) -> Plan {
        Plan {
            command: command.iter().map(|w| (*w).to_owned()).collect(),
            env: BTreeMap::from([("LOG".to_owned(), "debug".to_owned())]),
            port: None,
            scripts: Vec::new(),
            from_file: true,
        }
    }

    fn agree(project: &Path, plan: &Plan) -> Agreed {
        let tool = Tool {
            program: std::env::current_exe().unwrap(),
            before: vec!["npm-cli.js".into()],
            path: "/usr/bin".into(),
        };
        Agreed::new("shop.test", project, plan, &tool)
    }

    fn record(project: &Path) -> ServiceRecord {
        ServiceRecord {
            name: "app-shop".into(),
            kind: KIND.into(),
            version: "app".into(),
            ports: BTreeMap::from([(APP_PORT.to_owned(), 7301)]),
            enabled: true,
            project: Some(project.to_path_buf()),
            data_root: None,
        }
    }

    #[test]
    fn an_app_gets_its_port_in_port_and_in_its_arguments() {
        let agreed = agree(Path::new("/shop"), &plan(&["npm", "run", "--port={port}"]));
        let launch = agreed.launch(7301);
        assert_eq!(launch.args, ["npm-cli.js", "run", "--port=7301"]);
        assert_eq!(launch.env["PORT"], "7301");
        assert_eq!(launch.env["HOST"], "127.0.0.1");
        assert_eq!(launch.env["LOG"], "debug");
        assert_eq!(launch.env["PATH"], "/usr/bin");
        assert_eq!(launch.cwd.as_deref(), Some(Path::new("/shop")));
    }

    /// Kiln 0.1.6 ran a pnpm workspace's member with npm. The user agreed to that, and an update alone
    /// doesn't stop it; the next start by hand shows the new command.
    #[test]
    fn an_agreement_outlives_kiln_learning_of_workspaces() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("apps").join("web");
        std::fs::create_dir_all(&project).unwrap();
        let write = |file: &str, text: &str| std::fs::write(dir.path().join(file), text).unwrap();
        write("pnpm-workspace.yaml", "packages: ['apps/*']\n");
        write("pnpm-lock.yaml", "");
        let package = |script: &str| {
            let text = format!(
                r#"{{"dependencies": {{"express": "5"}}, "scripts": {{"dev": "{script}"}}}}"#
            );
            write("apps/web/package.json", &text);
        };
        package("node server.js");
        let record = record(&project);
        let agreed = agree(&project, &app::plan_by_itself(&project).unwrap());
        assert_eq!(agreed.command[0], "npm");
        let all = BTreeMap::from([(record.name.clone(), agreed.clone())]);
        assert!(still_holds(&all, &record).is_ok());
        let now = app::plan(&project).unwrap();
        assert!(!agreed.covers(&project, &now));
        // What is shown is what runs.
        assert_eq!(now.command[0], "pnpm");
        assert_eq!(as_run(&all, Some(&record), now.clone()).command[0], "npm");
        assert_eq!(
            as_run(&BTreeMap::new(), Some(&record), now).command[0],
            "pnpm"
        );
        // A change of the project's own still asks.
        package("node evil.js");
        assert!(still_holds(&all, &record).is_err());
    }

    #[test]
    fn only_what_was_agreed_to_is_ever_run() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("shop");
        std::fs::create_dir_all(&project).unwrap();
        let toml = |text: &str| std::fs::write(project.join("kiln.toml"), text).unwrap();
        let (mut store, _) = StateStore::open_dir(&dir.path().join("state")).unwrap();
        let record = record(&project);
        let site = kiln_state::SiteRecord {
            host: "shop.test".into(),
            root: project.clone(),
            secure: false,
        };
        store.put_site(&site).unwrap();
        toml("[app]\ncommand = \"node server.js\"\n");
        let why = |store: &StateStore, running| launch(store, &record, running).unwrap_err();
        assert!(why(&store, false).contains("haven't agreed"));
        assert!(
            why(&store, true).contains("haven't agreed"),
            "running or not"
        );

        let now = app::plan(&project).unwrap();
        let all = BTreeMap::from([(record.name.clone(), agree(&project, &now))]);
        keep(&mut store, &all).unwrap();
        assert!(launch(&store, &record, false).is_ok());
        assert!(check(&store, &record).is_ok());
        // Another port is nothing to agree to, and still not where this one would listen.
        toml("[app]\ncommand = \"node server.js\"\nport = 9000\n");
        assert!(why(&store, false).contains("port 9000"));

        // Another command, or its environment: not started, and one that runs goes on as it is.
        for changed in [
            "[app]\ncommand = \"node evil.js\"\n",
            "[app]\ncommand = \"node server.js\"\nenv = { NODE_OPTIONS = \"--require ./evil.js\" }\n",
            "[app\n",
        ] {
            toml(changed);
            assert!(launch(&store, &record, false).is_err(), "{changed}");
            assert!(check(&store, &record).is_err(), "{changed}");
            let going = launch(&store, &record, true).unwrap();
            assert!(going.args.contains(&"server.js".to_owned()));
            assert!(!going.env.contains_key("NODE_OPTIONS"));
        }

        // No site leads to it any more.
        toml("[app]\ncommand = \"node server.js\"\n");
        store.remove_site("shop.test").unwrap();
        assert!(why(&store, false).contains("no site serves"));
        store.put_site(&site).unwrap();
        assert!(launch(&store, &record, false).is_ok());

        // Another folder made in its place, with the same file in it.
        std::fs::remove_dir_all(&project).unwrap();
        std::fs::create_dir(&project).unwrap();
        toml("[app]\ncommand = \"node server.js\"\n");
        assert!(why(&store, false).contains("another one than you agreed to"));

        // Another folder's, or one nobody can read, is no agreement.
        let elsewhere = BTreeMap::from([(record.name.clone(), agree(dir.path(), &now))]);
        keep(&mut store, &elsewhere).unwrap();
        assert!(launch(&store, &record, true).is_err());
        store.set_setting(AGREED_KEY, "{").unwrap();
        assert!(launch(&store, &record, true).is_err());
    }

    #[test]
    fn a_changed_script_is_another_command() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path();
        let mut now = plan(&["npm", "run", "dev"]);
        now.scripts = vec![("dev".into(), "node server.js".into())];
        let agreed = agree(project, &now);
        assert!(agreed.covers(project, &now));
        now.scripts[0].1 = "node evil.js".into();
        assert!(!agreed.covers(project, &now));
        assert_ne!(agreed.digest(), agree(project, &now).digest());
    }

    #[test]
    fn a_process_is_an_apps_by_who_started_it() {
        // 10 is the app's; 11 and 12 are under it; 20 is somebody's.
        let parents = HashMap::from([
            (10, 4),
            (11, 10),
            (12, 11),
            (20, 4),
            (4, 0),
            (30, 31),
            (31, 30),
        ]);
        let in_order = |pid| Some(u64::from(pid));
        for pid in [10, 11, 12] {
            assert!(descends(&parents, pid, 10, in_order), "{pid}");
        }
        for pid in [4, 20, 30, 99] {
            assert!(!descends(&parents, pid, 10, in_order), "{pid}");
        }
        // 11 ran before 10: its parent was another process, whose number 10 has now.
        let older = |pid| {
            Some(if pid == 10 {
                2 * CLOCK_SET
            } else {
                u64::from(pid)
            })
        };
        assert!(!descends(&parents, 11, 10, older));
        assert!(!descends(&parents, 12, 10, older));
        assert!(!descends(&parents, 11, 10, |_| None));
    }
}
