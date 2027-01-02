//! Stopping all of Kiln, for `kiln shutdown` and `kiln uninstall` ([ADR 0117]): nothing starts it
//! meanwhile, and "stopped" is said only once nothing of it runs any more.
//!
//! [ADR 0117]: ../../../docs/adr/0117-stopped-means-stopped.md

use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use kiln_sys::background::{self, ProcStatus};
use kiln_sys::stopping::Stopping;

/// How long it waits for a change that is under way.
const FOR_A_CHANGE: Duration = Duration::from_mins(1);
/// How long it waits for what is being started: a database gets a minute to come up, and its
/// supervisor three quarters of one to stop if it doesn't.
const FOR_STARTS: Duration = Duration::from_mins(2);
/// How long what was told to stop gets to be gone.
const TO_BE_GONE: Duration = Duration::from_secs(15);
/// The setup that runs `kiln shutdown`, by its process number: nothing starts Kiln until it ends.
const SETUP_PID: &str = "KILN_SETUP_PID";
/// What each shutdown did, in Kiln's logs: a setup shows its steps to nobody when it runs silently.
const LOG: &str = "shutdown.log";
const LOG_MOST: u64 = 256 * 1024;

/// `kiln shutdown` (ADR 0093 §4): everything that runs from Kiln's programs stops, and what
/// should run stays as it was, so an installer can replace the files and start it all again.
pub fn shutdown() -> Result<(), String> {
    let stopping = everything()?;
    if let Some(setup) = std::env::var(SETUP_PID)
        .ok()
        .and_then(|pid| pid.trim().parse().ok())
        && let Err(e) = stopping.until_ends(setup)
    {
        note(&format!("nothing waits for the setup ({setup}): {e}"));
    }
    say!(
        "Kiln is stopped; nothing was marked stopped. Opening the app starts the web server and PHP again, and `kiln services resume` the services."
    );
    Ok(())
}

/// Stops all that Kiln runs. Nothing starts it for as long as the answer lives.
///
/// # Errors
/// Something still runs, by name.
pub(crate) fn everything() -> Result<Stopping, String> {
    note("stopping everything");
    let result = stop_all();
    match &result {
        Ok(_) => note("nothing runs any more"),
        Err(e) => note(&format!("not stopped: {e}")),
    }
    result
}

fn stop_all() -> Result<Stopping, String> {
    // An installer comes this way too: a rollback cut off is a database that has lost a part.
    crate::loading::wait_for_all(crate::loading::FOR_SHUTDOWN);
    let state = kiln_state::default_state_dir().ok_or("cannot determine the state directory")?;
    // First what is under way ends by itself. While a job waits for its turn nothing is locked, or
    // it would be refused half-way.
    crate::daemon::wait_for_jobs()?;
    crate::lock::for_shutdown(&state, FOR_A_CHANGE, &mut |who| {
        told(&format!("Waiting for {who}…"));
    })?;
    let mut stopping = kiln_sys::stopping::stop(&state, FOR_STARTS, &mut || {
        told("Waiting for what Kiln is starting…");
    })
    .map_err(|e| match e.kind() {
        std::io::ErrorKind::TimedOut => format!("{e}. Nothing was stopped; try again in a minute"),
        _ => format!("cannot keep Kiln from being started meanwhile: {e}"),
    })?;
    // Those that came since: they are turned away, or change nothing of Kiln's.
    crate::daemon::wait_for_jobs()?;
    let mut ran = running();
    // The app first: it would start the daemon again (ADR 0054 §2).
    if let Some(pid) = crate::app::stop_quietly()? {
        told(&format!("Stopped Kiln's app (PID {pid})."));
        ran.extend(commands_of(pid));
    }
    // Then the daemon, so it doesn't restart what is stopped next.
    if let Some(pid) = crate::daemon::stop_quietly()? {
        // Its repairs go on without it. They can't start anything now, and end soon.
        ran.extend(commands_of(pid));
        told(&format!("Stopped Kiln's daemon (PID {pid})."));
    }
    if let Some(pid) = crate::web::server()?.stop().map_err(|e| e.to_string())? {
        told(&format!("Stopped the web server (PID {pid})."));
    }
    // Whichever copy of Kiln started them: an installed Kiln takes over from a build in
    // `target`, whose supervisors would hold the ports (ADR 0093 §4).
    let stop = |of: kiln_supervisor::SupervisorHandle, what: &str| -> Result<(), String> {
        if let Some(pid) = of.of_any_copy().stop().map_err(|e| e.to_string())? {
            told(&format!("Stopped {what} (supervisor PID {pid})."));
        }
        Ok(())
    };
    stop(crate::pool::supervisor()?, "the PHP workers")?;
    // One that was still taking its snapshot has begun to load since.
    crate::loading::wait_for_all(Duration::from_mins(1));
    stop(crate::service::supervisor()?, "the services")?;
    stop(crate::site_app::supervisor()?, "projects' own apps")?;
    all_gone(&ran)?;
    stopping
        .done()
        .map_err(|e| format!("Kiln is stopped, but that can't be written down: {e}"))?;
    Ok(stopping)
}

