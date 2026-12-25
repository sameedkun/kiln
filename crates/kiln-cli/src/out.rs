//! Everything `kiln` prints goes through here ([ADR 0053] §1-2).
//!
//! In text mode it prints as the CLI always has. With the global `--json` flag, standard
//! output is JSON Lines instead: `note`, `warning`, `progress`, `preview` and `confirm`
//! events, then exactly one `result` or `error`. The desktop app and `kilnd` read that.
//!
//! [ADR 0053]: ../../../docs/adr/0053-api-v2-and-json-output.md

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, ExitCode, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use serde_json::{Value, json};

/// Exit code for "stopped at a confirmation; nothing was changed by it".
pub const NEEDS_CONFIRMATION: u8 = 3;

static JSON: AtomicBool = AtomicBool::new(false);
static CONFIRMED: AtomicBool = AtomicBool::new(false);
static DECLINED: AtomicBool = AtomicBool::new(false);
static DATA: Mutex<Option<Value>> = Mutex::new(None);

/// A line the command would have printed.
macro_rules! say {
    () => {
        $crate::out::note("")
    };
    ($($arg:tt)*) => {
        $crate::out::note(&format!($($arg)*))
    };
}

/// A line the command would have printed to standard error.
macro_rules! say_err {
    ($($arg:tt)*) => {
        $crate::out::warning(&format!($($arg)*))
    };
}

/// Turns JSON mode on, and with it `--confirmed`.
pub fn start(json: bool, confirmed: bool) {
    JSON.store(json, Ordering::SeqCst);
    CONFIRMED.store(json && confirmed, Ordering::SeqCst);
}

#[must_use]
pub fn json() -> bool {
    JSON.load(Ordering::SeqCst)
}

/// One JSON object on one line of standard output.
pub fn event(value: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{value}");
    let _ = out.flush();
}

pub fn note(text: &str) {
    if json() {
        if !text.is_empty() {
            event(&json!({"type": "note", "text": text}));
        }
    } else {
        println!("{text}");
    }
}

pub fn warning(text: &str) {
    if json() {
        event(&json!({"type": "warning", "text": text}));
    } else {
        eprintln!("{text}");
    }
}

/// What a change will do, from its operations' own preview.
pub fn preview(preview: &kiln_ops::Preview) {
    event(&json!({
        "type": "preview",
        "summary": preview.summary,
        "changes": preview.changes.iter().map(|c| json!({
            "target": c.target,
            "before": c.before,
            "after": c.after,
        })).collect::<Vec<_>>(),
    }));
}

/// The step a long change has reached after a download (unpacking, setting up, starting), so
/// the app can say it's still working. Only in JSON mode: the terminal shows the outcome.
pub fn step(text: &str) {
    if json() {
        event(&json!({"type": "step", "text": text}));
    }
}

/// One of the things a change works through, and the state it has reached: a database being
/// copied. Only in JSON mode, for the app's rows; the terminal shows how each ended.
pub fn item(item: &Value) {
    if json() {
        event(&json!({"type": "item", "item": item}));
    }
}

pub fn progress(label: &str, done: u64, total: Option<u64>) {
    event(&json!({"type": "progress", "label": label, "done": done, "total": total}));
}

/// Whether the caller has already answered yes (`--confirmed`).
#[must_use]
pub fn confirmed() -> bool {
    CONFIRMED.load(Ordering::SeqCst)
}

/// The answer to a confirmation in JSON mode: never from the terminal. Yes only with
/// `--confirmed`; otherwise the decline is recorded, and the command ends with
/// `needs_confirmation`.
pub fn confirm(question: &str) -> bool {
    ask(&json!({"type": "confirm", "question": question}))
}

/// The same, for a yes that must be to what was shown: the caller adds the words in `with` to the
/// command it runs with `--confirmed`.
pub fn confirm_with(question: &str, with: &[&str]) -> bool {
    ask(&json!({"type": "confirm", "question": question, "with": with}))
}

fn ask(question: &Value) -> bool {
    event(question);
    if CONFIRMED.load(Ordering::SeqCst) {
        true
    } else {
        DECLINED.store(true, Ordering::SeqCst);
        false
    }
}

