//! Bounded logs ([ADR 0092] §1): a program's output is read from its pipes and appended
//! here, and the file is rotated when it grows past [`LIMIT`], keeping two older files.
//!
//! [ADR 0092]: ../../../docs/adr/0092-process-logs-and-folders.md

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// A log's size before it is rotated: with `.1` and `.2`, at most three times this.
pub const LIMIT: u64 = 10 * 1024 * 1024;
/// Begins what is meant for a terminal.
const ESC: u8 = 0x1b;
/// A line longer than this is written in pieces rather than held back for its end.
const MAX_PENDING: usize = 64 * 1024;

/// `<name>.log.<n>`: the older files beside a log.
#[must_use]
pub fn older(path: &Path, n: u8) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{n}"));
    PathBuf::from(name)
}

/// Moves `path` to `.1` (and `.1` to `.2`, dropping the old `.2`) if it is at least
/// `limit` bytes. For logs whose writer isn't running, such as the supervisor's own when it
/// starts.
pub fn rotate_if_over(path: &Path, limit: u64) -> io::Result<bool> {
    match std::fs::metadata(path) {
        Ok(m) if m.len() >= limit => {
            shift(path)?;
            Ok(true)
        }
        Ok(_) => Ok(false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn shift(path: &Path) -> io::Result<()> {
    let one = older(path, 1);
    if one.exists() {
        kiln_sys::rename_replace(&one, &older(path, 2))?;
    }
    kiln_sys::rename_replace(path, &one)
}

/// A log that one or more pipes append to. Clones share the file, so lines from a program's
/// stdout, its stderr and its stop command never overwrite each other.
#[derive(Clone, Debug)]
pub struct RotatingLog(Arc<Mutex<Inner>>);

#[derive(Debug)]
struct Inner {
    path: PathBuf,
    limit: u64,
    /// `None` after a failed rotation's reopen: the next append tries again.
    file: Option<File>,
    len: u64,
}

fn open(path: &Path) -> io::Result<(File, u64)> {
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    let len = file.metadata()?.len();
    Ok((file, len))
}

impl RotatingLog {
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::with_limit(path, LIMIT)
    }

    pub fn with_limit(path: &Path, limit: u64) -> io::Result<Self> {
        let (file, len) = open(path)?;
        Ok(Self(Arc::new(Mutex::new(Inner {
            path: path.to_path_buf(),
            limit,
            file: Some(file),
            len,
        }))))
    }

    /// Appends `bytes`, first rotating the file if it is already at its limit. A failure
    /// to write is dropped: a program's output is never worth stopping the program for.
    pub fn append(&self, bytes: &[u8]) {
        let mut inner = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if inner.len >= inner.limit {
            inner.file = None; // closed, so Windows can rename it
            let _ = shift(&inner.path);
            inner.len = 0;
        }
        if inner.file.is_none() {
            match open(&inner.path) {
                Ok((file, len)) => {
                    inner.file = Some(file);
                    inner.len = len;
                }
                Err(_) => return,
            }
        }
        if let Some(file) = inner.file.as_mut()
            && file.write_all(bytes).is_ok()
        {
            inner.len += bytes.len() as u64;
        }
    }

    /// Reads `from` (a program's stdout or stderr) on a thread of its own until it closes,
    /// appending whole lines. `None` if no thread could be started.
    pub fn pump(&self, from: impl Read + Send + 'static) -> Option<JoinHandle<()>> {
        let log = self.clone();
        std::thread::Builder::new()
            .name("kiln-log".into())
            .spawn(move || log.copy_lines(from))
            .ok()
    }

    fn copy_lines(&self, mut from: impl Read) {
        let mut buf = [0u8; 8192];
        let mut pending: Vec<u8> = Vec::new();
        loop {
            match from.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    pending.extend_from_slice(&buf[..n]);
                    if let Some(end) = pending.iter().rposition(|&b| b == b'\n') {
                        self.append(&plain(&pending[..=end]));
                        pending.drain(..=end);
                    }
                    if pending.len() >= MAX_PENDING {
                        // Not through the middle of what is for a terminal.
                        let last = pending.iter().rposition(|&b| b == ESC);
                        let near = |at: &usize| *at > 0 && pending.len() - at < 256;
                        let end = last.filter(near).unwrap_or(pending.len());
                        self.append(&plain(&pending[..end]));
                        pending.drain(..end);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        if !pending.is_empty() {
            self.append(&plain(&pending));
        }
    }
}

/// `text` without what is meant for a terminal: colours, titles, cursor moves. A log is read in the
/// app, in an editor and in a terminal that none of it is to steer. Many programs write them to a
/// pipe too. Of a line drawn over and over (`\r`, a progress bar) the last is kept, as a terminal
/// shows it.
fn plain(text: &[u8]) -> Vec<u8> {
    // Set by a `\r` until something is written over the line.
    let mut again = false;
    let mut out = Vec::with_capacity(text.len());
    let mut at = 0;
    while let Some(&byte) = text.get(at) {
        at += 1;
        let next = text.get(at).copied();
        match byte {
            ESC => {
                at += 1;
                // Each ends where its kind does, or at a byte that can't be in it: what follows a
                // broken one is text again.
                let rest = text.get(at..).unwrap_or_default();
                at += match next {
                    Some(b'[') => {
                        let inside = |b: &&u8| (0x20..0x40).contains(*b);
                        let long = rest.iter().take_while(inside).count();
                        long + usize::from(rest.get(long).is_some_and(|b| (0x40..0x7f).contains(b)))
                    }
                    Some(b']' | b'P' | b'X' | b'^' | b'_') => {
                        let long = rest
                            .iter()
                            .take_while(|b| !matches!(**b, 0x07 | b'\n' | ESC))
                            .count();
                        match rest.get(long..) {
                            Some([0x07, ..]) => long + 1,
                            Some([ESC, b'\\', ..]) => long + 2,
                            // One without its end is text: nothing of the line is lost.
                            _ => 0,
                        }
                    }
                    Some(0x20..=0x2f) => {
                        usize::from(rest.first().is_some_and(|b| (0x30..0x7f).contains(b)))
                    }
                    Some(0x30..=0x7e) => 0,
                    // Not the start of anything.
                    _ => {
                        at -= 1;
                        0
                    }
                };
            }
            b'\r' if next.is_some_and(|b| b != b'\n') => again = true,
            b'\n' | b'\r' => {
                again = false;
                out.push(byte);
            }
            0x00..=0x08 | 0x0b..=0x1f | 0x7f => {}
            _ => {
                if std::mem::take(&mut again) {
                    let line = out.iter().rposition(|&b| b == b'\n').map_or(0, |at| at + 1);
                    out.truncate(line);
                }
                out.push(byte);
            }
        }
    }
    out
}

/// Waits up to `bound` for `threads` (a program's pumps) to copy what is left in their
/// pipes, once the program has exited. One that is still reading (a pipe kept open by
/// something the program started) is left to finish on its own.
pub fn drain(threads: &mut Vec<JoinHandle<()>>, bound: Duration) {
    let deadline = Instant::now() + bound;
    while threads.iter().any(|t| !t.is_finished()) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    for thread in std::mem::take(threads) {
        if thread.is_finished() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap_or_default()
    }

    #[test]
    fn appends_to_what_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("queue.log");
        std::fs::write(&path, "old\n").unwrap();
        let log = RotatingLog::open(&path).unwrap();
        log.append(b"new\n");
        assert_eq!(read(&path), "old\nnew\n");
    }

    #[test]
    fn rotates_at_the_limit_keeping_two_older_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("queue.log");
        let log = RotatingLog::with_limit(&path, 10).unwrap();
        for line in ["aaaaaaaaa\n", "bbbbbbbbb\n", "ccccccccc\n", "ddddddddd\n"] {
            log.append(line.as_bytes());
        }
        assert_eq!(read(&path), "ddddddddd\n");
        assert_eq!(read(&older(&path, 1)), "ccccccccc\n");
        assert_eq!(read(&older(&path, 2)), "bbbbbbbbb\n");
        assert!(!older(&path, 3).exists());
    }

    #[test]
    fn clones_share_one_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mysql.log");
        let log = RotatingLog::open(&path).unwrap();
        let other = log.clone();
        log.append(b"one\n");
        other.append(b"two\n");
        log.append(b"three\n");
        assert_eq!(read(&path), "one\ntwo\nthree\n");
    }

    #[test]
    fn copies_whole_lines_and_a_last_partial_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vite.log");
        let log = RotatingLog::open(&path).unwrap();
        log.copy_lines(&b"ready in 120 ms\nlocal: http://localhost:5173\nno newline"[..]);
        assert_eq!(
            read(&path),
            "ready in 120 ms\nlocal: http://localhost:5173\nno newline"
        );
    }

    #[test]
    fn a_log_holds_no_colours_and_nothing_else_for_a_terminal() {
        let cases: &[(&str, &str)] = &[
            (
                "\x1b[0mGET / \x1b[32m200 \x1b[0m8.2 ms\n",
                "GET / 200 8.2 ms\n",
            ),
            ("\x1b[38;5;3m[Nest]\x1b[39m up\r\n", "[Nest] up\r\n"),
            ("\x1b]0;a title\x07ready\n", "ready\n"),
            ("\x1b]8;;http://x\x1b\\link\x1b]8;;\x1b\\\n", "link\n"),
            ("\x1b[2J\x1b[H\x1bc\x1b(Bclean\n", "clean\n"),
            ("10%\r50%\r100%\n", "100%\n"),
            ("done\r\x1b[K\r\n", "done\r\n"),
            ("one\r\r\ntwo\r\n", "one\r\ntwo\r\n"),
            // Broken ones take nothing of the lines after them.
            ("\x1b]0;no end\nnext\n", "0;no end\nnext\n"),
            ("\x1b[31\nnext\n", "\nnext\n"),
            ("\x1b(\nnext\n", "\nnext\n"),
            ("cut \x1b", "cut "),
            ("cut \x1b[", "cut "),
            ("tab\tgrün ✓\n", "tab\tgrün ✓\n"),
        ];
        for (from, to) in cases {
            let got = String::from_utf8(plain(from.as_bytes())).unwrap();
            assert_eq!(&got, to, "{from:?}");
        }
        // A very long line is written in pieces, and none of them cuts a colour in two.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("long.log");
        let colour = "x".repeat(8) + "\x1b[38;5;200m";
        let long = colour.repeat(3 * MAX_PENDING / colour.len());
        RotatingLog::open(&path)
            .unwrap()
            .copy_lines(long.as_bytes());
        assert_eq!(read(&path).trim_matches('x'), "");
        // Not UTF-8: as it came.
        assert_eq!(plain(b"gr\xfcn\n"), b"gr\xfcn\n");
    }

    #[test]
    fn rotates_a_stopped_writers_log_only_when_over_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("supervisor.log");
        assert!(!rotate_if_over(&path, 4).unwrap());
        std::fs::write(&path, "abc").unwrap();
        assert!(!rotate_if_over(&path, 4).unwrap());
        std::fs::write(&path, "abcd").unwrap();
        assert!(rotate_if_over(&path, 4).unwrap());
        assert!(!path.exists());
        assert_eq!(read(&older(&path, 1)), "abcd");
    }
}
