//! A change of the state's format (ADR 0114): made in one place, before the command itself, so that a
//! failure is never taken for "nothing there", and said to somebody once.

use std::io::IsTerminal;

use kiln_state::{StateError, StateStore};

use crate::Command;

/// What a command has to do with the state's format.
#[derive(Debug, PartialEq, Eq)]
enum Needs {
    /// It reads or changes the state: it can't go on without the new format.
    Upgrade,
    /// It says itself what is wrong with the state.
    ItsOwnWord,
    /// It works without the state, or only looks at it: an installer stops Kiln with one of them, also
    /// when the state can't be brought up to date.
    Nothing,
}

fn needs(command: &Command) -> Needs {
    match command {
        // kilnd opens the state itself.
        Command::State { .. }
        | Command::Shutdown
        | Command::Completion { .. }
        | Command::Daemon { .. } => Needs::Nothing,
        // With `kiln mcp`, what needs no state can still be read; for the rest each tool's own `kiln` says it.
        Command::Mcp { action: None } | Command::Doctor { .. } | Command::Uninstall { .. } => {
            Needs::ItsOwnWord
        }
        _ => Needs::Upgrade,
    }
}

/// Brings the state up to date if `command` needs it.
///
/// # Errors
/// It is in an older format, and couldn't be brought up to date: nothing was changed.
pub(crate) fn before(command: &Command) -> Result<(), String> {
    let needs = needs(command);
    if needs == Needs::Nothing {
        return Ok(());
    }
    let Some(db) = kiln_state::default_state_dir().map(|dir| dir.join(kiln_state::DB_FILE)) else {
        return Ok(());
    };
    if !db.is_file() {
        return Ok(());
    }
    let format = StateStore::open_read_only(&db).and_then(|store| store.schema_version());
    // Something else is wrong with it, then: the command says that when it opens it.
    let unclear = format.is_err();
    if format.is_ok_and(|format| format == 0 || format >= kiln_state::SCHEMA_VERSION) {
        return Ok(());
    }
    match StateStore::open(&db) {
        Ok(mut store) => {
            // The ones in terminals are an older Kiln's, and can't read what is there now.
            let failed = crate::apply::refresh_shims().1;
            if failed.is_empty() {
                let _ = store.shims_done();
            }
            for e in failed {
                eprintln!("warning: {e}. `kiln shims refresh` tries again.");
            }
            say(store);
            Ok(())
        }
        Err(_) if needs == Needs::ItsOwnWord => Ok(()),
        Err(e) => {
            let of_the_upgrade = matches!(
                e,
                StateError::NoCopy { .. } | StateError::NoUpgrade { .. } | StateError::Lately(_)
            );
            if unclear && !of_the_upgrade {
                Ok(())
            } else {
                Err(e.to_string())
            }
        }
    }
}

/// Never on standard output, which belongs to the command: a program may be reading it. Where nobody
/// sees it, it waits in the state, and the app says it.
fn say(mut store: StateStore) {
    if crate::out::json() || !std::io::stderr().is_terminal() {
        return;
    }
    if let Ok(Some(upgrade)) = store.take_unsaid_upgrade() {
        eprintln!("{upgrade}");
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[test]
    fn what_stops_kiln_works_without_the_state_and_what_uses_it_does_not() {
        let of = |line: &str| needs(&crate::Cli::parse_from(line.split(' ')).command);
        for line in ["kiln shutdown", "kiln state info", "kiln daemon stop"] {
            assert_eq!(of(line), Needs::Nothing, "{line}");
        }
        for line in ["kiln doctor", "kiln uninstall --yes", "kiln mcp"] {
            assert_eq!(of(line), Needs::ItsOwnWord, "{line}");
        }
        for line in [
            "kiln sites",
            "kiln which",
            "kiln mcp access",
            "kiln shims refresh",
            "kiln services resume",
        ] {
            assert_eq!(of(line), Needs::Upgrade, "{line}");
        }
    }
}
