//! `kiln daemon start | stop | status | call` ([ADR 0026] §5): the optional per-user daemon.
//!
//! [ADR 0026]: ../../../docs/adr/0026-kilnd-daemon-and-local-api.md

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use kiln_daemon::{Client, ClientError, Paths};
use serde_json::Value;

/// How long `start` waits for the API to answer, and `stop` for the daemon to exit.
const WAIT: Duration = Duration::from_secs(10);

fn paths() -> Result<Paths, String> {
    Paths::for_user().ok_or_else(|| "cannot determine Kiln's data directories".to_owned())
}

fn exe() -> Result<PathBuf, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = me.with_file_name(kiln_daemon::EXE_NAME);
    if exe.is_file() {
        Ok(exe)
    } else {
        Err(format!(
            "{} is missing; it ships next to kiln",
            exe.display()
        ))
    }
}

/// Connects and checks the API version, or `None` if the daemon isn't running.
fn connect(paths: &Paths) -> Result<Option<Client>, String> {
    match Client::connect(&paths.socket) {
        Ok(mut client) => {
            let hello = client.hello().map_err(|e| e.to_string())?;
            if hello.api != kiln_daemon::proto::API_VERSION {
                return Err(format!(
                    "Kiln's daemon speaks API {} but this kiln speaks {}; restart it with `kiln daemon stop` and `kiln daemon start`",
                    hello.api,
                    kiln_daemon::proto::API_VERSION
                ));
            }
            Ok(Some(client))
        }
        Err(ClientError::NotRunning) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

fn pid_of(client: &mut Client) -> Result<u64, String> {
    let status = client
        .call("daemon.status", Value::Null)
        .map_err(|e| e.to_string())?;
    Ok(status["pid"].as_u64().unwrap_or_default())
}

pub fn start() -> Result<(), String> {
    let paths = paths()?;
    // Until it answers, so a shutdown that comes now finds it (ADR 0117).
    let _turn = kiln_sys::stopping::to_start().map_err(|e| e.to_string())?;
    if let Some(mut client) = connect(&paths)? {
        say!(
            "Kiln's daemon is already running (PID {}).",
            pid_of(&mut client)?
        );
        return Ok(());
    }
    let mut command = Command::new(exe()?);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = kiln_sys::background::spawn_background(&mut command)
        .map_err(|e| format!("cannot start Kiln's daemon: {e}"))?;
    let deadline = Instant::now() + WAIT;
    loop {
        if let Some(mut client) = connect(&paths)? {
            say!(
                "Kiln's daemon started (PID {}). It keeps the web server running and logs to {}.",
                pid_of(&mut client)?,
                paths.log.display()
            );
            return Ok(());
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(format!(
                "Kiln's daemon exited at once ({status}); see {}",
                paths.log.display()
            ));
        }
        if Instant::now() > deadline {
            return Err(format!(
                "Kiln's daemon didn't answer within {} s; see {}",
                WAIT.as_secs(),
                paths.log.display()
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Whether a daemon runs for this user, whether it answers already or not: it holds its lock from
/// its first moment to its last.
pub(crate) fn runs() -> bool {
    paths().is_ok_and(|paths| holds_lock(&paths))
}

fn holds_lock(paths: &Paths) -> bool {
    std::fs::File::options()
        .write(true)
        .open(&paths.lock)
        .is_ok_and(|file| matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
}

/// The running daemon, waited for if it has only just been started; `None` if there is none.
fn running(paths: &Paths) -> Result<Option<Client>, String> {
    let deadline = Instant::now() + WAIT;
    loop {
        let answer = connect(paths);
        if let Ok(Some(client)) = answer {
            return Ok(Some(client));
        }
        if !holds_lock(paths) {
            return Ok(None);
        }
        if Instant::now() > deadline {
            return Err(answer.err().unwrap_or_else(|| {
                "Kiln's daemon runs, but doesn't answer. Ending kilnd in Task Manager helps".into()
            }));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Stops the daemon if it runs, and returns its PID then. It is gone when this returns.
pub fn stop_quietly() -> Result<Option<u32>, String> {
    let paths = paths()?;
    match running(&paths)? {
        Some(client) => end(&paths, client).map(Some),
        None => Ok(None),
    }
}

/// [`stop_quietly`], once what it was asked to do is done: such a job goes on without it, and would
/// still run from Kiln's files.
///
/// # Errors
/// A job is still running after a minute. The daemon runs on then.
pub(crate) fn stop_with_its_jobs() -> Result<Option<u32>, String> {
    const FOR_JOBS: Duration = Duration::from_mins(1);
    let paths = paths()?;
    let Some(mut client) = running(&paths)? else {
        return Ok(None);
    };
    let deadline = Instant::now() + FOR_JOBS;
    let mut said = false;
    loop {
        let jobs = client
            .call("jobs.list", Value::Null)
            .map_err(|e| e.to_string())?;
        let running = running_jobs(&jobs);
        if running.is_empty() {
            return end(&paths, client).map(Some);
        }
        for (id, command) in &running {
            // A command of a project, such as a queue worker: it may have no end of its own.
            if command.starts_with("run ") {
                let _ = client.call("jobs.stop", serde_json::json!({ "job": id }));
            }
        }
        let names = running
            .iter()
            .map(|(_, command)| format!("`kiln {command}`"))
            .collect::<Vec<_>>()
            .join(", ");
        if Instant::now() > deadline {
            return Err(format!(
                "Kiln isn't stopped: {names} is still running. Wait for it and try again"
            ));
        }
        if !said {
            said = true;
            say!("Waiting for {names}…");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The jobs of `jobs.list` that run: number and command.
fn running_jobs(jobs: &Value) -> Vec<(u64, String)> {
    jobs.as_array()
        .into_iter()
        .flatten()
        .filter(|job| job["running"] == true)
        .map(|job| {
            let words: Vec<&str> = job["args"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            (job["job"].as_u64().unwrap_or_default(), words.join(" "))
        })
        .collect()
}

/// Asks the daemon to end, and waits until its process has: Windows keeps its file locked until
/// then, and an installer replaces the file next (ADR 0093 §4). One that doesn't is ended.
fn end(paths: &Paths, mut client: Client) -> Result<u32, String> {
    let pid = u32::try_from(pid_of(&mut client)?).map_err(|e| e.to_string())?;
    let began = kiln_sys::background::began(pid);
    let gone =
        || !holds_lock(paths) && (began.is_none() || kiln_sys::background::began(pid) != began);
    client
        .call("daemon.shutdown", Value::Null)
        .map_err(|e| e.to_string())?;
    drop(client);
    if kiln_sys::background::wait_until(gone, WAIT) {
        return Ok(pid);
    }
    // It answered by this number just now, and is checked to be a kilnd once more.
    if let Some(exe) = image_of(pid) {
        let _ = kiln_sys::background::terminate(pid, &exe, Duration::from_secs(5));
    }
    if kiln_sys::background::wait_until(gone, Duration::from_secs(2)) {
        Ok(pid)
    } else {
        Err(format!("Kiln's daemon (PID {pid}) didn't stop"))
    }
}

/// The program of `pid`, if it is a `kilnd`.
fn image_of(pid: u32) -> Option<PathBuf> {
    #[cfg(windows)]
    let image = kiln_sys::win::Process::open_for_query(pid)
        .ok()??
        .image_path()
        .ok()?;
    #[cfg(not(windows))]
    let image = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    image
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(kiln_daemon::EXE_NAME))
        .then_some(image)
}

pub fn stop() -> Result<(), String> {
    if stop_quietly()?.is_some() {
        // Only mention the web server when there's one to keep running.
        if crate::web::is_running().unwrap_or(false) {
            say!("Kiln's daemon stopped. The web server keeps running; `kiln web stop` stops it.");
        } else {
            say!("Kiln's daemon stopped.");
        }
    } else {
        say!("Kiln's daemon isn't running.");
    }
    Ok(())
}

/// `kiln daemon enable`: start at login (journaled), and now if it isn't running.
pub fn enable(yes: bool) -> Result<(), String> {
    let exe = exe()?;
    crate::apply::autostart_enable(&exe, yes)?;
    if autostart_on(&exe) {
        start()?;
    }
    Ok(())
}

/// `kiln daemon disable`: no longer start at login. A running daemon keeps running.
pub fn disable(yes: bool) -> Result<(), String> {
    crate::apply::autostart_disable(yes)
}

/// Whether this platform's login item starts the `kilnd` at `exe`.
fn autostart_on(exe: &std::path::Path) -> bool {
    kiln_platform::autostart::platform_item()
        .and_then(|item| item.read().ok().flatten())
        .is_some_and(|content| content == kiln_platform::autostart::content_for(exe))
}

/// What Kiln's login item starts: the app, the daemon, or nothing (ADR 0054 §6).
fn print_autostart() {
    let item =
        kiln_platform::autostart::platform_item().and_then(|item| item.read().ok().flatten());
    let kilnd = exe().ok();
    say!(
        "  Starts at login: {}",
        crate::app::login_item_says(item.as_deref(), kilnd.as_deref())
    );
}

pub fn status() -> Result<(), String> {
    let paths = paths()?;
    let Some(mut client) = connect(&paths)? else {
        say!("Kiln's daemon isn't running. `kiln daemon start` starts it.");
        print_autostart();
        return Ok(());
    };
    let call = |client: &mut Client, method: &str| {
        client.call(method, Value::Null).map_err(|e| e.to_string())
    };
    let status = call(&mut client, "daemon.status")?;
    let web = call(&mut client, "web.status")?;
    say!(
        "Kiln's daemon {} is running (PID {}, up {}).",
        status["version"].as_str().unwrap_or("?"),
        status["pid"],
        uptime(status["uptime_secs"].as_u64().unwrap_or_default())
    );
    for (label, key) in [
        ("Web server", "server"),
        ("PHP supervisor", "php_supervisor"),
    ] {
        let state = &web[key];
        match state["state"].as_str() {
            Some("running") => say!("  {label}: running (PID {})", state["pid"]),
            Some("exited") => say!("  {label}: exited on its own; the daemon restarts it"),
            _ => say!("  {label}: stopped"),
        }
    }
    let repairs = status["repairs"].as_array().map_or(0, Vec::len);
    if repairs > 0 {
        say!("  Restarts by the daemon: {repairs}");
    }
    // Services (ADR 0048): their supervisor, and how many instances answer.
    if let Ok(services) = call(&mut client, "services.status") {
        // Projects' own apps have a supervisor of their own (ADR 0102): `kiln sites` lists them.
        let mut instances = services["instances"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        instances.retain(|i| i["kind"] != crate::site_app::KIND);
        let wanted = instances.iter().filter(|i| i["enabled"] == true).count();
        let answering = instances.iter().filter(|i| i["answers"] == true).count();
        match services["supervisor"]["state"].as_str() {
            Some("running") => say!(
                "  Services: {answering} of {wanted} running (supervisor PID {})",
                services["supervisor"]["pid"]
            ),
            Some("exited") => {
                say!("  Services: their supervisor exited on its own; the daemon restarts it");
            }
            _ if instances.is_empty() => say!("  Services: none"),
            _ => say!("  Services: stopped"),
        }
    }
    let service_repairs = status["service_repairs"].as_array().map_or(0, Vec::len);
    if service_repairs > 0 {
        say!("  Services restarted by the daemon: {service_repairs}");
    }
    let ca = &status["ca"];
    if let Some(days) = ca["intermediate_days_left"].as_i64() {
        say!(
            "  Intermediate certificate: {days} day(s) left; renewed by the daemon when fewer than {} are left",
            ca["renew_before_days"]
        );
    }
    let renewals = ca["renewals"].as_array().map_or(0, Vec::len);
    if renewals > 0 {
        say!("  Renewals by the daemon: {renewals}");
    }
    print_autostart();
    say!("  Log: {}", paths.log.display());
    Ok(())
}

fn uptime(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs} s"),
        60..3600 => format!("{} min", secs / 60),
        _ => format!("{} h {} min", secs / 3600, secs % 3600 / 60),
    }
}

/// `kiln daemon call <method> [params]`: one raw API call, for scripts and debugging.
pub fn call(method: &str, params: Option<&str>) -> Result<(), String> {
    let params: Value = match params {
        Some(text) => serde_json::from_str(text).map_err(|e| format!("params aren't JSON: {e}"))?,
        None => Value::Null,
    };
    let paths = paths()?;
    let mut client = connect(&paths)?.ok_or_else(|| ClientError::NotRunning.to_string())?;
    let result = client.call(method, params).map_err(|e| e.to_string())?;
    say!(
        "{}",
        serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_running_jobs_are_waited_for() {
        let jobs = serde_json::json!([
            { "job": 3, "args": ["php", "install", "8.5"], "running": true },
            { "job": 2, "args": ["run", "shop", "pest"], "running": true },
            { "job": 1, "args": ["web", "start"], "running": false },
        ]);
        assert_eq!(
            running_jobs(&jobs),
            [
                (3, "php install 8.5".to_owned()),
                (2, "run shop pest".to_owned())
            ]
        );
        assert_eq!(running_jobs(&Value::Null), []);
    }

    #[test]
    fn uptime_reads_naturally() {
        assert_eq!(uptime(42), "42 s");
        assert_eq!(uptime(600), "10 min");
        assert_eq!(uptime(3 * 3600 + 5 * 60), "3 h 5 min");
    }
}