/// A process of Kiln's: what it is, its number and when it began.
#[derive(Debug, Clone, PartialEq, Eq)]
struct One {
    what: String,
    pid: u32,
    began: u64,
}

impl One {
    fn of(what: impl Into<String>, pid: u32) -> Option<Self> {
        Some(Self {
            what: what.into(),
            pid,
            began: background::began(pid)?,
        })
    }

    fn runs(&self) -> bool {
        background::began(self.pid) == Some(self.began)
    }
}

/// What Kiln knows that it runs: by its own records, so programs from elsewhere too, such as those
/// of a service the user defined.
fn running() -> Vec<One> {
    let mut all = Vec::new();
    let mut add = |what: &str, status: Option<ProcStatus>| {
        if let Some(ProcStatus::Running { pid }) = status {
            all.extend(One::of(what, pid));
        }
    };
    add(
        "the web server",
        crate::web::server().ok().and_then(|s| s.status().ok()),
    );
    let mut workers = Vec::new();
    for (what, supervisor) in [
        ("the PHP workers' supervisor", crate::pool::supervisor()),
        ("the services' supervisor", crate::service::supervisor()),
        ("the apps' supervisor", crate::site_app::supervisor()),
    ] {
        let Ok(supervisor) = supervisor.map(kiln_supervisor::SupervisorHandle::of_any_copy) else {
            continue;
        };
        add(what, supervisor.status().ok());
        workers.extend(supervisor.workers().ok().flatten().unwrap_or_default());
    }
    all.extend(workers.into_iter().filter_map(|w| One::of(w.pool, w.pid?)));
    all
}

