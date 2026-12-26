//! `kiln-supervisor --dir <run dir>`: keeps the php-cgi workers listed in `<run dir>/pools.json`
//! running until that file is removed ([ADR 0014]). Started and stopped by `kiln web`.
//!
//! [ADR 0014]: ../../../docs/adr/0014-php-cgi-supervisor.md

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use kiln_supervisor::handle::{ERRORS_FILE, LOG_FILE, POOLS_FILE};
#[cfg(windows)]
use kiln_supervisor::launcher::CONSOLE_OF;
use kiln_supervisor::launcher::PhpCgiLauncher;

/// How long Windows is kept waiting for the workers to stop. Its own screen offers to go on
/// without them after a few seconds.
const SESSION_END_WAIT: Duration = Duration::from_secs(30);

/// Set when the workers are all stopped.
type Done = Arc<(Mutex<bool>, Condvar)>;

/// Sets `stop` when the Windows session ends, and holds Windows until `done` (ADR 0094).
fn stop_with_the_session(dir: &std::path::Path, stop: &Arc<AtomicBool>, done: &Done) {
    // Projects' own apps have a supervisor of their own, in `processes` (ADR 0102).
    let apps = dir
        .parent()
        .and_then(std::path::Path::file_name)
        .is_some_and(|n| n == "processes");
    let (stop, done) = (Arc::clone(stop), Arc::clone(done));
    let heard = kiln_sys::session::on_end(
        kiln_sys::session::SUPERVISOR_ORDER,
        if apps {
            "Kiln is closing your projects' apps"
        } else {
            "Kiln is closing your databases"
        },
        Box::new(move || {
            stop.store(true, Ordering::SeqCst);
            let finished = done.0.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = done
                .1
                .wait_timeout_while(finished, SESSION_END_WAIT, |finished| !*finished);
        }),
    );
    if let Err(e) = heard {
        eprintln!("kiln-supervisor: won't hear Windows shut down: {e}");
    }
}

fn main() -> ExitCode {
    kiln_sys::session::no_error_boxes();
    let mut args = std::env::args_os().skip(1);
    let dir = match (args.next(), args.next(), args.next()) {
        #[cfg(windows)]
        (Some(flag), Some(pid), None) if flag == CONSOLE_OF => {
            let pid = pid.to_str().and_then(|pid| pid.parse().ok());
            // Nobody reads why: the app runs, and only its reloader may be the worse for it.
            return match pid.map(kiln_sys::win::keep_console_awake) {
                Some(Ok(())) => ExitCode::SUCCESS,
                _ => ExitCode::FAILURE,
            };
        }
        (Some(flag), Some(dir), None) if flag == "--dir" => PathBuf::from(dir),
        _ => {
            eprintln!(
                "usage: kiln-supervisor --dir <run directory>  (started by `kiln web start`)"
            );
            return ExitCode::from(2);
        }
    };
    let launcher = match PhpCgiLauncher::new(&dir.join(ERRORS_FILE)) {
        Ok(launcher) => launcher,
        Err(e) => {
            eprintln!("kiln-supervisor: {e}");
            return ExitCode::FAILURE;
        }
    };
    let stop = Arc::new(AtomicBool::new(false));
    let done = Done::default();
    stop_with_the_session(&dir, &stop, &done);
    let result =
        kiln_supervisor::run::run(&dir.join(POOLS_FILE), &dir.join(LOG_FILE), launcher, &stop);
    *done.0.lock().unwrap_or_else(PoisonError::into_inner) = true;
    done.1.notify_all();
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("kiln-supervisor: {e}");
            ExitCode::FAILURE
        }
    }
}
