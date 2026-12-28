//! `kiln service …` and `kiln services up|down` ([ADR 0035], [ADR 0036]): service instances,
//! recorded in the state database and run by a second `kiln-supervisor`.
//!
//! [ADR 0035]: ../../../docs/adr/0035-services.md
//! [ADR 0036]: ../../../docs/adr/0036-service-framework.md

use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use kiln_services::{InstanceDirs, ServiceProvider};
use kiln_state::{ServiceRecord, StateStore};
use kiln_supervisor::handle::SupervisorHandle;
use kiln_supervisor::{PoolSpec, Pools};
use kiln_sys::background::ProcStatus;

/// How long services get to start listening: a first database start can be slow.
const READY_TIMEOUT: Duration = Duration::from_secs(60);
/// How far above its usual port Kiln looks for a free one.
const PORT_SEARCH: u16 = 100;

/// `<local data>/services`.
pub(crate) fn services_dir() -> Result<PathBuf, String> {
    Ok(kiln_state::default_local_dir()
        .ok_or("cannot determine Kiln's local data directory")?
        .join("services"))
}

/// `<local data>/processes`: each dev process's own folder, apart from services ([ADR 0092]
/// §3).
///
/// [ADR 0092]: ../../../docs/adr/0092-process-logs-and-folders.md
pub(crate) fn processes_dir() -> Result<PathBuf, String> {
    Ok(kiln_state::default_local_dir()
        .ok_or("cannot determine Kiln's local data directory")?
        .join("processes"))
}

/// The supervisor that runs services, separate from the PHP one ([ADR 0036] §1).
///
/// [ADR 0036]: ../../../docs/adr/0036-service-framework.md
pub(crate) fn supervisor() -> Result<SupervisorHandle, String> {
    let exe = kiln_supervisor::handle::default_exe().map_err(|e| e.to_string())?;
    Ok(SupervisorHandle::for_programs(
        exe,
        services_dir()?.join("supervisor"),
        "services",
        READY_TIMEOUT,
    ))
}

pub(crate) fn provider_of(kind: &str) -> Result<&'static dyn ServiceProvider, String> {
    kiln_services::provider(kind).ok_or_else(|| {
        // The user's own, with something wrong in its file.
        if let Some((_, Err(why))) = kiln_services::defined::all()
            .into_iter()
            .find(|(k, _)| k == kind)
        {
            return format!("{kind}.toml, your service of that name, can't be read: {why}");
        }
        let known: Vec<_> = kiln_services::addable()
            .map(ServiceProvider::kind)
            .collect();
        format!(
            "Kiln has no service called {kind}; it has: {}",
            known.join(", ")
        )
    })
}

pub(crate) fn dirs_of(record: &ServiceRecord) -> Result<InstanceDirs, String> {
    // A server Kiln doesn't run (ADR 0091): its tools and login.
    if record.version == crate::external::VERSION
        && let Some(e) = crate::external::get(&record.name)
    {
        return crate::external::dirs(&record.name, &e);
    }
    dirs_at(record, &record.version)
}

/// An instance's folders with the binaries of `version`: its own when updating it or going
/// back. Every instance folder is decided here ([ADR 0092] §3, §5): a dev process's in
/// `processes`, a service's in the data folder it was made in, or else in `services`.
///
/// [ADR 0092]: ../../../docs/adr/0092-process-logs-and-folders.md
pub(crate) fn dirs_at(record: &ServiceRecord, version: &str) -> Result<InstanceDirs, String> {
    let services = services_dir()?;
    let folder = if record.project.is_some() {
        let folder = processes_dir()?.join(&record.name);
        // One made before ADR 0092 stays in `services` until it is moved there
        // (`move_to_processes`).
        let old = services.join(&record.name);
        if !folder.exists() && old.is_dir() {
            old
        } else {
            folder
        }
    } else {
        record
            .data_root
            .as_deref()
            .unwrap_or(&services)
            .join(&record.name)
    };
    Ok(InstanceDirs::in_folder(
        &services,
        &folder,
        &record.kind,
        version,
        &record.name,
    ))
}

/// The setting: the folder new service instances are made in ([ADR 0092] §5).
///
/// [ADR 0092]: ../../../docs/adr/0092-process-logs-and-folders.md
const DATA_FOLDER_KEY: &str = "services.data_folder";

/// The folder the user chose for new services' data, if any.
pub(crate) fn data_folder(store: &StateStore) -> Result<Option<PathBuf>, String> {
    Ok(store
        .setting(DATA_FOLDER_KEY)
        .map_err(|e| e.to_string())?
        .map(PathBuf::from))
}

/// The folder a new instance is made in, if not Kiln's own (ADR 0092 §5): the one chosen
/// for it, else the one chosen for new services; checked. A dev process has none.
fn data_root_for(
    store: &StateStore,
    in_project: bool,
    chosen: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    if in_project {
        return Ok(None);
    }
    let root = match chosen {
        Some(folder) => Some(folder.to_path_buf()),
        None => data_folder(store)?,
    };
    root.map(|r| check_data_folder(&r)).transpose()
}

/// Whether Kiln can keep services' data in `folder`: an absolute path on a local drive, which
/// it can create and write to. Returns the folder as it will be kept.
fn check_data_folder(folder: &Path) -> Result<PathBuf, String> {
    if !folder.is_absolute() {
        return Err(format!(
            "{} isn't a full path, such as D:\\KilnData",
            folder.display()
        ));
    }
    let text = folder.to_string_lossy();
    if text.starts_with("\\\\") || text.starts_with("//") {
        return Err(
            "a network folder can't hold a database's files safely: choose one on this PC"
                .to_owned(),
        );
    }
    std::fs::create_dir_all(folder)
        .map_err(|e| format!("cannot create {}: {e}", folder.display()))?;
    let probe = folder.join(".kiln-write-test");
    std::fs::write(&probe, b"")
        .map_err(|e| format!("Kiln can't write in {}: {e}", folder.display()))?;
    let _ = std::fs::remove_file(&probe);
    Ok(folder.to_path_buf())
}

/// `kiln service data-folder [<folder>|--default]`: where new services keep their data
/// ([ADR 0092] §5). Existing instances stay where they are.
///
/// [ADR 0092]: ../../../docs/adr/0092-process-logs-and-folders.md
pub fn set_data_folder(folder: Option<&Path>, default: bool) -> Result<(), String> {
    let mut store = crate::web::open_store()?;
    let services = services_dir()?;
    if default {
        store
            .remove_setting(DATA_FOLDER_KEY)
            .map_err(|e| e.to_string())?;
        say!("New services keep their data in {}.", services.display());
    } else if let Some(folder) = folder {
        let folder = check_data_folder(folder)?;
        store
            .set_setting(DATA_FOLDER_KEY, &folder.to_string_lossy())
            .map_err(|e| e.to_string())?;
        say!("New services keep their data in {}.", folder.display());
    } else {
        let chosen = data_folder(&store)?;
        if crate::out::json() {
            crate::out::data(serde_json::json!({ "folder": chosen, "default": services }));
            return Ok(());
        }
        say!(
            "New services keep their data in {}.",
            chosen.as_deref().unwrap_or(&services).display()
        );
        return Ok(());
    }
    let elsewhere = store
        .services()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|r| r.project.is_none() && r.version != crate::external::VERSION)
        .count();
    if elsewhere > 0 {
        say!("The {elsewhere} existing one(s) stay where they are.");
    }
    Ok(())
}

/// Moves dev process `name`, made before [ADR 0092], from `services/<name>` to
/// `processes/<name>`: its log, and a tunnel's or Stripe's config. Called only while it isn't
/// running: a running one's log is open, and a new log path would restart it. Returns whether
/// it moved.
///
/// [ADR 0092]: ../../../docs/adr/0092-process-logs-and-folders.md
fn move_to_processes(services: &Path, processes: &Path, name: &str) -> bool {
    let (old, new) = (services.join(name), processes.join(name));
    // A failure (a file still open) leaves it where it is, used there, for next time.
    old.is_dir()
        && !new.exists()
        && std::fs::create_dir_all(processes).is_ok()
        && kiln_sys::rename_replace(&old, &new).is_ok()
}

pub(crate) fn record_of(store: &StateStore, name: &str) -> Result<ServiceRecord, String> {
    if let Some(record) = store.service(name).map_err(|e| e.to_string())? {
        return Ok(record);
    }
    // A server Kiln doesn't run, attached by the user (ADR 0091).
    crate::external::all(store)
        .get(name)
        .map(|e| crate::external::record(name, e))
        .ok_or_else(|| format!("no service called {name} (see `kiln service list`)"))
}