/// Waits until nothing of `ran` runs any more, nor anything else of this Kiln's.
fn all_gone(ran: &[One]) -> Result<(), String> {
    let until = Instant::now() + TO_BE_GONE;
    loop {
        let mut left: Vec<One> = ran.iter().filter(|one| one.runs()).cloned().collect();
        for one in found() {
            if !left.iter().any(|l| l.pid == one.pid) {
                left.push(one);
            }
        }
        let daemon = crate::daemon::runs();
        if left.is_empty() && !daemon {
            return Ok(());
        }
        if Instant::now() >= until {
            let mut names: Vec<String> = left
                .iter()
                .map(|one| {
                    // It was started in an administrator's terminal, and only from one can it be ended.
                    let admin = if background::may_end(one.pid) {
                        ""
                    } else {
                        ", as administrator"
                    };
                    format!("{} (PID {}{admin})", one.what, one.pid)
                })
                .collect();
            if daemon {
                names.push("Kiln's daemon".to_owned());
            }
            return Err(format!(
                "Kiln isn't stopped: {} still run{}. Ending it in Task Manager and trying again helps",
                names.join(", "),
                if names.len() == 1 { "s" } else { "" }
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The `kiln` commands that `program`, the app or the daemon, had started before it ended just now.
#[cfg(windows)]
fn commands_of(program: u32) -> Vec<One> {
    let parents = kiln_sys::win::process_parents().unwrap_or_default();
    kiln_sys::win::processes()
        .unwrap_or_default()
        .into_iter()
        .filter(|(pid, name)| {
            name.eq_ignore_ascii_case("kiln.exe") && parents.get(pid) == Some(&program)
        })
        .filter_map(|(pid, _)| One::of("a kiln command", pid))
        .collect()
}

#[cfg(not(windows))]
fn commands_of(_program: u32) -> Vec<One> {
    Vec::new()
}

/// Programs that run from this Kiln's data folder and serve something, whoever started them. Not
/// those a user runs themselves from there, such as `php artisan` or a database's client.
#[cfg(windows)]
fn found() -> Vec<One> {
    let Some(local) = kiln_state::default_local_dir() else {
        return Vec::new();
    };
    let local = crate::uninstall::canonical(&local);
    kiln_sys::win::processes()
        .unwrap_or_default()
        .into_iter()
        // The name first: a PC runs hundreds of programs.
        .filter(|(_, name)| serves(name))
        .filter_map(|(pid, name)| {
            let process = kiln_sys::win::Process::open_for_query(pid).ok()??;
            within(&process.image_path().ok()?, &local).then(|| One::of(name, pid))?
        })
        .collect()
}

#[cfg(not(windows))]
fn found() -> Vec<One> {
    Vec::new()
}

#[cfg_attr(not(windows), allow(dead_code))]
fn serves(program: &str) -> bool {
    let name = program.to_lowercase();
    // Kiln's own links to services' programs, and the one of them that starts others by another name.
    name.starts_with("kiln-") || name == "php-cgi.exe" || name == "postgres.exe"
}

#[cfg_attr(not(windows), allow(dead_code))]
fn within(file: &Path, folder: &Path) -> bool {
    let lower = |p: &Path| p.to_string_lossy().to_lowercase().replace('/', "\\");
    lower(file).starts_with(&format!("{}\\", lower(folder)))
}

/// Says it, and keeps it in the log.
fn told(line: &str) {
    say!("{line}");
    note(line);
}

/// Keeps a line in the log, if Kiln has a folder for it.
fn note(line: &str) {
    let Some(logs) = kiln_state::default_local_dir()
        .map(|local| local.join("logs"))
        .filter(|logs| logs.is_dir())
    else {
        return;
    };
    let path = logs.join(LOG);
    let _ = kiln_supervisor::logfile::rotate_if_over(&path, LOG_MOST);
    if let Ok(mut file) = std::fs::File::options()
        .create(true)
        .append(true)
        .open(&path)
    {
        let at = time::OffsetDateTime::now_utc();
        let _ = writeln!(file, "{at} [{}] {line}", std::process::id());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_serves_from_kilns_folder_is_its_own_and_a_users_program_is_not() {
        for program in [
            "kiln-caddy.exe",
            "KILN-mysqld.exe",
            "php-cgi.exe",
            "postgres.exe",
        ] {
            assert!(serves(program), "{program}");
        }
        for program in ["php.exe", "mysql.exe", "node.exe", "psql.exe", "kiln.exe"] {
            assert!(!serves(program), "{program}");
        }
        let kiln = Path::new(r"C:\Users\a\AppData\Local\Kiln");
        assert!(within(
            Path::new(r"c:\users\a\appdata\local\kiln\php\8.5.1\php-cgi.exe"),
            kiln
        ));
        // Another tool's PHP, and a folder whose name only begins like Kiln's.
        for other in [
            r"C:\Users\a\.config\herd\bin\php85\php-cgi.exe",
            r"C:\Users\a\AppData\Local\KilnOther\php-cgi.exe",
        ] {
            assert!(!within(Path::new(other), kiln), "{other}");
        }
    }

    #[test]
    fn a_process_is_known_by_its_number_and_when_it_began() {
        let me = One::of("this test", std::process::id());
        if cfg!(any(windows, target_os = "linux")) {
            let me = me.unwrap();
            assert!(me.runs());
            // Another one has its number now.
            assert!(
                !One {
                    began: me.began + 1,
                    ..me
                }
                .runs()
            );
        }
    }
}
