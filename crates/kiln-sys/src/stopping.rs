//! While Kiln is being stopped, nothing starts it ([ADR 0117]).
//!
//! Whatever starts a program in the background has a share of one lock until that program can be
//! found ([`to_start`]). A shutdown ([`stop`]) first takes a second lock, which turns away whoever
//! comes, and then the first one alone: by then nobody is starting anything, and what runs can be
//! counted. Locks go with the process that holds them, however it ends, so a shutdown that crashes
//! leaves nothing behind.
//!
//! A command may have begun before a shutdown and come to its start after it. Each shutdown that
//! stopped Kiln is counted, and a program that saw another count when it began ([`watch`]) starts
//! nothing. One that gave up isn't: what was under way goes on.
//!
//! [ADR 0117]: ../../../docs/adr/0117-stopped-means-stopped.md

use std::fs::{File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

const STARTING: &str = "starting.lock";
const STOPPING: &str = "stopping.lock";
const STOPS: &str = "stops";
/// The setup that replaces Kiln's files, while it does. The setup deletes it before it starts Kiln.
pub const SETUP: &str = "setup";
/// A setup is over after this long, whatever its process says.
const SETUP_MOST: Duration = Duration::from_mins(30);

struct Watched {
    dir: PathBuf,
    /// How often Kiln had been stopped when this program began.
    stops: Option<u64>,
}

static WATCHED: OnceLock<Watched> = OnceLock::new();
/// This program is the one that stops Kiln.
static STOPS_IT: AtomicBool = AtomicBool::new(false);

fn dir_in(state: &Path) -> PathBuf {
    state.join("locks")
}

fn stops(dir: &Path) -> Option<u64> {
    std::fs::read_to_string(dir.join(STOPS))
        .ok()
        .and_then(|text| text.trim().parse().ok())
}

/// The first thing a program of Kiln's does, with Kiln's state folder. Without it, [`to_start`]
/// refuses nothing.
pub fn watch(state: &Path) {
    let dir = dir_in(state);
    let stops = stops(&dir);
    let _ = WATCHED.set(Watched { dir, stops });
}

fn open(path: &Path) -> io::Result<File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
}

/// Held by whoever starts something, until it can be found: its PID is written, or it listens.
#[derive(Debug)]
pub struct Starting {
    _share: Option<File>,
}

/// Why nothing may be started. Its text is for the user.
fn refused(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::ResourceBusy, why)
}

/// A turn to start something in the background.
///
/// # Errors
/// Kiln is being stopped, or was since this program began, or its setup replaces its files.
pub fn to_start() -> io::Result<Starting> {
    match WATCHED.get() {
        Some(watched) => turn(&watched.dir, watched.stops, STOPS_IT.load(Ordering::SeqCst)),
        None => Ok(Starting { _share: None }),
    }
}

/// Whether somebody is stopping Kiln now, or has since this program began. Never of the one that does.
#[must_use]
pub fn stopped_meanwhile() -> bool {
    WATCHED.get().is_some_and(|watched| {
        !STOPS_IT.load(Ordering::SeqCst)
            && (stops(&watched.dir) != watched.stops || is_stopped_now(&watched.dir))
    })
}

fn is_stopped_now(dir: &Path) -> bool {
    open(&dir.join(STOPPING))
        .is_ok_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)))
}

fn turn(dir: &Path, seen: Option<u64>, stops_it: bool) -> io::Result<Starting> {
    const NOW: &str = "Kiln is being stopped, so nothing is started. Try again when that is done";
    if stops_it {
        return Err(refused(NOW));
    }
    let share = open(&dir.join(STARTING))?;
    for file in [&share, &open(&dir.join(STOPPING))?] {
        match file.try_lock_shared() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(refused(NOW)),
            Err(TryLockError::Error(e)) => return Err(e),
        }
    }
    // Read while this has its share: no shutdown can end in between.
    if stops(dir) != seen {
        return Err(refused(
            "Kiln was stopped while this was under way, so nothing is started any more. Run it again to start it",
        ));
    }
    if setup_runs(&dir.join(SETUP)) {
        return Err(refused(
            "Kiln's setup is replacing its files, so nothing is started. It is over when the setup ends",
        ));
    }
    Ok(Starting {
        _share: Some(share),
    })
}

