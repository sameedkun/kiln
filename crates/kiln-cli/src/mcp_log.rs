//! The record of what AI assistants changed through `kiln mcp` ([ADR 0100]): a text file beside
//! Kiln's logs, one line when a change starts and one when it ends. It holds which program
//! asked, the tool and its checked arguments, never what a command said.
//!
//! [ADR 0100]: ../../../docs/adr/0100-what-assistants-may-do.md

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Its size before it is rotated; two older files are kept.
const LIMIT: u64 = 1024 * 1024;

/// `assistants.log`, beside the daemon's log.
#[must_use]
pub fn path() -> Option<PathBuf> {
    Some(
        kiln_daemon::Paths::for_user()?
            .log
            .with_file_name("assistants.log"),
    )
}

/// Adds a line, with the time.
///
/// # Errors
/// The file can't be written.
pub fn write(line: &str) -> Result<(), String> {
    let path = path().ok_or("cannot determine Kiln's log folder")?;
    let now = time::OffsetDateTime::now_utc();
    let stamp = format!(
        "{}-{:02}-{:02} {:02}:{:02}:{:02}Z",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    );
    append(&path, &format!("{stamp} {line}"), LIMIT)
        .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// Several assistants write here at once, each through its own `kiln mcp`: one at a time, by a
/// lock beside the file, as the file itself may be moved aside.
fn append(path: &Path, line: &str, limit: u64) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("lock"))?;
    lock.lock()?;
    kiln_supervisor::logfile::rotate_if_over(path, limit)?;
    // One line, whatever is in it.
    let line = line.replace(['\r', '\n'], " ");
    File::options()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(format!("{line}\n").as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_from_several_writers_stay_whole_and_the_file_stays_small() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("logs").join("assistants.log");
        std::thread::scope(|s| {
            for writer in 0..4 {
                let path = &path;
                s.spawn(move || {
                    for n in 0..25 {
                        append(path, &format!("{writer} {n}\nend"), 200).unwrap();
                    }
                });
            }
        });
        let files: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap())
            .filter(|e| e.path().extension().is_none_or(|x| x != "lock"))
            .collect();
        assert_eq!(files.len(), 3, "{files:?}");
        for file in files {
            assert!(file.metadata().unwrap().len() < 300);
            let text = std::fs::read_to_string(file.path()).unwrap();
            assert!(text.lines().all(|l| l.ends_with(" end")), "{text}");
        }
    }
}
