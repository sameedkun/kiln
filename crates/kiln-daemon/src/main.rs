//! `kilnd`: Kiln's optional per-user daemon ([ADR 0026]). Started by `kiln daemon start` (or
//! at login, P2-02); it has no console window and writes to its log.
//!
//! [ADR 0026]: ../../../docs/adr/0026-kilnd-daemon-and-local-api.md

// No console window on Windows, also when started at login.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::fs::{File, OpenOptions, TryLockError};
use std::process::ExitCode;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use kiln_daemon::daemon::{Backoff, Log};
use kiln_daemon::server::{self, Events, Handler};
use kiln_daemon::transport::Listener;
use kiln_daemon::{Daemon, Paths};

/// How often the watchdog checks the web stack.
const WATCH_EVERY: Duration = Duration::from_secs(15);

/// Exit code when another daemon already runs for this user.
const ALREADY_RUNNING: u8 = 3;

/// Notes in the log when the Windows session ends. `kilnd` hears first, so its watchdog is
/// still by the time the supervisors stop everything (ADR 0094).
fn hear_the_session_end(log: &Arc<Log>) {
    kiln_sys::session::no_error_boxes();
    let ending = Arc::clone(log);
    if let Err(e) = kiln_sys::session::on_end(
        kiln_sys::session::DAEMON_ORDER,
        "Kiln is stopping",
        Box::new(move || ending.line("the Windows session is ending: nothing is repaired now")),
    ) {
        log.line(&format!("won't hear Windows shut down: {e}"));
    }
}

/// Runs `look` every `every`, except while Windows shuts down: a repair would only fail, and a
/// service Windows ended isn't one that failed (ADR 0094).
fn while_the_session_lasts(every: Duration, mut look: impl FnMut()) {
    loop {
        if kiln_sys::session::ending() {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }
        look();
        std::thread::sleep(every);
    }
}

/// Becomes the daemon of this user: its lock and its socket. A shutdown that begins meanwhile waits
/// until the API listens, and finds it (ADR 0117).
fn begin(paths: &Paths, log: &Log) -> Result<(File, Listener), ExitCode> {
    let refused = |why: String| {
        log.line(&format!("not started: {why}"));
        ExitCode::FAILURE
    };
    kiln_sys::stopping::watch(&paths.state);
    let _turn = kiln_sys::stopping::to_start().map_err(|e| refused(e.to_string()))?;
    let lock = lock(paths)
        .map_err(|e| refused(format!("cannot take {}: {e}", paths.lock.display())))?
        .ok_or_else(|| {
            log.line("not started: another kilnd is already running for this user");
            ExitCode::from(ALREADY_RUNNING)
        })?;
    let listener = Listener::bind(&paths.socket)
        .map_err(|e| refused(format!("cannot listen on {}: {e}", paths.socket.display())))?;
    Ok((lock, listener))
}

fn main() -> ExitCode {
    let Some(paths) = Paths::for_user() else {
        return ExitCode::FAILURE;
    };
    let log = Arc::new(Log::new(paths.log.clone()));
    // The user's own services (ADR 0110), where kiln looks for them.
    kiln_services::defined::look_in(paths.state.join("services"));
    let (_lock, listener) = match begin(&paths, &log) {
        Ok(begun) => begun,
        Err(code) => return code,
    };
    log.line(&format!(
        "started: kilnd {} (PID {}), API on {}",
        env!("CARGO_PKG_VERSION"),
        std::process::id(),
        paths.socket.display()
    ));

    hear_the_session_end(&log);

    let events = Arc::new(Events::default());
    let (shutdown, stop) = mpsc::channel();
    let daemon = Arc::new(Daemon::new(
        paths.clone(),
        Arc::clone(&log),
        Arc::clone(&events),
        shutdown,
    ));

    let handler: Arc<dyn Handler> = daemon.clone();
    let server_log = Arc::clone(&log);
    std::thread::spawn(move || {
        let error = server::serve(&listener, &handler, &events);
        server_log.line(&format!("the API stopped accepting connections: {error}"));
    });
    let watcher = Arc::clone(&daemon);
    std::thread::spawn(move || {
        let mut backoff = Backoff::default();
        let mut service_backoff = Backoff::default();
        let mut app_backoff = Backoff::default();
        while_the_session_lasts(WATCH_EVERY, || {
            let now = Instant::now();
            watcher.watch(&mut backoff, now);
            watcher.watch_services(&mut service_backoff, now);
            watcher.watch_apps(&mut app_backoff, now);
            watcher.check_ca(now);
            watcher.check_snapshots(now);
        });
    });

    // Notifications (ADR 0087): Mailpit and the services supervisor's log, every few seconds.
    let notifier = Arc::clone(&daemon);
    std::thread::spawn(move || {
        let mut watch = kiln_daemon::notify::Watch::default();
        let mut app_watch = kiln_daemon::notify::Watch::default();
        while_the_session_lasts(Duration::from_secs(4), || {
            notifier.watch_notices(&mut watch, Instant::now());
            notifier.watch_app_notices(&mut app_watch, Instant::now());
        });
    });

    // Names without the hosts file (ADR 0078): answered while the feature is on.
    let resolver = Arc::clone(&daemon);
    std::thread::spawn(move || {
        loop {
            if resolver.wildcard_dns_on() {
                resolver.log(&format!("answering .{} on 127.0.0.1:53", resolver.tld()));
                let result =
                    kiln_daemon::dns::serve(&|| resolver.tld(), &|| resolver.wildcard_dns_on());
                match result {
                    Ok(()) => resolver.log("stopped answering names (turned off)"),
                    Err(e) => {
                        resolver.log(&format!(
                            "cannot answer names on 127.0.0.1:53: {e}; trying again in a minute"
                        ));
                        std::thread::sleep(Duration::from_secs(60));
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    });

    let _ = stop.recv();
    // Let the answer to `daemon.shutdown` reach its client.
    std::thread::sleep(Duration::from_millis(200));
    let _ = std::fs::remove_file(&paths.socket);
    log.line("stopped");
    ExitCode::SUCCESS
}

/// Takes the per-user daemon lock; `None` if another daemon holds it.
fn lock(paths: &Paths) -> std::io::Result<Option<File>> {
    if let Some(dir) = paths.lock.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&paths.lock)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e),
    }
}