/// Whether the setup noted in `note` still runs.
fn setup_runs(note: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(note) else {
        return false;
    };
    let young = std::fs::metadata(note)
        .and_then(|m| m.modified())
        .ok()
        // One from the future is of a clock that was set back: it could last for years.
        .and_then(|at| SystemTime::now().duration_since(at).ok())
        .is_some_and(|age| age < SETUP_MOST);
    let mut parts = text.split_whitespace();
    let pid = parts.next().and_then(|p| p.parse().ok());
    let began = parts.next().and_then(|p| p.parse().ok());
    young && pid.is_some_and(|pid| began.is_some() && crate::background::began(pid) == began)
}

/// Kiln is being stopped, for as long as this lives: nobody else starts anything.
#[derive(Debug)]
pub struct Stopping {
    dir: PathBuf,
    /// Kiln is stopped, and this shutdown counts.
    done: bool,
    /// Both locks, alone.
    _held: [File; 2],
}

/// Begins a shutdown of the Kiln whose state is in `state`, and waits for whoever is starting
/// something, or stopping Kiln as well, for up to `most`. `waiting` is called once if it takes a
/// moment.
///
/// # Errors
/// Something is still being started after `most` ([`io::ErrorKind::TimedOut`]). Nothing is blocked
/// any more then.
pub fn stop(state: &Path, most: Duration, waiting: &mut dyn FnMut()) -> io::Result<Stopping> {
    let dir = dir_in(state);
    let until = Instant::now() + most;
    let mut said = false;
    let mut alone = |name: &str| -> io::Result<File> {
        let file = open(&dir.join(name))?;
        let began = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(TryLockError::WouldBlock) => {}
                Err(TryLockError::Error(e)) => return Err(e),
            }
            if Instant::now() >= until {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "something of Kiln's is still being started",
                ));
            }
            if !said && began.elapsed() > Duration::from_millis(500) {
                said = true;
                waiting();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let stopping = alone(STOPPING)?;
    let starting = alone(STARTING)?;
    STOPS_IT.store(true, Ordering::SeqCst);
    Ok(Stopping {
        dir,
        done: false,
        _held: [stopping, starting],
    })
}

impl Stopping {
    /// Kiln is stopped: what began before this, or begins before this ends, starts nothing of it.
    ///
    /// # Errors
    /// It can't be written down.
    pub fn done(&mut self) -> io::Result<()> {
        self.count()?;
        self.done = true;
        Ok(())
    }

    fn count(&self) -> io::Result<()> {
        let next = stops(&self.dir).unwrap_or(0).wrapping_add(1);
        // Swapped in whole: a program that begins now reads it without a lock.
        let aside = self.dir.join("stops.new");
        std::fs::write(&aside, next.to_string())?;
        crate::rename_replace(&aside, &self.dir.join(STOPS))
    }

    /// Nothing starts Kiln until process `pid`, its setup, has ended either.
    ///
    /// # Errors
    /// There is no such process, or it can't be noted.
    pub fn until_ends(&self, pid: u32) -> io::Result<()> {
        let began = crate::background::began(pid)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such process"))?;
        std::fs::write(self.dir.join(SETUP), format!("{pid} {began}\n"))
    }
}

