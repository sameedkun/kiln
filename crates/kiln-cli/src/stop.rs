//! A long command that kilnd may ask to stop ([ADR 0109]): not ended from outside, but told, so
//! that it ends at a point where nothing is half-made.
//!
//! [ADR 0109]: ../../../docs/adr/0109-stopping-a-copy.md

use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};

/// Set by kilnd where it may ask: any byte on standard input is the request. Its end isn't one, or
/// a copy would stop with kilnd.
const LISTENS: &str = "KILN_STOP_ON_STDIN";

/// Why something wasn't done, in the user's words.
pub const WHY: &str = "you stopped it";

static ASKED: AtomicBool = AtomicBool::new(false);

/// Starts listening, if kilnd said it may ask.
pub fn listen() {
    if std::env::var_os(LISTENS).is_none() {
        return;
    }
    std::thread::spawn(|| heed(std::io::stdin(), &ASKED));
}

fn heed(mut from: impl Read, asked: &AtomicBool) {
    if matches!(from.read(&mut [0]), Ok(1)) {
        asked.store(true, Ordering::SeqCst);
    }
}

#[must_use]
pub fn asked() -> bool {
    ASKED.load(Ordering::SeqCst)
}

/// For between two steps: an error once a stop was asked for.
///
/// # Errors
/// [`WHY`].
pub fn check() -> Result<(), String> {
    if asked() { Err(WHY.to_owned()) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_byte_is_a_request_and_the_end_of_input_isnt() {
        let asked = AtomicBool::new(false);
        heed(std::io::empty(), &asked);
        assert!(!asked.load(Ordering::SeqCst));
        heed(&b"\n"[..], &asked);
        assert!(asked.load(Ordering::SeqCst));
    }
}
