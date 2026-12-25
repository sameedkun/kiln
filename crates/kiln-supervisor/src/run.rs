//! The supervisor's main loop ([ADR 0014] §2).
//!
//! [ADR 0014]: ../../../docs/adr/0014-php-cgi-supervisor.md

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use crate::pools::Pools;
use crate::reconcile::{Event, Launcher, Supervisor, WorkerState};

/// How often the supervisor checks its workers and `pools.json`.
pub const TICK: Duration = Duration::from_millis(100);
const RELOAD_EVERY: Duration = Duration::from_millis(250);

/// Runs until `pools_file` is deleted, or `stop` is set because the Windows session ends, then
/// stops every worker. At the session's end the PID file stays, as after a crash, so `kilnd`
/// starts everything again at the next sign-in (ADR 0094).
pub fn run<L: Launcher>(
    pools_file: &Path,
    log_file: &Path,
    launcher: L,
    stop: &AtomicBool,
) -> io::Result<()> {
    let mut log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_file)?;
    let status_file = pools_file.with_file_name(crate::handle::STATUS_FILE);
    let mut written: Option<Vec<Shape>> = None;
    let mut supervisor = Supervisor::new(launcher);
    let mut desired = Pools::default();
    let mut seen: Option<SystemTime> = None;
    let mut last_check = Instant::now()
        .checked_sub(RELOAD_EVERY)
        .unwrap_or_else(Instant::now);
    write_line(
        &mut log,
        &format!("supervisor {} started", std::process::id()),
    );

    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        // Windows ends the workers from here on; one started now would only fail.
        if kiln_sys::session::ending() {
            std::thread::sleep(TICK);
            continue;
        }
        if last_check.elapsed() >= RELOAD_EVERY {
            last_check = Instant::now();
            let modified = std::fs::metadata(pools_file).and_then(|m| m.modified());
            match modified {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    write_line(&mut log, "pools.json removed: stopping");
                    break;
                }
                Err(e) => write_line(&mut log, &format!("cannot read pools.json: {e}")),
                Ok(modified) if seen != Some(modified) => match Pools::read(pools_file) {
                    Ok(Some(pools)) => {
                        seen = Some(modified);
                        let workers: usize = pools.pools.iter().map(|p| p.workers.len()).sum();
                        write_line(
                            &mut log,
                            &format!(
                                "pools.json: {} pool(s), {workers} worker(s)",
                                pools.pools.len()
                            ),
                        );
                        desired = pools;
                    }
                    Ok(None) => {}
                    // Keep the previous pools rather than stopping on a bad file.
                    Err(e) => write_line(&mut log, &format!("ignoring invalid pools.json: {e}")),
                },
                Ok(_) => {}
            }
        }
        let now = Instant::now();
        for event in supervisor.reconcile(&desired, now) {
            log_event(&mut log, &event);
        }
        write_status(
            &status_file,
            &supervisor.states(now),
            &mut written,
            &mut log,
        );
        std::thread::sleep(TICK);
    }
    let events = if stop.load(Ordering::SeqCst) {
        write_line(&mut log, "the Windows session is ending: stopping");
        let began = Instant::now();
        let (events, asked) = supervisor.stop_for_session_end();
        write_line(
            &mut log,
            &format!(
                "everything stopped in {} ms (asked to close: {})",
                began.elapsed().as_millis(),
                if asked.is_empty() {
                    "none".to_owned()
                } else {
                    asked.join(", ")
                }
            ),
        );
        events
    } else {
        supervisor.stop_all()
    };
    for event in events {
        log_event(&mut log, &event);
    }
    let _ = std::fs::remove_file(&status_file);
    write_line(&mut log, "supervisor stopped");
    Ok(())
}

/// What a worker's state is but for its time up.
type Shape = (String, u16, bool, bool, Option<u32>);

/// Writes `status.json` when a worker's state changed (not merely its time up): written
/// aside and renamed, so a reader never sees half a file.
fn write_status(
    path: &Path,
    states: &[WorkerState],
    written: &mut Option<Vec<Shape>>,
    log: &mut impl Write,
) {
    let shape: Vec<_> = states
        .iter()
        .map(|s| (s.pool.clone(), s.port, s.up, s.failing, s.pid))
        .collect();
    if written.as_ref() == Some(&shape) {
        return;
    }
    let aside = path.with_extension("json.new");
    let result = serde_json::to_vec(states)
        .map_err(io::Error::other)
        .and_then(|bytes| std::fs::write(&aside, bytes))
        .and_then(|()| kiln_sys::rename_replace(&aside, path));
    if let Err(e) = result {
        // Said once per change; without the file, Kiln reads states as an older supervisor's.
        write_line(log, &format!("cannot write status.json: {e}"));
        let _ = std::fs::remove_file(path);
    }
    *written = Some(shape);
}

fn log_event(log: &mut impl Write, event: &Event) {
    let line = match event {
        // A program on no port (a queue worker, ADR 0060) is never recycled, and Kiln waits
        // for this line to know it started; every other start is routine.
        Event::Started { pool, port: 0 } => format!("{pool} :0 started"),
        Event::Started { .. } => return,
        Event::Exited {
            pool,
            port,
            crashed: false,
            ..
        } => format!("{pool} :{port} recycled"),
        Event::Exited {
            pool,
            port,
            crashed: true,
            retry_in,
        } => format!(
            "{pool} :{port} failed (non-zero exit); restarting in {} ms (see php-errors.log)",
            retry_in.as_millis()
        ),
        Event::StartFailed {
            pool,
            port,
            error,
            retry_in,
        } => format!(
            "{pool} :{port} failed to start: {error}; retrying in {} ms",
            retry_in.as_millis()
        ),
        Event::Stopped { pool, port } => format!("{pool} :{port} stopped"),
    };
    write_line(log, &line);
}

fn write_line(log: &mut impl Write, line: &str) {
    let secs = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let _ = writeln!(log, "{secs} {line}");
}