/// Writes the provider's config for the instance, if it has one.
fn write_config(
    provider: &dyn ServiceProvider,
    dirs: &InstanceDirs,
    ports: &BTreeMap<String, u16>,
) -> Result<(), String> {
    let Some(text) = provider.config(dirs, ports) else {
        return Ok(());
    };
    let path = dirs.config();
    std::fs::create_dir_all(dirs.instance())
        .map_err(|e| format!("cannot create {}: {e}", dirs.instance().display()))?;
    std::fs::write(&path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    // The user's own file (ADR 0089 §1), made once so Kiln's config can include it.
    if let Some(user) = provider.user_config(dirs)
        && user.starts_with(dirs.instance())
        && user.parent() == Some(dirs.instance())
        && !user.exists()
    {
        std::fs::write(
            &user,
            "[mysqld]\n# Your own settings for this instance, e.g. max_connections=300.\n# Kiln reads them before its own: its port, address and folders win.\n",
        )
        .map_err(|e| format!("cannot write {}: {e}", user.display()))?;
    }
    Ok(())
}

/// pgAdmin's list of Kiln's PostgreSQL instances (ADR 0071), which its launcher loads before
/// each start: one added since shows after a restart of pgAdmin.
fn write_pgadmin_servers(store: &StateStore, dirs: &InstanceDirs) -> Result<(), String> {
    let postgres = provider_of("postgres")?;
    let role = postgres.ports().first().map_or("postgres", |p| p.role);
    let instances: Vec<(String, u16)> = store
        .services()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|r| r.kind == "postgres")
        .filter_map(|r| r.ports.get(role).map(|&port| (r.name.clone(), port)))
        .collect();
    let path = kiln_services::pgadmin::servers_file(dirs);
    std::fs::create_dir_all(&dirs.data)
        .map_err(|e| format!("cannot create {}: {e}", dirs.data.display()))?;
    std::fs::write(&path, kiln_services::pgadmin::servers_json(&instances))
        .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// The PHP or Node executable Kiln picks for `project`, as `provider` runs on
/// ([ADR 0060] §1).
///
/// [ADR 0060]: ../../../docs/adr/0060-dev-processes.md
fn runtime_for(
    store: &StateStore,
    provider: &dyn ServiceProvider,
    project: &Path,
) -> Result<PathBuf, String> {
    match provider.runtime() {
        kiln_services::Runtime::Php => kiln_runtime::php_for_dir(store, project)
            .map_err(|e| e.to_string())?
            .php
            .php
            .map(|php| php.dir.join(kiln_php::PHP_EXE))
            .ok_or_else(|| {
                format!(
                    "Kiln has no PHP for {}: `kiln php install` first",
                    project.display()
                )
            }),
        kiln_services::Runtime::Node => {
            let local = kiln_state::default_local_dir()
                .ok_or("cannot determine Kiln's local data directory")?;
            let installed = kiln_node::installed(&local.join(kiln_runtime::node::NODE_DIR));
            let default = store
                .setting(kiln_runtime::node::DEFAULT_KEY)
                .map_err(|e| e.to_string())?;
            kiln_runtime::node::node_for_dir(&installed, default.as_deref(), project)
                .node
                .map(|node| node.node_exe())
                .ok_or_else(|| {
                    format!(
                        "Kiln has no Node for {}: `kiln node install` first",
                        project.display()
                    )
                })
        }
        // Installed when it was added (ADR 0073).
        kiln_services::Runtime::Own => {
            let release = kiln_services::release_for_this_platform(provider, None)
                .ok_or_else(|| format!("{} has no build for this PC", provider.display_name()))?;
            Ok(provider.executable(
                &services_dir()?
                    .join("bin")
                    .join(provider.kind())
                    .join(release.version),
            ))
        }
        // Agreed to by the user, not picked here (ADR 0102).
        kiln_services::Runtime::Project => provider.project_version(project).map(PathBuf::from),
    }
}

/// How a service that runs in a project starts: in its folder, with the PHP or Node Kiln picks
/// there.
fn project_launch(
    store: &StateStore,
    provider: &dyn ServiceProvider,
    record: &ServiceRecord,
) -> Result<kiln_services::Launch, String> {
    let project = record
        .project
        .as_deref()
        .ok_or("it has no project folder recorded")?;
    if !project.is_dir() {
        return Err(format!("{} is gone", project.display()));
    }
    let runtime = runtime_for(store, provider, project)?;
    let mut launch = provider
        .project_launch(project, &runtime, &record.ports)
        .ok_or_else(|| "it has no way to start".to_owned())?;
    if provider.shares_site() {
        launch.args.extend(share_args(store, record, project)?);
    }
    Ok(launch)
}

/// Where a tunnel forwards (ADR 0076): Kiln's web server on loopback, with the site's name as
/// the host; a secure site over HTTPS, its certificate Kiln's own. And an empty config of
/// Kiln's, so the user's own `~/.cloudflared/config.yml` never applies.
fn share_args(
    store: &StateStore,
    record: &ServiceRecord,
    project: &Path,
) -> Result<Vec<String>, String> {
    let site = crate::web::resolved(store)?
        .sites
        .into_iter()
        .find(|s| s.alias_of.is_none() && s.project == project)
        .ok_or_else(|| format!("no site serves {}", project.display()))?;
    let host = site.host.as_str().to_owned();
    let dirs = dirs_of(record)?;
    std::fs::create_dir_all(&dirs.data)
        .map_err(|e| format!("cannot create {}: {e}", dirs.data.display()))?;
    let config = dirs.data.join("cloudflared.yml");
    std::fs::write(
        &config,
        "# Kiln's own (ADR 0076): no tunnel of the user's applies.
{}
",
    )
    .map_err(|e| format!("cannot write {}: {e}", config.display()))?;
    let mut args = vec!["--config".to_owned(), config.to_string_lossy().into_owned()];
    if site.secure {
        let port = crate::coexist::planned_port(store, &crate::coexist::HTTPS).unwrap_or(443);
        args.extend([
            "--url".to_owned(),
            format!("https://127.0.0.1:{port}"),
            "--no-tls-verify".to_owned(),
            "--origin-server-name".to_owned(),
            host.clone(),
        ]);
    } else {
        let port = crate::coexist::planned_port(store, &crate::coexist::HTTP).unwrap_or(80);
        args.extend(["--url".to_owned(), format!("http://127.0.0.1:{port}")]);
    }
    args.extend(["--http-host-header".to_owned(), host]);
    Ok(args)
}

/// What the supervisor has now, while it runs.
fn given() -> Pools {
    let of = || {
        let supervisor = supervisor().ok()?;
        matches!(supervisor.status(), Ok(ProcStatus::Running { .. }))
            .then(|| supervisor.pools().ok().flatten())
            .flatten()
    };
    of().unwrap_or_default()
}

/// The pool that runs `record` now, if it is of a kind that isn't Kiln's own and is on the ports it
/// should be: a changed, wrong or missing file counts from its next start, not when another
/// service's does.
fn goes_on(current: &Pools, record: &ServiceRecord) -> Option<PoolSpec> {
    let kilns = kiln_services::providers()
        .iter()
        .any(|p| p.kind() == record.kind);
    let pool = current.pools.iter().find(|p| p.id == record.name)?;
    let spec = pool.program_spec.as_ref()?;
    let on: std::collections::BTreeSet<u16> = pool
        .workers
        .iter()
        .map(|w| w.port)
        .chain(spec.also_listens.iter().copied())
        .collect();
    (!kilns && on == record.ports.values().copied().collect()).then(|| pool.clone())
}

/// `record` with a port for each its kind has now, kept: the user's file may name others than when
/// it was added (ADR 0110). Kiln's own kinds have what they were added with.
fn with_its_ports(
    store: &StateStore,
    provider: &dyn ServiceProvider,
    mut record: ServiceRecord,
) -> Result<ServiceRecord, (String, String)> {
    let roles: Vec<&str> = provider.ports().iter().map(|p| p.role).collect();
    let same = roles.len() == record.ports.len()
        && roles.iter().all(|role| record.ports.contains_key(*role));
    if !provider.defined() || same {
        return Ok(record);
    }
    let name = record.name.clone();
    let fit = || -> Result<ServiceRecord, String> {
        record
            .ports
            .retain(|role, _| roles.contains(&role.as_str()));
        let mut taken = ports_of_others(store, &record.name)?;
        for port in record.ports.values() {
            taken.insert(*port, format!("Kiln's {}", record.name));
        }
        for (role, port) in free_ports_for(provider, &record.ports, &taken)? {
            record.ports.insert(role, port);
        }
        crate::web::open_store()?
            .put_service(&record)
            .map_err(|e| e.to_string())?;
        say!(
            "{} has the ports its file names now: {}.",
            record.name,
            describe_ports(provider, &record.ports)
        );
        Ok(record)
    };
    fit().map_err(|why| (name, why))
}

/// A free port for each role of `provider` that isn't in `has`: the usual one, or the next.
fn free_ports_for(
    provider: &dyn ServiceProvider,
    has: &BTreeMap<String, u16>,
    taken: &BTreeMap<u16, String>,
) -> Result<BTreeMap<String, u16>, String> {
    let mut new = BTreeMap::new();
    for role in provider.ports() {
        if has.contains_key(role.role) {
            continue;
        }
        let port = (role.usual..role.usual.saturating_add(PORT_SEARCH))
            .find(|&p| is_free(p) && !taken.contains_key(&p) && !new.values().any(|&n| n == p))
            .ok_or_else(|| format!("no free port from {} for {}", role.usual, role.role))?;
        new.insert(role.role.to_owned(), port);
    }
    Ok(new)
}

/// What the supervisor should run: every enabled instance but projects' own apps, which have a
/// supervisor of their own ([`crate::site_app::apply`]).
fn desired(store: &StateStore) -> Result<Pools, String> {
    let mut pools = Vec::new();
    // What runs now; unknown (a supervisor too old to say, a status that can't be read)
    // counts as all of it.
    let running = supervisor().ok().and_then(|s| s.workers().ok().flatten());
    let folders = services_dir().and_then(|s| Ok((s, processes_dir()?)));
    let current = given();
    for record in services_of(store)? {
        if let (Some(running), Ok((services, processes))) = (&running, &folders)
            && record.project.is_some()
            && !running.iter().any(|w| w.pool == record.name)
        {
            move_to_processes(services, processes, &record.name);
        }
        if !record.enabled {
            continue;
        }
        // One of the user's own that runs goes on as it is, whatever became of its file (ADR 0110).
        if let Some(as_it_is) = goes_on(&current, &record) {
            pools.push(as_it_is);
            continue;
        }
        // One the user defined whose file is wrong or gone (ADR 0110) is only its own trouble.
        let provider = match provider_of(&record.kind) {
            Ok(provider) => provider,
            Err(why) => {
                say!("Note: {} isn't started: {why}.", record.name);
                continue;
            }
        };
        let record = match with_its_ports(store, provider, record) {
            Ok(record) => record,
            Err((name, why)) => {
                say!("Note: {name} isn't started: {why}.");
                continue;
            }
        };
        let dirs = dirs_of(&record)?;
        let launch = if provider.runs_in_project() {
            // The project's PHP as it is now (ADR 0047): a site pinned to another version
            // brings its Reverb along. A project that can't run is skipped, not fatal.
            match project_launch(store, provider, &record) {
                Ok(launch) => launch,
                Err(why) => {
                    say!("Note: {} isn't started: {why}.", record.name);
                    continue;
                }
            }
        } else {
            // A version unpacked by an older Kiln without what it now needs is unpacked again
            // (from the download cache when it's there).
            // A failure (offline, no cache, files in use) skips only that instance, as a
            // project that can't run does.
            if !provider.installed(&dirs.bin)
                && let Err(why) = release_of(provider, Some(&record.version))
                    .and_then(|release| install_binaries(provider, release, &dirs.bin))
            {
                say!(
                    "Note: {} isn't started: its program is missing or incomplete, and couldn't be put back: {why}.",
                    record.name
                );
                continue;
            }
            // Rewritten before every start, so a changed port takes effect. One whose folder
            // can't be written (a chosen data folder's drive gone, ADR 0092 §5) is skipped,
            // not fatal to the others.
            if let Err(why) = write_config(provider, &dirs, &record.ports) {
                say!("Note: {} isn't started: {why}.", record.name);
                continue;
            }
            if record.kind == "pgadmin" {
                write_pgadmin_servers(store, &dirs)?;
            }
            provider.launch(&dirs, &record.ports)
        };
        // A process that listens on nothing (a queue worker, ADR 0060) runs on port 0.
        let main = match provider.ports().first() {
            None => 0,
            Some(p) => record
                .ports
                .get(p.role)
                .copied()
                .ok_or_else(|| format!("{} has no main port recorded", record.name))?,
        };
        let also_listens = record
            .ports
            .values()
            .copied()
            .filter(|&p| p != main)
            .collect();
        pools.push(PoolSpec::program(
            record.name.clone(),
            launch.program,
            main,
            kiln_supervisor::pools::ProgramSpec {
                args: launch.args,
                env: launch.env,
                cwd: launch.cwd,
                log: dirs.log,
                stop_command: launch.stop_command,
                stop_signal: provider.stop_signal(&record.ports).map(stop_signal),
                also_listens,
                app: false,
            },
        ));
    }
    Ok(Pools { pools })
}

/// Every instance but projects' own apps.
fn services_of(store: &StateStore) -> Result<Vec<ServiceRecord>, String> {
    let mut all = store.services().map_err(|e| e.to_string())?;
    all.retain(|r| !is_app(r));
    Ok(all)
}

/// Whether an instance is a project's own app (ADR 0102): run by itself, never with the services.
fn is_app(record: &ServiceRecord) -> bool {
    record.kind == crate::site_app::KIND
}

/// A service's stop signal as the supervisor reads it.
fn stop_signal(signal: kiln_services::StopSignal) -> kiln_supervisor::pools::StopSignal {
    use kiln_supervisor::pools::StopSignal as To;
    match signal {
        kiln_services::StopSignal::Event(names) => To::Event(names),
        kiln_services::StopSignal::Line { port, text } => To::Line { port, text },
        kiln_services::StopSignal::PostgresPipe => To::PostgresPipe,
    }
}

/// Brings the running services in line with the enabled instances: starts or updates the
/// supervisor, or stops it when nothing should run. Refuses first if another program has
/// taken one of their ports ([ADR 0037] §3).
///
/// [ADR 0037]: ../../../docs/adr/0037-service-ports-and-coexistence.md
pub(crate) fn apply(store: &StateStore) -> Result<(), String> {
    let pools = desired(store)?;
    let supervisor = supervisor()?;
    // What ran before, to wait for what no longer should: the supervisor stops programs in
    // the background, and a stopped service must really be gone before the command ends.
    let before = supervisor.pools().ok().flatten().unwrap_or_default();
    if pools.pools.is_empty() {
        supervisor.stop().map_err(|e| e.to_string())?;
    } else {
        check_ports(store)?;
        let log_from = std::fs::metadata(supervisor.log_path()).map_or(0, |m| m.len());
        let ran = given();
        supervisor.start(&pools).map_err(|e| e.to_string())?;
        settle_pages(pools.pools.iter().filter(|p| !ran.pools.contains(p)));
        // A process on no port can't be seen listening: the supervisor's log says when one
        // started or stopped (ADR 0060 §2).
        let missing = wait_logged(
            &supervisor.log_path(),
            log_from,
            &portless_changes(&before, &pools),
        );
        if !missing.is_empty() {
            say!(
                "Note: still waiting on the supervisor for: {}. See `kiln service logs <name>`.",
                missing.join("; ")
            );
        }
        // Listening isn't always accepting work yet (a database still starting up).
        let starting: Vec<_> = pools
            .pools
            .iter()
            .filter_map(|p| store.service(&p.id).ok().flatten())
            .filter_map(|record| {
                Some((
                    record.name.clone(),
                    provider_of(&record.kind).ok()?,
                    dirs_of(&record).ok()?,
                    record.ports.clone(),
                ))
            })
            .collect();
        let deadline = std::time::Instant::now() + READY_TIMEOUT;
        while let Some((name, ..)) = starting.iter().find(|(_, p, d, ports)| !p.ready(d, ports)) {
            if std::time::Instant::now() >= deadline {
                return Err(format!(
                    "{name} is listening but not ready after {} s. See `kiln service logs {name}`.",
                    READY_TIMEOUT.as_secs()
                ));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let wanted: Vec<u16> = pools
        .ready_addresses()
        .iter()
        .map(std::net::SocketAddr::port)
        .collect();
    let gone: Vec<u16> = before
        .ready_addresses()
        .iter()
        .map(std::net::SocketAddr::port)
        .filter(|p| !wanted.contains(p))
        .collect();
    // The instances that were stopped, which may still be finishing (a database flushes
    // its data after closing its port).
    let stopping: Vec<(&'static dyn ServiceProvider, InstanceDirs)> = before
        .pools
        .iter()
        .filter(|old| !pools.pools.iter().any(|p| p.id == old.id))
        .filter_map(|old| store.service(&old.id).ok().flatten())
        .filter_map(|record| Some((provider_of(&record.kind).ok()?, dirs_of(&record).ok()?)))
        .collect();
    if !wait_released(&gone, &stopping) {
        say!("Note: a service is taking long to stop; it may still be finishing.");
    }
    // What a stopped process in a project leaves behind, such as Vite's `public/hot`.
    for old in before
        .pools
        .iter()
        .filter(|old| !pools.pools.iter().any(|p| p.id == old.id))
    {
        if let Some(record) = store.service(&old.id).ok().flatten()
            && let Some(project) = &record.project
            && let Ok(provider) = provider_of(&record.kind)
        {
            provider.after_stop(project, &record.ports);
        }
    }
    // The web tools list the instances as they now are (ADR 0043). Only a convenience: a
    // failure is reported, never in the way of the services themselves.
    if let Err(e) = crate::tool::write_servers(store) {
        say!("Note: the web tools' server list wasn't updated: {e}");
    }
    Ok(())
}

/// The supervisor log lines that say each process on no port started (new in `after`) or
/// stopped (gone from `before`).
fn portless_changes(before: &Pools, after: &Pools) -> Vec<String> {
    let portless = |p: &&kiln_supervisor::pools::PoolSpec| {
        p.program_spec.is_some() && p.workers.iter().all(|w| w.port == 0)
    };
    let has = |pools: &Pools, id: &str| pools.pools.iter().any(|p| p.id == id);
    let started = after
        .pools
        .iter()
        .filter(portless)
        .filter(|p| !has(before, &p.id))
        .map(|p| format!("{} :0 started", p.id));
    let stopped = before
        .pools
        .iter()
        .filter(portless)
        .filter(|p| !has(after, &p.id))
        .map(|p| format!("{} :0 stopped", p.id));
    started.chain(stopped).collect()
}

/// Waits until each of `lines` is in the log at `path` after byte `from`, for as long as a
/// graceful stop may take; returns those that never came.
fn wait_logged(path: &Path, from: u64, lines: &[String]) -> Vec<String> {
    let deadline = std::time::Instant::now()
        + kiln_supervisor::handle::PROGRAM_STOP_TIMEOUT
        + Duration::from_secs(5);
    loop {
        // A log shorter than `from` was rotated as the supervisor started (ADR 0092 §1):
        // everything in it is new.
        let text = std::fs::read(path)
            .ok()
            .map(|b| {
                let from = usize::try_from(from).unwrap_or(usize::MAX);
                b.get(from..).map_or_else(|| b.clone(), <[u8]>::to_vec)
            })
            .map(|b| String::from_utf8_lossy(&b).into_owned())
            .unwrap_or_default();
        let missing: Vec<String> = lines
            .iter()
            .filter(|l| !text.lines().any(|t| t.ends_with(l.as_str())))
            .cloned()
            .collect();
        if missing.is_empty() || std::time::Instant::now() >= deadline {
            return missing;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Waits until every port in `ports` is free again and every instance in `stopping` has
/// finished stopping, for as long as a graceful stop may take (the supervisor's own limit).
/// Returns whether all have.
fn wait_released(ports: &[u16], stopping: &[(&'static dyn ServiceProvider, InstanceDirs)]) -> bool {
    let deadline = std::time::Instant::now() + kiln_supervisor::handle::PROGRAM_STOP_TIMEOUT;
    loop {
        if ports.iter().all(|&p| is_free(p)) && stopping.iter().all(|(p, d)| p.stopped(d)) {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn is_free(port: u16) -> bool {
    TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok()
}

/// Whether `holder` is one of Kiln's own service programs (in `<services>/bin`), or one of the
/// user's that Kiln started (ADR 0110), wherever it is.
pub(crate) fn is_ours(holder: &kiln_coexist::Holder) -> bool {
    is_our_program(holder)
        || supervisor().is_ok_and(|s| {
            // What it says of its own programs comes first: who is older is told by the PC's clock,
            // and one that was set back would make strangers of them.
            let workers = s.workers().ok().flatten().unwrap_or_default();
            is_a_workers(&workers, holder.pid)
                || match s.status() {
                    Ok(ProcStatus::Running { pid }) => crate::site_app::started_by(holder.pid, pid),
                    _ => false,
                }
        })
}

/// Whether `pid` is one of the supervisor's own programs, or was started by one.
fn is_a_workers(workers: &[kiln_supervisor::reconcile::WorkerState], pid: u32) -> bool {
    let mut roots = workers.iter().filter(|w| w.up).filter_map(|w| w.pid);
    roots.clone().any(|root| root == pid)
        || roots.any(|root| crate::site_app::started_by(pid, root))
}

fn is_our_program(holder: &kiln_coexist::Holder) -> bool {
    let Ok(bin) = services_dir().map(|s| s.join("bin")) else {
        return false;
    };
    // A service that runs in a project runs Kiln's PHP (ADR 0047) or Node (ADR 0060).
    let runtimes: Vec<PathBuf> = kiln_state::default_local_dir()
        .iter()
        .flat_map(|local| [local.join("php"), local.join(kiln_runtime::node::NODE_DIR)])
        .collect();
    holder.image.as_ref().is_some_and(|image| {
        std::iter::once(&bin).chain(&runtimes).any(|dir| {
            if cfg!(windows) {
                image
                    .to_string_lossy()
                    .to_lowercase()
                    .starts_with(&dir.to_string_lossy().to_lowercase())
            } else {
                image.starts_with(dir)
            }
        })
    })
}

/// Every port of every instance that should run is free, or held by Kiln's own instance
/// ([ADR 0037] §3); otherwise who holds it, and the two ways out.
///
/// [ADR 0037]: ../../../docs/adr/0037-service-ports-and-coexistence.md
fn check_ports(store: &StateStore) -> Result<(), String> {
    let listeners = crate::coexist::Listeners::now();
    let mut problems = Vec::new();
    for record in services_of(store)? {
        if !record.enabled {
            continue;
        }
        for (role, &port) in &record.ports {
            if is_free(port) || listeners.holder(port).is_some_and(|h| is_ours(&h)) {
                continue;
            }
            let why = crate::coexist::why_busy_service(
                &listeners,
                port,
                &crate::coexist::system_services(),
            );
            problems.push(format!(
                "{} can't start: port {port} ({role}) is {why}. Stop that program, or move {} with `kiln service port {} {role}=<port>`.",
                record.name, record.name, record.name
            ));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

/// Ports for a new instance ([ADR 0036] §7): what the user asked for, else the usual port if
/// it is free and no other instance has it, else the next free one above it. A move says
/// who holds the usual port ([ADR 0037] §2). `taken` maps other instances' ports to their
/// names.
///
/// [ADR 0036]: ../../../docs/adr/0036-service-framework.md
/// [ADR 0037]: ../../../docs/adr/0037-service-ports-and-coexistence.md
fn choose_ports(
    provider: &dyn ServiceProvider,
    asked: &BTreeMap<String, u16>,
    taken: &BTreeMap<u16, String>,
) -> Result<BTreeMap<String, u16>, String> {
    let mut chosen = BTreeMap::new();
    for role in provider.ports() {
        if let Some(&port) = asked.get(role.role) {
            if let Some(owner) = taken.get(&port) {
                return Err(format!(
                    "port {port} for {} belongs to {owner}; pick another with --port {}=<n>",
                    role.role, role.role
                ));
            }
            if !is_free(port) {
                let why = crate::coexist::why_busy_service(
                    &crate::coexist::Listeners::now(),
                    port,
                    &crate::coexist::system_services(),
                );
                return Err(format!(
                    "port {port} for {} is {why}; pick another with --port {}=<n>",
                    role.role, role.role
                ));
            }
            chosen.insert(role.role.to_owned(), port);
            continue;
        }
        let port = (role.usual..role.usual.saturating_add(PORT_SEARCH))
            .find(|&p| is_free(p) && !taken.contains_key(&p) && !chosen.values().any(|&c| c == p))
            .ok_or_else(|| {
                format!(
                    "no free port between {} and {} for {}",
                    role.usual,
                    role.usual.saturating_add(PORT_SEARCH - 1),
                    role.role
                )
            })?;
        if port != role.usual {
            let why = match taken.get(&role.usual) {
                Some(owner) => format!("used by {owner}"),
                None => crate::coexist::why_busy_service(
                    &crate::coexist::Listeners::now(),
                    role.usual,
                    &crate::coexist::system_services(),
                ),
            };
            say!(
                "Port {} ({}) is {why}; using {port}.",
                role.usual,
                role.what
            );
        }
        chosen.insert(role.role.to_owned(), port);
    }
    if let Some(unknown) = asked
        .keys()
        .find(|k| !provider.ports().iter().any(|p| p.role == k.as_str()))
    {
        let roles: Vec<_> = provider.ports().iter().map(|p| p.role).collect();
        return Err(format!(
            "{} has no port called {unknown}; its ports are: {}",
            provider.kind(),
            roles.join(", ")
        ));
    }
    Ok(chosen)
}

/// The ports of every instance but `except`, with whose they are in words, and of the attached servers:
/// one that is off now has its port back later (I-181).
pub(crate) fn ports_of_others(
    store: &StateStore,
    except: &str,
) -> Result<BTreeMap<u16, String>, String> {
    Ok(store
        .services()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|s| s.name != except)
        .flat_map(|s| {
            s.ports
                .values()
                .map(|&port| (port, format!("Kiln's {}", s.name)))
                .collect::<Vec<_>>()
        })
        .chain(
            crate::external::all(store)
                .into_iter()
                .filter(|(name, _)| name != except)
                .map(|(name, e)| (e.port, format!("the attached server {name}"))),
        )
        .collect())
}

/// `kiln service port <name> <role>=<port>…` ([ADR 0037] §4): new ports for an instance,
/// which must be free; a running instance restarts on them, and its data stays.
///
/// [ADR 0037]: ../../../docs/adr/0037-service-ports-and-coexistence.md
pub fn port(name: &str, values: &[String]) -> Result<(), String> {
    crate::external::refuse(name, "move")?;
    let mut store = crate::web::open_store()?;
    let mut record = record_of(&store, name)?;
    let provider = provider_of(&record.kind)?;
    let asked = parse_ports(values)?;
    if asked.is_empty() {
        return Err(format!(
            "give the new ports, e.g. `kiln service port {name} {}=<port>`",
            provider.ports().first().map_or("port", |p| p.role)
        ));
    }
    remember_page(&record)?;
    let others = ports_of_others(&store, name)?;
    let listeners = crate::coexist::Listeners::now();
    for (role, &port) in &asked {
        if !provider.ports().iter().any(|p| p.role == role.as_str()) {
            let roles: Vec<_> = provider.ports().iter().map(|p| p.role).collect();
            return Err(format!(
                "{} has no port called {role}; its ports are: {}",
                provider.kind(),
                roles.join(", ")
            ));
        }
        if let Some(owner) = others.get(&port) {
            return Err(format!("port {port} belongs to {owner}"));
        }
        // Its own current port is fine; anything else must be free.
        let own = record.ports.get(role) == Some(&port);
        // One on every address leaves 127.0.0.1 to be bound on Windows, and would be shown as the app.
        let held = is_app(&record) && listeners.holder(port).is_some();
        if !own && (held || !is_free(port)) {
            return Err(format!(
                "port {port} is {}",
                crate::coexist::why_busy_service(
                    &listeners,
                    port,
                    &crate::coexist::system_services()
                )
            ));
        }
    }
    record.ports.extend(asked);
    if record.enabled && is_app(&record) {
        // Moving it starts it again.
        crate::site_app::check(&store, &record)?;
    }
    store.put_service(&record).map_err(|e| e.to_string())?;
    if is_app(&record) {
        crate::site_app::apply(&store)?;
    } else if record.enabled {
        apply(&store)?;
    }
    // A web UI site that followed the old port follows the new one.
    settle_page(name)?;
    say!(
        "{name} now uses {}{}.",
        describe_ports(provider, &record.ports),
        if record.enabled {
            " and is running there"
        } else {
            ""
        }
    );
    say!(
        "Projects wired to its old ports need their .env changed: `kiln env use {name}` in each folder does it."
    );
    Ok(())
}

/// `--port role=N` values.
pub(crate) fn parse_ports(values: &[String]) -> Result<BTreeMap<String, u16>, String> {
    values
        .iter()
        .map(|v| {
            let (role, port) = v
                .split_once('=')
                .ok_or_else(|| format!("--port {v}: expected role=number, e.g. smtp=2525"))?;
            let port: u16 = port
                .parse()
                .ok()
                .filter(|&p| p > 0)
                .ok_or_else(|| format!("--port {v}: {port} isn't a port number"))?;
            Ok((role.to_owned(), port))
        })
        .collect()
}

fn describe_ports(provider: &dyn ServiceProvider, ports: &BTreeMap<String, u16>) -> String {
    provider
        .ports()
        .iter()
        .filter_map(|role| {
            ports
                .get(role.role)
                .map(|port| format!("{} 127.0.0.1:{port}", role.role))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The pinned release for `version` (or the newest), or why there is none.
fn release_of(
    provider: &dyn ServiceProvider,
    version: Option<&str>,
) -> Result<&'static kiln_services::Release, String> {
    kiln_services::release_for_this_platform(provider, version).ok_or_else(|| {
        let pinned: Vec<_> = provider
            .releases()
            .iter()
            .filter(|r| r.os == std::env::consts::OS && r.arch == std::env::consts::ARCH)
            .map(|r| r.version)
            .collect();
        if pinned.is_empty() {
            format!(
                "Kiln has no {} release for {}/{} yet",
                provider.display_name(),
                std::env::consts::OS,
                std::env::consts::ARCH
            )
        } else {
            format!(
                "no pinned {} {}; Kiln has: {}",
                provider.display_name(),
                version.unwrap_or(""),
                pinned.join(", ")
            )
        }
    })
}

/// Downloads and installs `release` into `bin`, unless it is already there.
pub(crate) fn install_binaries(
    provider: &dyn ServiceProvider,
    release: &kiln_services::Release,
    bin: &Path,
) -> Result<(), String> {
    let local = release.url.is_empty();
    if provider.installed(bin) {
        if !local {
            say!(
                "{} {} is already installed.",
                provider.display_name(),
                release.version
            );
        }
    } else if local {
        // A service of the user's own whose program is on this PC, or was.
        return Err(format!("{} isn't there", release.executable));
    } else {
        let archive = download(release)?;
        crate::out::step(&format!(
            "Unpacking {} {}",
            provider.display_name(),
            release.version
        ));
        kiln_services::install(provider, release, &archive, bin).map_err(|e| e.to_string())?;
        say!(
            "Verified {} (SHA-256 matches {}) and installed {} {}.",
            release.archive,
            if provider.defined() {
                "your file"
            } else {
                "the pinned release"
            },
            provider.display_name(),
            release.version,
        );
        say!("License: {}.", provider.license());
    }
    // After the server: installing it clears `bin`, companions included.
    for companion in provider.companions(release) {
        let dir = kiln_services::release_folder(bin, companion);
        if dir.join(companion.executable).is_file() {
            continue;
        }
        let archive = download(companion)?;
        crate::out::step(&format!("Unpacking {}", companion.archive));
        kiln_services::install_into_folder(companion, &archive, bin).map_err(|e| e.to_string())?;
        say!(
            "Verified {} (SHA-256 matches the pinned release) and installed it with {}.",
            companion.archive,
            provider.display_name(),
        );
    }
    Ok(())
}

/// Downloads `release`'s archive (or takes it from the cache), checked against its pin.
pub(crate) fn download(release: &kiln_services::Release) -> Result<std::path::PathBuf, String> {
    let expected = kiln_fetch::Expected::sha256(release.sha256).map_err(|e| e.to_string())?;
    let label = format!("Downloading {}", release.archive);
    crate::php::fetcher()?
        .fetch(
            release.url,
            release.archive,
            &expected,
            &mut crate::php::progress_printer(&label),
        )
        .map_err(|e| e.to_string())
}

/// For a service that runs in a project (Reverb, [ADR 0047]): the project folder, the version
/// it has installed, and the label its instance is named after (its site's, else the
/// folder's).
///
/// [ADR 0047]: ../../../docs/adr/0047-reverb.md
fn in_project(
    provider: &dyn ServiceProvider,
    project: Option<PathBuf>,
) -> Result<(PathBuf, String, String), String> {
    let dir = match project {
        Some(path) => path,
        None => std::env::current_dir().map_err(|e| e.to_string())?,
    };
    let dir = std::fs::canonicalize(&dir)
        .map(crate::web::strip_verbatim)
        .map_err(|e| format!("cannot use {}: {e}", dir.display()))?;
    let version = provider.project_version(&dir)?;
    let store = crate::web::open_store()?;
    runtime_for(&store, provider, &dir)?;
    let found = kiln_runtime::php_for_dir(&store, &dir).map_err(|e| e.to_string())?;
    let label: String = found
        .site
        .as_deref()
        .and_then(|host| host.split('.').next())
        .map(str::to_owned)
        .or_else(|| {
            dir.file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
        })
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    Ok((dir, version, label))
}

/// What `service add` says once an instance runs: its ports, and where it runs or keeps its
/// data.
fn say_added(
    provider: &dyn ServiceProvider,
    record: &ServiceRecord,
    project: Option<&Path>,
    dirs: &InstanceDirs,
) {
    let (name, version) = (&record.name, &record.version);
    let ports = describe_ports(provider, &record.ports);
    if ports.is_empty() {
        say!(
            "{} {version} is running as {name}.",
            provider.display_name()
        );
    } else {
        say!(
            "{} {version} is running as {name}: {ports}.",
            provider.display_name()
        );
    }
    let runtime = match provider.runtime() {
        kiln_services::Runtime::Php => "PHP",
        kiln_services::Runtime::Node => "Node",
        kiln_services::Runtime::Own | kiln_services::Runtime::Project => "own program",
    };
    match project {
        Some(dir) if ports.is_empty() => say!(
            "It runs in {} with its {runtime}, and Kiln keeps it running.",
            dir.display()
        ),
        Some(dir) => say!(
            "It listens on this computer only, and runs in {} with its {runtime}.",
            dir.display()
        ),
        // Where it listens is its own file's business.
        None if provider.defined() => say!("It runs in {}.", dirs.data.display()),
        None => say!(
            "It listens on this computer only. Its data is in {}.",
            dirs.data.display()
        ),
    }
}

/// `kiln service add <kind> [--version] [--name] [--port role=N] [--project]
/// [--data-folder]`, started. Returns the instance's name.
pub fn add(
    kind: &str,
    version: Option<&str>,
    name: Option<&str>,
    ports: &[String],
    project: Option<PathBuf>,
    chosen_folder: Option<&Path>,
) -> Result<String, String> {
    let begin = Begin {
        start: true,
        from_data: None,
    };
    add_with(kind, version, name, ports, project, chosen_folder, &begin)
}

/// How a new service begins.
pub struct Begin<'a> {
    pub start: bool,
    /// With a copy of this data, not empty (ADR 0111).
    pub from_data: Option<&'a Path>,
}

/// `kiln service add`, started or (`--stopped`) not: another queue worker for a site whose
/// workers are stopped stays stopped with them (P4G-08).
#[allow(clippy::too_many_lines)] // one step after another
pub fn add_with(
    kind: &str,
    version: Option<&str>,
    name: Option<&str>,
    ports: &[String],
    project: Option<PathBuf>,
    chosen_folder: Option<&Path>,
    begin: &Begin<'_>,
) -> Result<String, String> {
    let provider = provider_of(kind)?;
    if provider.runtime() == kiln_services::Runtime::Project {
        return Err(
            "a project's own app is started with `kiln app start <site>`, which shows its command first"
                .into(),
        );
    }
    if chosen_folder.is_some() && provider.runs_in_project() {
        return Err(format!(
            "{kind} runs in a project and keeps only its log, in Kiln's processes folder; --data-folder is for services"
        ));
    }
    let mut store = crate::web::open_store()?;
    let kept = begin
        .from_data
        .filter(|_| !provider.runs_in_project())
        .map(|folder| crate::kept::look(&store, provider, folder, version))
        .transpose()?;
    let (version, series, project) = if provider.runs_in_project() {
        let (dir, version, label) = in_project(provider, project)?;
        (version, label, Some(dir))
    } else {
        if project.is_some() {
            return Err(format!(
                "{kind} doesn't run in a project; --project is for reverb, queue, scheduler and vite"
            ));
        }
        let release = match &kept {
            Some(kept) => kept.release,
            None => release_of(provider, version)?,
        };
        (
            release.version.to_owned(),
            provider.series(release.version),
            None,
        )
    };
    let name = name.map_or_else(
        || {
            // A program that is on the PC as it is: nothing to tell two versions apart by.
            if version == kiln_services::defined::LOCAL {
                kind.to_owned()
            } else {
                format!("{kind}-{series}")
            }
        },
        str::to_owned,
    );
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == '_')
        || name.starts_with(['.', '-'])
        || name == "bin"
        || name == "supervisor"
    {
        return Err(format!(
            "{name:?} can't be a service name: use letters, digits, '.', '-' and '_'"
        ));
    }
    if store.service(&name).map_err(|e| e.to_string())?.is_some() {
        return Err(format!(
            "a service called {name} already exists; pass --name to add another"
        ));
    }
    let services = services_dir()?;
    let data_root = data_root_for(&store, project.is_some(), chosen_folder)?;
    let folder = if project.is_some() {
        processes_dir()?.join(&name)
    } else {
        data_root.as_deref().unwrap_or(&services).join(&name)
    };
    let dirs = InstanceDirs::in_folder(&services, &folder, kind, &version, &name);
    if dirs.data.exists() {
        return Err(format!(
            "{} already holds data from an earlier {name}. To use it: `kiln service add {kind} --name <another> --from-data \"{}\"`, which works on a copy. Otherwise remove that folder or pick another --name",
            dirs.data.display(),
            dirs.data.display()
        ));
    }

    let existed = check_instance_folder(&folder, &name, data_root.is_some())?;

    let chosen = choose_ports(
        provider,
        &parse_ports(ports)?,
        &ports_of_others(&store, "")?,
    )?;

    // A project process with its own program (Stripe's CLI, ADR 0073) is downloaded too.
    if project.is_none() || provider.runtime() == kiln_services::Runtime::Own {
        let release = release_of(provider, Some(&version))?;
        install_binaries(provider, release, &dirs.bin)?;
        // Runs on this system? (A missing VC++ runtime or Linux library, ADR 0038 §6.)
        crate::out::step("Checking it runs on this PC");
        provider.check(&dirs.bin)?;
        crate::out::step("Setting up its data folder");
    }

    write_config(provider, &dirs, &chosen)?;
    let made = match &kept {
        Some(kept) => kept.copy_into(&dirs),
        None => provider.init_data(&dirs, &chosen),
    };
    if let Err(e) = made {
        // Only what was made now: an earlier instance's snapshots or settings may be there.
        let made = if existed { &dirs.data } else { dirs.instance() };
        let _ = std::fs::remove_dir_all(made);
        return Err(e);
    }
    let record = ServiceRecord {
        name: name.clone(),
        kind: kind.to_owned(),
        version: version.clone(),
        ports: chosen,
        enabled: begin.start,
        project: project.clone(),
        data_root,
    };
    store.put_service(&record).map_err(|e| e.to_string())?;
    // Its web UI as a site, before the start: a first start that fails still leaves it its page
    // for when it runs. A convenience, so a failure is reported, not fatal.
    if let Err(e) = attach_ui(provider, &record) {
        say!("Note: its web UI wasn't served as a site: {e}");
    }
    if let Some(kept) = &kept {
        say!(
            "{name} has a copy of {}, which stays as it is.",
            kept.from().display()
        );
    }
    if !begin.start {
        say!("Added {name}, stopped: `kiln service start {name}` runs it.");
        return Ok(name);
    }
    crate::out::step(&format!("Starting {name}"));
    if let Err(e) = apply(&store) {
        return Err(format!(
            "{name} was added but didn't start: {e}\nSee `kiln service logs {name}`."
        ));
    }
    say_added(provider, &record, project.as_deref(), &dirs);
    Ok(name)
}

/// Whether the instance runs: its main port answers, and Kiln's own program holds it. Another
/// program on that port answers too, and isn't this instance ([ADR 0037] §3).
///
/// [ADR 0037]: ../../../docs/adr/0037-service-ports-and-coexistence.md
fn answers(record: &ServiceRecord, listeners: &crate::coexist::Listeners) -> bool {
    let Some(provider) = kiln_services::provider(&record.kind) else {
        return false;
    };
    if is_app(record) {
        return crate::site_app::Look::now().state(record) == crate::site_app::State::Running;
    }
    // A process that listens on nothing (a queue worker, ADR 0060) runs when the supervisor
    // says its worker is up and not crash-looping (the third run's point 17: "1 of 3
    // running" while none was). A supervisor too old to say keeps it up while it runs.
    if provider.ports().is_empty() {
        return supervisor()
            .ok()
            .and_then(|s| s.workers().ok().flatten())
            .is_none_or(|workers| workers.iter().any(|w| w.pool == record.name && w.running()));
    }
    provider
        .ports()
        .first()
        .and_then(|p| record.ports.get(p.role))
        .is_some_and(|&port| {
            TcpStream::connect_timeout(
                &(Ipv4Addr::LOCALHOST, port).into(),
                Duration::from_millis(300),
            )
            .is_ok()
                && listeners.holder(port).is_some_and(|h| is_ours(&h))
        })
}

/// Each site's host and its `.env` text, for "used by" (ADR 0056 §1).
fn site_projects(store: &StateStore) -> Vec<(String, String)> {
    crate::web::resolved(store)
        .map(|all| {
            all.sites
                .iter()
                .filter(|s| s.alias_of.is_none())
                .filter_map(|s| {
                    std::fs::read_to_string(s.project.join(".env"))
                        .ok()
                        .map(|text| (s.host.to_string(), text))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The sites whose `.env` holds every key Kiln would write for this instance's port (ADR 0056
/// §1). A key counts if its value names one of the instance's ports.
fn used_by(record: &ServiceRecord, projects: &[(String, String)]) -> Vec<String> {
    let Some(provider) = kiln_services::provider(&record.kind) else {
        return Vec::new();
    };
    let ports: Vec<String> = record.ports.values().map(ToString::to_string).collect();
    if record.kind == "mongodb" {
        // Its address can have a login and a database in it.
        let at: Vec<String> = ports
            .iter()
            .flat_map(|p| [format!("127.0.0.1:{p}"), format!("localhost:{p}")])
            .collect();
        return projects
            .iter()
            .filter(|(_, text)| {
                kiln_platform::env_file::value_of(text, "MONGODB_URI").is_some_and(|uri| {
                    let after = uri.rsplit_once('@').map_or(uri.as_str(), |(_, host)| host);
                    let host = after
                        .trim_start_matches("mongodb://")
                        .split(['/', '?'])
                        .next();
                    host.is_some_and(|h| at.iter().any(|a| a == h))
                })
            })
            .map(|(host, _)| host.clone())
            .collect();
    }
    let keys: Vec<(&str, String)> = provider
        .env_keys(&record.ports)
        .into_iter()
        .filter(|(_, value)| ports.iter().any(|p| value.contains(p.as_str())))
        .collect();
    uses(&keys, projects)
}

/// For an instance's page (ADR 0068 §1): each database name, and the sites whose `.env` points
/// at this instance with that `DB_DATABASE`.
pub(crate) fn database_users(record: &ServiceRecord) -> BTreeMap<String, Vec<String>> {
    let Ok(store) = crate::web::open_store() else {
        return BTreeMap::new();
    };
    let projects = site_projects(&store);
    let mut users: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for host in used_by(record, &projects) {
        let text = projects.iter().find(|(h, _)| *h == host).map(|(_, t)| t);
        let value = |key: &str| kiln_platform::env_file::value_of(text?, key);
        if record.kind == "redis" {
            // The numbers Laravel uses where the .env names none, and a cache that is in Redis.
            let number = |key: &str, usual: &str| value(key).unwrap_or_else(|| usual.to_owned());
            let mut numbers = BTreeSet::from([number("REDIS_DB", "0")]);
            if value("CACHE_STORE")
                .or_else(|| value("CACHE_DRIVER"))
                .as_deref()
                == Some("redis")
            {
                numbers.insert(number("REDIS_CACHE_DB", "1"));
            }
            for number in numbers {
                users.entry(number).or_default().push(host.clone());
            }
            continue;
        }
        let database = if record.kind == "mongodb" {
            value("MONGODB_DATABASE").or_else(|| {
                // The site's other database has this name, unless MongoDB is its only one.
                (value("DB_CONNECTION").as_deref() == Some("mongodb"))
                    .then(|| value("DB_DATABASE"))
                    .flatten()
            })
        } else {
            value("DB_DATABASE")
        };
        if let Some(database) = database {
            users.entry(database).or_default().push(host);
        }
    }
    users
}

/// The hosts of `projects` whose `.env` text has every one of `keys`.
fn uses(keys: &[(&str, String)], projects: &[(String, String)]) -> Vec<String> {
    if keys.is_empty() {
        return Vec::new();
    }
    projects
        .iter()
        .filter(|(_, text)| {
            keys.iter().all(|(key, value)| {
                kiln_platform::env_file::value_of(text, key).as_deref() == Some(value.as_str())
            })
        })
        .map(|(host, _)| host.clone())
        .collect()
}

/// The host of the site serving this instance's web page (Mailpit's inbox), if Kiln serves one.
fn web_host(record: &ServiceRecord, proxies: &[kiln_web::SiteSpec]) -> Option<String> {
    let provider = kiln_services::provider(&record.kind)?;
    let (_, role) = provider.web_ui()?;
    let port = record.ports.get(role)?;
    let suffix = format!(":{port}");
    proxies
        .iter()
        .find(|p| {
            p.proxy
                .as_ref()
                .is_some_and(|t| t.to_string().trim_end_matches('/').ends_with(&suffix))
        })
        .map(|p| p.host.to_string())
}

/// `kiln service catalog`: every kind Kiln offers, with the versions for this machine.
pub fn catalog() {
    let here = |r: &&kiln_services::Release| {
        r.os == std::env::consts::OS && r.arch == std::env::consts::ARCH
    };
    let kinds: Vec<_> = kiln_services::addable()
        .map(|p| {
            let versions: Vec<&str> = p
                .releases()
                .iter()
                .filter(here)
                .map(|r| r.version)
                .collect();
            (p, versions)
        })
        .collect();
    let wrong: Vec<(String, String)> = kiln_services::defined::all()
        .into_iter()
        .filter_map(|(kind, p)| Some((kind, p.err()?)))
        .collect();
    if crate::out::json() {
        crate::out::data(serde_json::json!({
            "kinds": kinds.iter().map(|(p, versions)| serde_json::json!({
                "kind": p.kind(),
                "name": p.display_name(),
                "license": p.license(),
                "versions": versions,
                "ports": p.ports().iter().map(|port| serde_json::json!({
                    "role": port.role,
                    "usual": port.usual,
                    "what": port.what,
                })).collect::<Vec<_>>(),
                "runs_in_project": p.runs_in_project(),
                "defined": p.defined(),
            })).collect::<Vec<_>>(),
            "wrong": wrong.iter().map(|(kind, why)| serde_json::json!({"kind": kind, "why": why})).collect::<Vec<_>>(),
        }));
        return;
    }
    for (p, versions) in &kinds {
        let shown = if p.defined() {
            format!("{}, yours", versions.join(", "))
        } else if p.runs_in_project() {
            "runs in its project (composer require)".to_owned()
        } else if versions.is_empty() {
            "not for this machine yet".to_owned()
        } else {
            versions.join(", ")
        };
        say!(
            "{:<12} {:<22} {shown}  ({})",
            p.kind(),
            p.display_name(),
            p.license()
        );
    }
    for (kind, why) in &wrong {
        say!("{kind:<12} your own, and its file can't be read: {why}");
    }
    say!(
        "Add one with `kiln service add <kind> [--version X]`, or make a program of your own one with `kiln service define`."
    );
}

/// The instances whose process keeps exiting soon after each start (I-94): the supervisor
/// restarts them after a growing pause, so a list can say "keeps crashing", not only "not
/// running". None when the supervisor's status can't be read.
fn crashing() -> Vec<String> {
    [supervisor(), crate::site_app::supervisor()]
        .into_iter()
        .filter_map(|s| s.ok()?.workers().ok().flatten())
        .flatten()
        .filter(|w| w.failing)
        .map(|w| w.pool)
        .collect()
}

/// `kiln service list`.
pub fn list() -> Result<(), String> {
    let store = crate::web::open_store()?;
    let records = store.services().map_err(|e| e.to_string())?;
    let external = crate::external::all(&store);
    let crashing = crashing();
    let failing = |name: &str| crashing.iter().any(|n| n == name);
    if crate::out::json() {
        let projects = site_projects(&store);
        let proxies = crate::web::proxy_specs(&store).unwrap_or_default();
        let listeners = crate::coexist::Listeners::now();
        let running = matches!(
            supervisor()?.status().map_err(|e| e.to_string())?,
            ProcStatus::Running { .. }
        );
        crate::out::data(serde_json::json!({
            "supervisor_running": running,
            "instances": records.iter().map(|r| serde_json::json!({
                "name": r.name,
                "kind": r.kind,
                "version": r.version,
                "ports": r.ports,
                "used_by": used_by(r, &projects),
                // A tunnel's public address, once it's up (ADR 0076).
                "shared_url": (r.kind == "tunnel").then(|| crate::share::url_of(r)).flatten(),
                // What `kiln env use` writes, for the page's .env tab (ADR 0068 §3).
                "env": kiln_services::provider(&r.kind)
                    .map(|p| p.env_keys(&r.ports))
                    .unwrap_or_default(),
                "web": web_host(r, &proxies),
                "databases": kiln_services::provider(&r.kind)
                    .is_some_and(kiln_services::ServiceProvider::has_databases),
                // The port apps connect to (the provider's first role), not the first by name.
                "main_port": kiln_services::provider(&r.kind)
                    .and_then(|p| p.ports().first())
                    .and_then(|role| r.ports.get(role.role).copied()),
                "enabled": r.enabled,
                "running": r.enabled && (running || is_app(r)) && answers(r, &listeners),
                "failing": r.enabled && (running || is_app(r)) && failing(&r.name),
                "project": r.project,
            })).chain(external.iter().map(|(name, e)| {
                let r = crate::external::record(name, e);
                serde_json::json!({
                    "name": name,
                    "kind": e.kind,
                    "version": crate::external::VERSION,
                    "ports": r.ports,
                    "used_by": used_by(&r, &projects),
                    "shared_url": null,
                    "env": kiln_services::provider(&e.kind).map(|p| p.env_keys(&r.ports)).unwrap_or_default(),
                    "web": null,
                    "databases": kiln_services::provider(&e.kind)
                        .is_some_and(kiln_services::ServiceProvider::has_databases),
                    "main_port": e.port,
                    "enabled": true,
                    // Not Kiln's (ADR 0091): running when its port answers.
                    "running": std::net::TcpStream::connect_timeout(&(std::net::Ipv4Addr::LOCALHOST, e.port).into(), Duration::from_millis(300)).is_ok(),
                    "project": null,
                    "external": true,
                })
            })).collect::<Vec<_>>(),
        }));
        return Ok(());
    }
    for (name, e) in &external {
        say!(
            "{name}  {} on 127.0.0.1:{}  not run by Kiln",
            e.kind,
            e.port
        );
    }
    if records.is_empty() {
        let kinds: Vec<_> = kiln_services::addable()
            .map(ServiceProvider::kind)
            .collect();
        say!(
            "No services yet. Add one with `kiln service add <kind>` ({}).",
            kinds.join(", ")
        );
        return Ok(());
    }
    let listeners = crate::coexist::Listeners::now();
    let running = matches!(
        supervisor()?.status().map_err(|e| e.to_string())?,
        ProcStatus::Running { .. }
    );
    for record in &records {
        let runs = running || is_app(record);
        let up = runs && answers(record, &listeners);
        let state = state_text(record, up, runs && failing(&record.name));
        let ports = kiln_services::provider(&record.kind).map_or_else(
            || format!("{:?}", record.ports),
            |p| describe_ports(p, &record.ports),
        );
        say!(
            "{}  {} {}  {ports}  {state}",
            record.name,
            record.kind,
            record.version
        );
    }
    Ok(())
}

/// An instance's state in `kiln service list`'s text: what to run when it isn't up.
fn state_text(record: &ServiceRecord, up: bool, crashing: bool) -> String {
    match (record.enabled, up) {
        (true, true) => "running".to_owned(),
        (true, false) if crashing => format!(
            "keeps crashing (`kiln service logs {}` says why)",
            record.name
        ),
        (true, false) => "not running (`kiln services up` starts it)".to_owned(),
        (false, _) => "stopped".to_owned(),
    }
}

/// Which of `names` the supervisor wasn't given.
pub(crate) fn left_out<'a>(names: impl Iterator<Item = &'a String>) -> Vec<&'a str> {
    let given = given();
    names
        .map(String::as_str)
        .filter(|name| !given.pools.iter().any(|p| p.id == *name))
        .collect()
}

/// Those the supervisor was given: one that was left out said why, and doesn't run.
fn were_given<'a>(names: impl Iterator<Item = &'a String>) -> Result<(), String> {
    let left = left_out(names);
    if left.is_empty() {
        Ok(())
    } else {
        Err(format!("not started: {}", left.join(", ")))
    }
}

/// Serves the web UI of each of `names` that has none yet as a site.
fn attach_uis(store: &StateStore, names: &[String]) {
    // A web UI an instance doesn't have yet (its first start failed before P4D-01).
    let proxies = crate::web::proxy_specs(store).unwrap_or_default();
    for name in names {
        if let Ok(record) = record_of(store, name)
            && let Ok(provider) = provider_of(&record.kind)
            && provider.web_ui().is_some()
            && web_host(&record, &proxies).is_none()
            && let Err(e) = attach_ui(provider, &record)
        {
            say!("Note: {name}'s web UI wasn't served as a site: {e}");
        }
    }
}

fn set_enabled(names: &[String], enabled: bool) -> Result<(), String> {
    for name in names {
        crate::external::refuse(name, if enabled { "start" } else { "stop" })?;
    }
    let mut store = crate::web::open_store()?;
    let mut targets: Vec<String> = if names.is_empty() {
        store
            .services()
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|s| s.name)
            .collect()
    } else {
        for name in names {
            record_of(&store, name)?;
        }
        names.to_vec()
    };
    if targets.is_empty() {
        say!("No services yet. Add one with `kiln service add <kind>`.");
        return Ok(());
    }
    let mut apps = Vec::new();
    for name in &targets {
        let record = record_of(&store, name)?;
        if is_app(&record) {
            apps.push(record);
        }
    }
    if enabled {
        // One whose command the user hasn't seen as it is now (ADR 0102).
        let mut left = Vec::new();
        for app in &apps {
            if let Err(why) = crate::site_app::check(&store, app) {
                if !names.is_empty() {
                    return Err(format!("{} isn't started: {why}", app.name));
                }
                say!("Note: {} isn't started: {why}.", app.name);
                left.push(app.name.clone());
            }
        }
        targets.retain(|t| !left.contains(t));
        apps.retain(|a| !left.contains(&a.name));
    }
    for name in &targets {
        store
            .set_service_enabled(name, enabled)
            .map_err(|e| e.to_string())?;
    }
    // The services and the apps, each whatever became of the other.
    let served = if targets.len() > apps.len() || apps.is_empty() {
        apply(&store)
    } else {
        Ok(())
    };
    let ran = if apps.is_empty() {
        Ok(())
    } else {
        crate::site_app::apply(&store).and_then(|()| {
            if enabled {
                crate::site_app::were_given(&store, &apps)
            } else {
                Ok(())
            }
        })
    };
    served?;
    ran?;
    if enabled && !names.is_empty() {
        let services = targets
            .iter()
            .filter(|t| !apps.iter().any(|a| a.name == **t));
        were_given(services)?;
    }
    if targets.is_empty() {
        return Ok(());
    }
    let verb = if enabled { "Running" } else { "Stopped" };
    if enabled {
        // Without names, one that was left out is no failure; it doesn't run either.
        let left: Vec<String> = left_out(
            targets
                .iter()
                .filter(|t| !apps.iter().any(|a| a.name == **t)),
        )
        .into_iter()
        .map(str::to_owned)
        .collect();
        targets.retain(|t| !left.contains(t));
        if targets.is_empty() {
            return Ok(());
        }
    }
    say!("{verb}: {}.", targets.join(", "));
    if enabled {
        attach_uis(&store, &targets);
    }
    Ok(())
}

/// `kiln services resume` ([ADR 0048]): the enabled instances started again under a new
/// supervisor, after the old one exited on its own. Nothing is enabled or disabled.
///
/// [ADR 0048]: ../../../docs/adr/0048-kilnd-and-services.md
pub fn resume() -> Result<(), String> {
    let store = crate::web::open_store()?;
    let running: Vec<String> = store
        .services()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|s| s.enabled)
        .map(|s| s.name)
        .collect();
    // The apps too, whatever becomes of the services.
    let served = apply(&store);
    crate::site_app::resume()?;
    served?;

    if running.is_empty() {
        say!("No services should be running.");
    } else {
        say!("Running again: {}.", running.join(", "));
    }
    Ok(())
}

/// `kiln service start [name…]`; all of them without names (`kiln services up`).
pub fn start(names: &[String]) -> Result<(), String> {
    set_enabled(names, true)
}

/// `kiln service stop [name…]`; all of them without names (`kiln services down`).
pub fn stop(names: &[String]) -> Result<(), String> {
    set_enabled(names, false)
}

/// `kiln service restart <name>`: stopped, then started again.
pub fn restart(name: &str) -> Result<(), String> {
    crate::external::refuse(name, "restart")?;
    let mut store = crate::web::open_store()?;
    let record = record_of(&store, name)?;
    if is_app(&record) {
        return crate::site_app::restart(&mut store, &record);
    }
    store
        .set_service_enabled(name, false)
        .map_err(|e| e.to_string())?;
    let stopped = apply(&store);
    // Marked to run again whatever became of the stop: a restart never leaves it off.
    store
        .set_service_enabled(name, true)
        .map_err(|e| e.to_string())?;
    stopped?;
    apply(&store)?;
    say!("Restarted {name}.");
    if provider_of(&record.kind).is_ok_and(ServiceProvider::defined) {
        // Its file may say something else of a page now.
        attach_uis(&store, &[name.to_owned()]);
    }
    Ok(())
}

/// `kiln service logs <name> [--lines N]`.
pub fn logs(name: &str, lines: usize) -> Result<(), String> {
    let store = crate::web::open_store()?;
    let record = record_of(&store, name)?;
    let provider = provider_of(&record.kind)?;
    let logs = provider.logs(&dirs_of(&record)?);
    if crate::out::json() {
        let mut files = Vec::new();
        for log in &logs {
            let text = match std::fs::read(log) {
                Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(format!("cannot read {}: {e}", log.display())),
            };
            let all: Vec<&str> = text.lines().collect();
            files.push(serde_json::json!({
                "path": log,
                "lines": all[all.len().saturating_sub(lines)..],
            }));
        }
        crate::out::data(serde_json::json!({ "files": files }));
        return Ok(());
    }
    let mut wrote = false;
    for log in &logs {
        let text = match std::fs::read(log) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("cannot read {}: {e}", log.display())),
        };
        let all: Vec<&str> = text.lines().collect();
        if all.is_empty() {
            continue;
        }
        if logs.len() > 1 {
            say!("== {}", log.display());
        }
        for line in &all[all.len().saturating_sub(lines)..] {
            say!("{line}");
        }
        wrote = true;
    }
    if !wrote {
        say!("{name} hasn't written anything yet.");
    }
    Ok(())
}

/// `kiln db <instance> [database]` ([ADR 0038] §7): the service's client on the instance, in
/// this terminal.
///
/// [ADR 0038]: ../../../docs/adr/0038-mysql-and-mariadb.md
pub fn db(name: &str, database: Option<&str>) -> Result<(), String> {
    let store = crate::web::open_store()?;
    let record = record_of(&store, name)?;
    let provider = provider_of(&record.kind)?;
    let dirs = dirs_of(&record)?;
    crate::dump::on_its_port(&record, provider, &dirs)?;
    let client = provider
        .client(&dirs, &record.ports, database)
        .ok_or_else(|| format!("{} has no client to open", provider.display_name()))?;
    let status = std::process::Command::new(&client.program)
        .args(&client.args)
        .envs(&client.env)
        .status()
        .map_err(|e| format!("cannot run {}: {e}", client.program.display()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{} exited with {status}", client.program.display()))
    }
}

/// `kiln service remove <name> [--delete-data]` ([ADR 0036] §9): its data stays unless asked.
///
/// [ADR 0036]: ../../../docs/adr/0036-service-framework.md
pub fn remove(name: &str, delete_data: bool) -> Result<(), String> {
    crate::external::refuse(name, "remove (`kiln service detach` forgets)")?;
    let mut store = crate::web::open_store()?;
    let record = record_of(&store, name)?;
    if is_app(&record) {
        crate::site_app::remove(&mut store, &record)?;
        crate::web::apply_site_change(&store)?;
        say!("Removed {name}.");
        return Ok(());
    }
    let dirs = dirs_of(&record)?;
    let page = own_page(&store, &record)?;
    if !delete_data {
        // The data is kept and Kiln's notes aren't: said now, or never.
        for left in crate::loading::left_on(name) {
            crate::loading::keep_snapshots(&left)?;
        }
        for left in crate::loading::left_on(name) {
            crate::out::warning(&format!(
                "In the data that is kept: {}. {}.",
                left.says(),
                left.held()
            ));
        }
    }
    store
        .set_service_enabled(name, false)
        .map_err(|e| e.to_string())?;
    apply(&store)?;
    store.remove_service(name).map_err(|e| e.to_string())?;
    crate::migrate::forget_service(name);
    crate::loading::forget_service(name);

    if delete_data {
        crate::worktree_db::forget(name, None)?;
        // Windows can keep a stopped program's files open for a moment after it exits.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            match std::fs::remove_dir_all(dirs.instance()) {
                Ok(()) => {
                    say!("Deleted {} and its data.", dirs.instance().display());
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                Err(_) if std::time::Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(200));
                }
                Err(e) => {
                    return Err(format!("cannot delete {}: {e}", dirs.instance().display()));
                }
            }
        }
    } else {
        say!(
            "Kept its data: {} ({}). Delete that folder when you no longer need it; `kiln uninstall --delete-data` deletes it too.",
            dirs.data.display(),
            crate::uninstall::mb(crate::uninstall::dir_size(&dirs.data))
        );
        if provider_of(&record.kind).is_ok_and(|p| !p.runs_in_project()) && has_files(&dirs.data) {
            say!(
                "`kiln service add {} --name <another> --from-data \"{}\"` runs a copy of it again.",
                record.kind,
                dirs.data.display()
            );
        }
    }
    // Its binaries go when no other instance uses that version.
    let shared = store
        .services()
        .map_err(|e| e.to_string())?
        .iter()
        .any(|s| s.kind == record.kind && s.version == record.version);
    if !shared {
        let _ = std::fs::remove_dir_all(&dirs.bin);
        // And `bin/<kind>` and `bin` once empty (remove_dir only removes empty folders).
        for parent in dirs.bin.ancestors().skip(1).take(2) {
            let _ = std::fs::remove_dir(parent);
        }
    }
    say!("Removed {name}.");
    // Its web UI site goes with it, if it was Kiln's for this instance: also one its kind has no more.
    store
        .remove_setting(&page_key(name))
        .map_err(|e| e.to_string())?;
    if let Some((site, _)) = page {
        crate::proxy::unproxy(&site)?;
    }
    Ok(())
}

/// What `kiln doctor` reports about Kiln's instances ([ADR 0037] §5): whether each runs, and
/// which of its ports another program holds.
///
/// [ADR 0037]: ../../../docs/adr/0037-service-ports-and-coexistence.md
pub(crate) fn doctor_facts(
    store: Option<&StateStore>,
    listeners: &crate::coexist::Listeners,
    system: &[kiln_coexist::SystemService],
) -> kiln_doctor::ServicesFacts {
    let kinds = kiln_services::providers()
        .iter()
        .map(|p| p.kind().to_owned())
        .collect();
    // An older state database has no services table: nothing to report.
    let records = store.and_then(|s| s.services().ok()).unwrap_or_default();
    let instances = records
        .iter()
        .map(|record| {
            let provider = kiln_services::provider(&record.kind);
            let running = record.enabled && answers(record, listeners);
            let conflicts = if record.enabled && !running {
                record
                    .ports
                    .iter()
                    .filter(|&(_, &port)| {
                        let own = if is_app(record) {
                            crate::site_app::Look::now().holds(record)
                        } else {
                            listeners.holder(port).is_some_and(|h| is_ours(&h))
                        };
                        !own && !is_free(port)
                    })
                    .map(|(role, &port)| {
                        (
                            port,
                            role.clone(),
                            crate::coexist::why_busy_service(listeners, port, system),
                        )
                    })
                    .collect()
            } else {
                Vec::new()
            };
            kiln_doctor::InstanceFacts {
                name: record.name.clone(),
                what: format!(
                    "{} {}",
                    provider.map_or(record.kind.as_str(), |p| p.display_name()),
                    record.version
                ),
                ports: provider.map_or_else(
                    || format!("{:?}", record.ports),
                    |p| describe_ports(p, &record.ports),
                ),
                enabled: record.enabled,
                running,
                conflicts,
            }
        })
        .collect();
    let left = crate::loading::all_left()
        .iter()
        .map(|left| (left.says(), left.way_out()))
        .collect();
    kiln_doctor::ServicesFacts {
        instances,
        kinds,
        left,
    }
}

/// Whether `pid` runs one of Kiln's own service programs.
pub(crate) fn is_ours_pid(pid: u32) -> bool {
    is_ours(&crate::coexist::holder(pid))
}

/// Every service data folder and snapshots folder with something in it, also of removed
/// instances whose data was kept and of attached servers, with its size. Uninstall lists these ([ADR 0036] §9).
///
/// [ADR 0036]: ../../../docs/adr/0036-service-framework.md
pub(crate) fn data_folders() -> Vec<(PathBuf, u64)> {
    let Ok(services) = services_dir() else {
        return Vec::new();
    };
    let in_services = std::fs::read_dir(&services)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path());
    // And each instance's in the folder the user chose for it (ADR 0092 §5).
    let elsewhere = instance_folders_elsewhere();
    // SQLite databases kept when their worktree went (ADR 0098).
    let worktrees = crate::worktree::snapshots_folder()
        .as_deref()
        .and_then(Path::parent)
        .map(Path::to_path_buf);
    let mut found: Vec<(PathBuf, u64)> = in_services
        .chain(elsewhere)
        .chain(worktrees)
        .flat_map(|folder| [folder.join("data"), folder.join("snapshots")])
        .filter(|data| has_files(data))
        .map(|data| {
            let size = crate::uninstall::dir_size(&data);
            (data, size)
        })
        .collect();
    found.sort();
    found
}

/// The folders of instances made in a data folder the user chose (ADR 0092 §5), outside
/// Kiln's own: uninstall deletes them with the rest, unless their data is kept.
pub(crate) fn instance_folders_elsewhere() -> Vec<PathBuf> {
    let Ok(store) = crate::web::open_store() else {
        return Vec::new();
    };
    store
        .services()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|r| Some(r.data_root?.join(&r.name)))
        .filter(|folder| folder.is_dir())
        .collect()
}

/// Whether an instance's folder holds anything yet. In a folder the user chose, refuses one that
/// holds something else than an earlier instance of that name: `<folder>/<name>` may be anything, a project even, and Kiln deletes an
/// instance's folder with the instance (I-119).
fn check_instance_folder(folder: &Path, name: &str, chosen: bool) -> Result<bool, String> {
    let was_an_instance = [format!("{name}.log"), "kiln.cnf".to_owned()]
        .iter()
        .any(|file| folder.join(file).is_file());
    let existed = has_files(folder);
    if !existed || was_an_instance || !chosen {
        return Ok(existed);
    }
    Err(format!(
        "{} already has files that aren't a Kiln service's; pick another --name or --data-folder",
        folder.display()
    ))
}

fn has_files(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some())
}

/// Where `provider`'s web UI is for an instance on `ports`, and its site name: the
/// proxy site Kiln serves it as ([ADR 0044]).
///
/// [ADR 0044]: ../../../docs/adr/0044-service-web-uis.md
pub(crate) fn ui_target(
    provider: &dyn ServiceProvider,
    ports: &BTreeMap<String, u16>,
) -> Option<(&'static str, String)> {
    let (site, role) = provider.web_ui()?;
    let port = ports.get(role)?;
    Some((site, format!("http://127.0.0.1:{port}")))
}

/// The setting that keeps where an instance's own proxy leads. The ports of one the user defined,
/// and whether it has a page at all, change with its file (ADR 0110), and the proxy has to be found.
fn page_key(name: &str) -> String {
    format!("services.page.{name}")
}

/// The name of the site Kiln serves an instance's page as: one the user defined is called after its
/// kind, whether its file has a page now or not.
fn page_site(record: &ServiceRecord) -> Option<String> {
    let kilns = kiln_services::providers()
        .iter()
        .find(|p| p.kind() == record.kind);
    match kilns {
        Some(provider) => provider.web_ui().map(|(site, _)| site.to_owned()),
        None => Some(record.kind.clone()),
    }
}

/// The proxy Kiln made for `record`'s web page, and the site's name: only the one that leads to where
/// Kiln put it. Any other, also one to another port of the instance, is the user's own. An instance
/// from an older Kiln, which didn't keep that, has it where its page is.
fn own_page(
    store: &StateStore,
    record: &ServiceRecord,
) -> Result<Option<(String, kiln_state::ProxyRecord)>, String> {
    let Some(site) = page_site(record) else {
        return Ok(None);
    };
    let kept = store
        .setting(&page_key(&record.name))
        .map_err(|e| e.to_string())?;
    let Some(target) = kept.or_else(|| {
        let provider = kiln_services::provider(&record.kind)?;
        ui_target(provider, &record.ports).map(|(_, target)| target)
    }) else {
        return Ok(None);
    };
    let host = crate::web::host_name(&site)?;
    let normal = |t: &str| kiln_web::ProxyTarget::parse(t).map(|t| t.to_string()).ok();
    let proxy = store.proxy(host.as_str()).map_err(|e| e.to_string())?;
    Ok(proxy
        .filter(|p| normal(&p.target).is_some() && normal(&p.target) == normal(&target))
        .map(|p| (site, p)))
}

/// Somebody made or took away the proxy `host`: no instance's page is kept as being there. Kiln keeps
/// it again after, where it was Kiln.
pub(crate) fn forget_page(
    store: &mut StateStore,
    host: &kiln_core::HostName,
) -> Result<(), String> {
    for record in store.services().map_err(|e| e.to_string())? {
        let here = page_site(&record)
            .and_then(|site| crate::web::host_name(&site).ok())
            .is_some_and(|h| h == *host);
        if here {
            store
                .remove_setting(&page_key(&record.name))
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Keeps where the pages of `kind`'s instances are, before its file says something else.
pub(crate) fn remember_pages(kind: &str) -> Result<(), String> {
    let all = crate::web::open_store()?
        .services()
        .map_err(|e| e.to_string())?;
    all.iter()
        .filter(|record| record.kind == kind)
        .try_for_each(remember_page)
}

/// Keeps where `record`'s own proxy leads, before its ports change.
fn remember_page(record: &ServiceRecord) -> Result<(), String> {
    let mut store = crate::web::open_store()?;
    if let Some((_, proxy)) = own_page(&store, record)? {
        store
            .set_setting(&page_key(&record.name), &proxy.target)
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The pages of what was started: one the user defined runs as its file says now, and a change of ports
/// that failed half-way counts from here.
fn settle_pages<'a>(started: impl Iterator<Item = &'a PoolSpec>) {
    for pool in started {
        if let Err(e) = settle_page(&pool.id) {
            say!(
                "Note: {}'s web page has its old address still: {e}",
                pool.id
            );
        }
    }
}

/// Brings `name`'s own proxy to where its page is now, or takes it away when it has none any more.
fn settle_page(name: &str) -> Result<(), String> {
    let mut store = crate::web::open_store()?;
    let record = record_of(&store, name)?;
    // One whose file can't be read is left as it is, and so is its page.
    let Ok(provider) = provider_of(&record.kind) else {
        return Ok(());
    };
    let Some((site, old)) = own_page(&store, &record)? else {
        return Ok(());
    };
    let Some((_, target)) = ui_target(provider, &record.ports) else {
        crate::proxy::unproxy(&site)?;
        store
            .remove_setting(&page_key(name))
            .map_err(|e| e.to_string())?;
        return Ok(());
    };
    let normal = |t: &str| kiln_web::ProxyTarget::parse(t).map(|t| t.to_string()).ok();
    if normal(&target) != normal(&old.target) {
        crate::proxy::proxy(&site, &target, old.secure)?;
    }
    store
        .set_setting(&page_key(name), &target)
        .map_err(|e| e.to_string())
}

/// Who has the name `site` would get, in words; a parked project's counts as a linked one's.
fn taken_by(store: &StateStore, host: &kiln_core::HostName) -> Result<Option<String>, String> {
    if let Some(site) = crate::web::resolved(store)?
        .sites
        .iter()
        .find(|s| s.host == *host)
    {
        return Ok(Some(format!(
            "{host} is your site in {}",
            site.project.display()
        )));
    }
    let proxy = store.proxy(host.as_str()).map_err(|e| e.to_string())?;
    Ok(proxy.map(|p| format!("{host} is a proxy to {}", p.target)))
}

/// Whether a service of the kind `kind` wouldn't get its name for its page, and why: said before one is
/// defined. The page of one that is there already isn't in the way.
pub(crate) fn page_taken(kind: &str) -> Result<Option<String>, String> {
    let store = crate::web::open_store()?;
    for record in store.services().map_err(|e| e.to_string())? {
        if record.kind == kind && own_page(&store, &record)?.is_some() {
            return Ok(None);
        }
    }
    taken_by(&store, &crate::web::host_name(kind)?)
}

/// After `kiln service add`: serves the instance's web UI as `<site>.test`, over HTTPS when
/// Kiln's CA is set up, unless that name is taken by a site or another proxy.
fn attach_ui(provider: &dyn ServiceProvider, record: &ServiceRecord) -> Result<(), String> {
    let Some((site, target)) = ui_target(provider, &record.ports) else {
        return Ok(());
    };
    let host = crate::web::host_name(site)?;
    let mut store = crate::web::open_store()?;
    if taken_by(&store, &host)?.is_some() {
        say!(
            "Its web UI is at {target}; {host} is already taken, so `kiln proxy <name> {target}` serves it under another name."
        );
        return Ok(());
    }
    let secure = crate::web::ca_files().is_ok();
    crate::proxy::proxy(site, &target, secure)?;
    store
        .set_setting(&page_key(&record.name), &target)
        .map_err(|e| e.to_string())?;
    if !secure {
        say!(
            "It's served over HTTP until Kiln's CA is set up: `kiln ca init`, then `kiln secure {site}`."
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// By what the supervisor says, not by the PC's clock, which may have been set back (I-170).
    #[test]
    fn a_program_the_supervisor_names_is_kilns_whenever_it_was_started() {
        let me = std::process::id();
        let worker = |pid, up| kiln_supervisor::reconcile::WorkerState {
            pool: "nats".into(),
            port: 4222,
            up,
            up_for_ms: None,
            failing: false,
            pid,
        };
        assert!(is_a_workers(
            &[worker(None, true), worker(Some(me), true)],
            me
        ));
        assert!(!is_a_workers(&[worker(Some(me), false)], me), "it ended");
        assert!(!is_a_workers(&[], me));
    }

    /// A server of another tool that is off now has its port back later (I-181).
    #[test]
    fn the_ports_of_attached_servers_are_taken() {
        let mut store = StateStore::open_in_memory().unwrap();
        store
            .set_setting(
                crate::external::KEY,
                r#"{"dbngin": {"kind": "mysql", "port": 3306, "user": "root"}}"#,
            )
            .unwrap();
        let taken = ports_of_others(&store, "").unwrap();
        assert_eq!(taken.get(&3306).unwrap(), "the attached server dbngin");
        assert!(ports_of_others(&store, "dbngin").unwrap().is_empty());
    }

    #[test]
    fn a_crash_looping_instance_says_so_and_where_to_look() {
        let mut queue = ServiceRecord {
            name: "queue-shop".into(),
            kind: "queue".into(),
            version: "13.0.0".into(),
            ports: BTreeMap::new(),
            enabled: true,
            project: None,
            data_root: None,
        };
        assert_eq!(
            state_text(&queue, false, true),
            "keeps crashing (`kiln service logs queue-shop` says why)"
        );
        assert!(state_text(&queue, false, false).starts_with("not running"));
        assert_eq!(state_text(&queue, true, false), "running");
        queue.enabled = false;
        assert_eq!(state_text(&queue, false, true), "stopped");
    }

    #[test]
    fn a_dev_process_made_before_adr_0092_moves_to_processes_once() {
        let dir = tempfile::tempdir().unwrap();
        let (services, processes) = (dir.path().join("services"), dir.path().join("processes"));
        std::fs::create_dir_all(services.join("queue-shop")).unwrap();
        std::fs::write(services.join("queue-shop").join("queue-shop.log"), "old").unwrap();
        assert!(move_to_processes(&services, &processes, "queue-shop"));
        assert_eq!(
            std::fs::read_to_string(processes.join("queue-shop").join("queue-shop.log")).unwrap(),
            "old"
        );
        assert!(!services.join("queue-shop").exists());
        // Nothing to move, or already there: left alone.
        assert!(!move_to_processes(&services, &processes, "queue-shop"));
        std::fs::create_dir_all(services.join("vite-shop")).unwrap();
        std::fs::create_dir_all(processes.join("vite-shop")).unwrap();
        assert!(!move_to_processes(&services, &processes, "vite-shop"));
        assert!(services.join("vite-shop").exists());
    }

    #[test]
    fn a_service_never_takes_over_a_folder_that_isnt_one() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("shop");
        assert!(
            check_instance_folder(&folder, "shop", true).is_ok(),
            "not there"
        );
        std::fs::create_dir(&folder).unwrap();
        assert!(
            check_instance_folder(&folder, "shop", true).is_ok(),
            "empty"
        );
        std::fs::write(folder.join("composer.json"), "{}").unwrap();
        assert!(
            check_instance_folder(&folder, "shop", true).is_err(),
            "a project"
        );
        std::fs::write(folder.join("shop.log"), "").unwrap();
        assert!(
            check_instance_folder(&folder, "shop", true).is_ok(),
            "an earlier instance"
        );
    }

    #[test]
    fn a_data_folder_must_be_a_full_local_path_kiln_can_write_to() {
        assert!(check_data_folder(Path::new("data")).is_err());
        if cfg!(windows) {
            let network = check_data_folder(Path::new(r"\\server\share\kiln")).unwrap_err();
            assert!(network.contains("network"), "{network}");
        }
        let dir = tempfile::tempdir().unwrap();
        let chosen = dir.path().join("Kiln data");
        assert_eq!(check_data_folder(&chosen).unwrap(), chosen);
        assert!(chosen.is_dir());
        // The probe file is gone again.
        assert_eq!(std::fs::read_dir(&chosen).unwrap().count(), 0);
    }

    #[test]
    fn a_log_rotated_as_the_supervisor_started_is_read_from_its_start() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("supervisor.log");
        std::fs::write(&log, "1700000000 queue-shop :0 started\n").unwrap();
        // The offset taken before the start is past the end of the new file.
        let missing = wait_logged(&log, 10_000, &["queue-shop :0 started".to_owned()]);
        assert!(missing.is_empty(), "{missing:?}");
    }

    #[test]
    fn port_less_processes_are_waited_for_by_their_log_lines() {
        let program = |id: &str, port| {
            PoolSpec::program(
                id.into(),
                "/k/php/php".into(),
                port,
                kiln_supervisor::pools::ProgramSpec::default(),
            )
        };
        let before = Pools {
            pools: vec![program("queue-shop", 0), program("mysql-8.4", 3306)],
        };
        let after = Pools {
            pools: vec![program("scheduler-shop", 0), program("mysql-8.4", 3306)],
        };
        assert_eq!(
            portless_changes(&before, &after),
            ["scheduler-shop :0 started", "queue-shop :0 stopped"]
        );
        assert_eq!(portless_changes(&after, &after).len(), 0);
    }

    #[test]
    fn a_site_uses_an_instance_when_its_env_names_every_port_key() {
        let keys = vec![
            ("DB_HOST", "127.0.0.1".to_owned()),
            ("DB_PORT", "3306".to_owned()),
        ];
        let projects = vec![
            (
                "shop.test".to_owned(),
                "DB_HOST=127.0.0.1\nDB_PORT=3306\n".to_owned(),
            ),
            (
                "blog.test".to_owned(),
                "DB_HOST=127.0.0.1\nDB_PORT=5432\n".to_owned(),
            ),
            ("docs.test".to_owned(), "APP_NAME=docs\n".to_owned()),
        ];
        assert_eq!(uses(&keys, &projects), vec!["shop.test".to_owned()]);
        assert!(uses(&[], &projects).is_empty(), "no keys, no users");
    }

    #[test]
    fn port_options_are_role_and_number() {
        assert_eq!(
            parse_ports(&["smtp=2525".into(), "http=8080".into()]).unwrap(),
            BTreeMap::from([("http".into(), 8080), ("smtp".into(), 2525)])
        );
        assert!(parse_ports(&["smtp".into()]).is_err());
        assert!(parse_ports(&["smtp=0".into()]).is_err());
        assert!(parse_ports(&["smtp=70000".into()]).is_err());
    }

    #[test]
    fn ports_skip_what_is_taken_and_refuse_unknown_roles() {
        let mailpit = kiln_services::provider("mailpit").unwrap();
        // A port another program holds, for the asked-for case.
        let held = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let held_port = held.local_addr().unwrap().port();
        let others = BTreeMap::from([
            (1025, "Kiln's mailpit-1".to_owned()),
            (8025, "Kiln's mailpit-1".to_owned()),
        ]);
        let chosen = choose_ports(mailpit, &BTreeMap::new(), &others).unwrap();
        assert_ne!(chosen["smtp"], 1025, "taken by another instance");
        assert_ne!(chosen["http"], 8025, "taken by another instance");
        assert_ne!(chosen["smtp"], chosen["http"]);

        let asked = BTreeMap::from([("smtp".into(), held_port)]);
        assert!(
            choose_ports(mailpit, &asked, &BTreeMap::new()).is_err(),
            "port in use"
        );
        let asked = BTreeMap::from([("smtp".into(), 1025)]);
        let err = choose_ports(mailpit, &asked, &others).unwrap_err();
        assert!(err.contains("Kiln's mailpit-1"), "{err}");
        let asked = BTreeMap::from([("imap".into(), 1143)]);
        assert!(
            choose_ports(mailpit, &asked, &BTreeMap::new()).is_err(),
            "no such role"
        );
        drop(held);
    }
}