impl Drop for Stopping {
    fn drop(&mut self) {
        // An uninstall has deleted the folder: then there is nothing to count either.
        if self.done && self.dir.is_dir() {
            let _ = self.count();
        }
        STOPS_IT.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(refused: io::Result<Starting>) -> String {
        refused.map(|_| ()).unwrap_err().to_string()
    }

    /// On Linux a program another test starts holds a copy of a lock until it runs, so one just let
    /// go can be held for a moment more.
    fn soon(mut is: impl FnMut() -> bool) -> bool {
        (0..100).any(|_| {
            is() || {
                std::thread::sleep(Duration::from_millis(20));
                false
            }
        })
    }

    #[test]
    fn nothing_starts_while_kiln_is_being_stopped_nor_after_if_it_began_before() {
        let state = tempfile::tempdir().unwrap();
        let dir = dir_in(state.path());
        let before = stops(&dir);
        drop(turn(&dir, before, false).unwrap());
        let mut stopping = {
            let mut stopping = None;
            assert!(soon(|| {
                stopping = stop(state.path(), Duration::ZERO, &mut || {}).ok();
                stopping.is_some()
            }));
            stopping.unwrap()
        };
        assert!(text(turn(&dir, before, false)).contains("is being stopped"));
        assert!(is_stopped_now(&dir));
        stopping.done().unwrap();
        // An uninstall goes on for a while: one that begins now has seen the new count.
        let during = stops(&dir);
        assert!(text(turn(&dir, during, false)).contains("is being stopped"));
        drop(stopping);
        // Both that began before its end stay away; one that begins now doesn't.
        assert!(soon(
            || text(turn(&dir, before, false)).contains("was stopped")
        ));
        assert!(text(turn(&dir, during, false)).contains("was stopped"));
        assert!(turn(&dir, stops(&dir), false).is_ok());
        // The one that stops Kiln doesn't start it either, such as by undoing a change.
        assert!(turn(&dir, stops(&dir), true).is_err());
    }

    #[test]
    fn a_shutdown_waits_for_what_is_being_started_and_says_when_it_takes_too_long() {
        let state = tempfile::tempdir().unwrap();
        let dir = dir_in(state.path());
        let starting = turn(&dir, None, false).unwrap();
        let mut said = 0;
        let late = stop(state.path(), Duration::from_millis(700), &mut || said += 1).unwrap_err();
        assert_eq!((late.kind(), said), (io::ErrorKind::TimedOut, 1));
        // It gave up, so it blocks nobody and counts for nothing.
        assert!(soon(|| turn(&dir, None, false).is_ok()));
        let waiter = {
            let state = state.path().to_path_buf();
            std::thread::spawn(move || {
                stop(&state, Duration::from_secs(20), &mut || {}).map(|s| s.dir.clone())
            })
        };
        // While it waits, no other start begins.
        assert!(soon(|| turn(&dir, None, false).is_err()));
        assert!(!waiter.is_finished());
        drop(starting);
        assert_eq!(waiter.join().unwrap().unwrap(), dir);
    }

    /// Something didn't stop, so Kiln still runs: who was told to wait and try again may go on.
    #[test]
    fn a_shutdown_that_gave_up_cancels_nothing() {
        let state = tempfile::tempdir().unwrap();
        let dir = dir_in(state.path());
        let before = stops(&dir);
        let mut stopping = None;
        assert!(soon(|| {
            stopping = stop(state.path(), Duration::ZERO, &mut || {}).ok();
            stopping.is_some()
        }));
        assert!(turn(&dir, before, false).is_err());
        drop(stopping);
        assert!(soon(|| turn(&dir, before, false).is_ok()));
    }

    #[test]
    fn a_setup_blocks_until_it_ends_and_never_for_longer() {
        let state = tempfile::tempdir().unwrap();
        let note = state.path().join(SETUP);
        let me = std::process::id();
        let began = crate::background::began(me).unwrap();
        assert!(!setup_runs(&note), "there is none");
        std::fs::write(&note, format!("{me} {began}\n")).unwrap();
        assert!(setup_runs(&note));
        // Another program has its number now, or nothing is known of it.
        for other in [
            format!("{me} {}", began + 1),
            me.to_string(),
            String::new(),
            format!("4294967294 {began}"),
        ] {
            std::fs::write(&note, other).unwrap();
            assert!(!setup_runs(&note));
        }
        // It hangs, or the clock was set back.
        std::fs::write(&note, format!("{me} {began}\n")).unwrap();
        let file = File::options().write(true).open(&note).unwrap();
        for at in [
            SystemTime::now() - SETUP_MOST - Duration::from_secs(5),
            SystemTime::now() + Duration::from_hours(48),
        ] {
            file.set_modified(at).unwrap();
            assert!(!setup_runs(&note));
        }
    }
}