/// Whether this run may change anything without another question: not the preview the app asks for.
#[must_use]
pub fn may_act() -> bool {
    !json() || CONFIRMED.load(Ordering::SeqCst)
}

/// The data a read command answers with, sent in its final `result`.
pub fn data(value: Value) {
    *DATA.lock().unwrap_or_else(PoisonError::into_inner) = Some(value);
}

/// The final line and the exit code.
pub fn finish(outcome: Result<(), String>) -> ExitCode {
    if !json() {
        return match outcome {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("error: {message}");
                ExitCode::FAILURE
            }
        };
    }
    let (line, code) = final_line(
        outcome,
        DECLINED.load(Ordering::SeqCst),
        DATA.lock().unwrap_or_else(PoisonError::into_inner).take(),
    );
    event(&line);
    ExitCode::from(code)
}

/// The last JSON line for an outcome, and its exit code.
fn final_line(outcome: Result<(), String>, declined: bool, data: Option<Value>) -> (Value, u8) {
    match outcome {
        Err(message) => {
            let mut line = json!({"type": "error", "message": message});
            // What was done before it failed: some databases copied, one not.
            if let Some(data) = data {
                line["data"] = data;
            }
            (line, 1)
        }
        Ok(()) if declined => {
            let mut line = json!({"type": "result", "ok": false, "needs_confirmation": true});
            // What it would do, where the preview's lines aren't enough (ADR 0099).
            if let Some(data) = data {
                line["data"] = data;
            }
            (line, NEEDS_CONFIRMATION)
        }
        Ok(()) => {
            let mut line = json!({"type": "result", "ok": true});
            if let Some(data) = data {
                line["data"] = data;
            }
            (line, 0)
        }
    }
}

/// Runs a program whose output the user should see (Composer, `php artisan`). In JSON mode
/// its lines are read and sent as notes, so nothing raw reaches the stream.
pub fn run_shown(command: &mut Command) -> std::io::Result<ExitStatus> {
    if !json() {
        return command.status();
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stderr = child
        .stderr
        .take()
        .map(|err| std::thread::spawn(move || each_line(err, &mut note)));
    if let Some(out) = child.stdout.take() {
        each_line(out, &mut note);
    }
    if let Some(thread) = stderr {
        let _ = thread.join();
    }
    child.wait()
}

/// Calls `f` with each line of `reader` until it ends, as text even when a line isn't UTF-8
/// (a Windows message in the system code page): reading never stops early, so the program
/// writing it can't block on a full pipe.
pub fn each_line(reader: impl std::io::Read, f: &mut dyn FnMut(&str)) {
    let mut reader = BufReader::new(reader);
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let text = String::from_utf8_lossy(&line);
                f(text.trim_end_matches(['\n', '\r']));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_is_read_even_one_that_isnt_utf8() {
        let bytes: &[u8] = b"first\r\ncaf\xe9 broken\nlast without end";
        let mut lines = Vec::new();
        each_line(bytes, &mut |l| lines.push(l.to_owned()));
        assert_eq!(lines, ["first", "caf\u{fffd} broken", "last without end"]);
    }

    #[test]
    fn the_final_line_says_what_happened() {
        assert_eq!(
            final_line(Err("no such site".into()), false, None),
            (json!({"type": "error", "message": "no such site"}), 1)
        );
        assert_eq!(
            final_line(Ok(()), true, None),
            (
                json!({"type": "result", "ok": false, "needs_confirmation": true}),
                NEEDS_CONFIRMATION
            )
        );
        assert_eq!(
            final_line(Ok(()), false, Some(json!({"sites": []}))),
            (
                json!({"type": "result", "ok": true, "data": {"sites": []}}),
                0
            )
        );
        assert_eq!(
            final_line(Ok(()), false, None),
            (json!({"type": "result", "ok": true}), 0)
        );
    }

    #[test]
    fn a_question_can_carry_the_plan() {
        let (line, code) = final_line(Ok(()), true, Some(json!({"databases": []})));
        assert_eq!(code, NEEDS_CONFIRMATION);
        assert_eq!(line["needs_confirmation"], true);
        assert_eq!(line["data"], json!({"databases": []}));
    }

    #[test]
    fn an_error_wins_over_a_decline() {
        assert_eq!(final_line(Err("x".into()), true, None).1, 1);
    }
}
