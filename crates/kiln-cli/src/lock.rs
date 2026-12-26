//! One change at a time (ADR 0026 §1): `<state>/kiln.lock`, held by a command that changes Kiln's
//! state, and let go while a program that takes minutes runs in a project.

use std::fs::{File, TryLockError};
use std::sync::{Mutex, PoisonError};

/// The lock while this command has it.
static HELD: Mutex<Option<File>> = Mutex::new(None);

fn held() -> std::sync::MutexGuard<'static, Option<File>> {
    HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Takes `<state>/kiln.lock`, waiting (and saying so) while another change holds it.
pub(crate) fn change_lock() -> Result<Option<File>, String> {
    let Some(dir) = kiln_state::default_state_dir() else {
        return Ok(None);
    };
    lock_in(&dir)
}

fn lock_in(dir: &std::path::Path) -> Result<Option<File>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let path = dir.join("kiln.lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            say_err!("Waiting for another kiln command (or Kiln's daemon) to finish…");
            file.lock()
                .map_err(|e| format!("cannot lock {}: {e}", path.display()))?;
        }
        Err(TryLockError::Error(e)) => {
            return Err(format!("cannot lock {}: {e}", path.display()));
        }
    }
    Ok(Some(file))
}

/// Runs a command that changes Kiln's state, with the lock.
pub(crate) fn with_lock<T>(run: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    *held() = change_lock()?;
    let result = run();
    *held() = None;
    result
}

/// Runs `long` without the lock, if this command holds it, and takes it again after: Composer or
/// npm in one project needn't hold up every other change (I-151). Only for what changes nothing of
/// Kiln's; whoever goes on reads Kiln's state anew.
pub(crate) fn without_lock<T>(long: impl FnOnce() -> T) -> Result<T, String> {
    let had = held().take().is_some();
    let result = long();
    if had {
        *held() = change_lock()?;
    }
    Ok(result)
}

/// Held while `project` is set up: the change lock is let go meanwhile, and two Composers in one
/// folder would break each other's work.
///
/// # Errors
/// Another `kiln` is setting it up.
pub(crate) fn set_up_of(project: &std::path::Path) -> Result<Option<File>, String> {
    match kiln_state::default_state_dir() {
        Some(dir) => set_up_in(&dir.join("locks"), project).map(Some),
        None => Ok(None),
    }
}

fn set_up_in(dir: &std::path::Path, project: &std::path::Path) -> Result<File, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    // Windows tells no case apart, and a path isn't a file's name.
    let name = project.to_string_lossy().to_lowercase();
    let name = kiln_pki::sha256_fingerprint(name.as_bytes()).replace(':', "");
    let path = dir.join(format!("{name}.lock"));
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(format!(
            "another kiln command is setting up {}: wait for it",
            project.display()
        )),
        Err(TryLockError::Error(e)) => Err(format!("cannot lock {}: {e}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether it comes true within two seconds. On Linux a program another test starts holds a copy
    /// of the lock until it runs, so a lock just let go can be held for a moment more.
    fn soon(is: impl Fn() -> bool) -> bool {
        (0..100).any(|_| {
            is() || {
                std::thread::sleep(std::time::Duration::from_millis(20));
                false
            }
        })
    }

    #[test]
    fn a_folder_is_set_up_by_one_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = std::path::Path::new;
        let first = set_up_in(dir.path(), path("D:/Code/shop")).unwrap();
        let again = set_up_in(dir.path(), path("D:/code/Shop")).unwrap_err();
        assert!(again.contains("another kiln command"), "{again}");
        assert!(set_up_in(dir.path(), path("D:/Code/blog")).is_ok());
        drop(first);
        assert!(soon(|| set_up_in(dir.path(), path("D:/Code/shop")).is_ok()));
    }

    #[test]
    fn only_a_command_that_has_the_lock_lets_it_go_and_takes_it_again() {
        let dir = tempfile::tempdir().unwrap();
        let free = || {
            let file = File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .open(dir.path().join("kiln.lock"))
                .unwrap();
            file.try_lock().is_ok()
        };
        *held() = lock_in(dir.path()).unwrap();
        assert!(!free());
        let had = held().take();
        assert!(had.is_some());
        drop(had);
        assert!(soon(free), "gone with the file");
        // Without it, nothing is taken.
        assert_eq!(without_lock(|| 7), Ok(7));
        assert!(held().is_none());
    }
}
