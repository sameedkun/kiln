//! A change of the state's format (ADR 0114) with the real `kiln`: what reads its output never sees
//! a word of it, and a copy that can't be made is never passed over.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use kiln_state::{DB_FILE, SCHEMA_VERSION, StateStore};
use serde_json::Value;

/// What a notice, or an error about the copy, has in it.
const WORDS: [&str; 2] = ["new format", "before"];

/// A `kiln` with folders of its own, whose state is from the Kiln before this one.
struct Older(tempfile::TempDir);

struct Said {
    ok: bool,
    out: String,
    err: String,
}

impl Older {
    fn new() -> Self {
        let older = Self(tempfile::tempdir().unwrap());
        std::fs::create_dir_all(older.0.path().join("Local").join("Kiln")).unwrap();
        let mut store = StateStore::open_dir(&older.state()).unwrap().0;
        store.set_setting("tld", "test").unwrap();
        drop(store);
        rusqlite::Connection::open(older.state().join(DB_FILE))
            .unwrap()
            .execute_batch("ALTER TABLE services DROP COLUMN data_root; PRAGMA user_version = 8;")
            .unwrap();
        older
    }

    /// As `kiln` finds it from [`Older::command`]'s variables.
    fn state(&self) -> PathBuf {
        let name = if cfg!(windows) { "Kiln" } else { "kiln" };
        let mac = self.0.path().join("Library/Application Support/Kiln");
        if cfg!(target_os = "macos") {
            mac
        } else {
            self.0.path().join("Roaming").join(name)
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kiln"));
        command
            .args(args)
            .env("APPDATA", self.0.path().join("Roaming"))
            .env("LOCALAPPDATA", self.0.path().join("Local"))
            .env("XDG_STATE_HOME", self.0.path().join("Roaming"))
            .env("XDG_DATA_HOME", self.0.path().join("Local"))
            .env("HOME", self.0.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn run(&self, args: &[&str], input: &str) -> Said {
        let mut child = self.command(args).spawn().unwrap();
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        let done = child.wait_with_output().unwrap();
        Said {
            ok: done.status.success(),
            out: String::from_utf8(done.stdout).unwrap(),
            err: String::from_utf8(done.stderr).unwrap(),
        }
    }

    fn format(&self) -> i64 {
        StateStore::open_read_only(&self.state().join(DB_FILE))
            .unwrap()
            .schema_version()
            .unwrap()
    }

    fn copies(&self) -> usize {
        kiln_state::copies(&self.state()).len()
    }

    /// Nobody has been told yet, so the app will say it.
    fn is_left_for_the_app(&self) {
        let mut store = StateStore::open(&self.state().join(DB_FILE)).unwrap();
        assert!(store.take_unsaid_upgrade().unwrap().is_some());
    }

    /// Makes every copy fail.
    fn block_the_copy(&self) {
        std::fs::write(self.state().join(kiln_state::BEFORE_DIR), "in the way").unwrap();
    }
}

#[test]
fn json_is_only_json_and_the_upgrade_is_left_for_the_app() {
    let older = Older::new();
    let said = older.run(&["--json", "sites"], "");
    assert!(said.ok, "{}{}", said.out, said.err);
    for line in said.out.lines() {
        serde_json::from_str::<Value>(line).unwrap_or_else(|e| panic!("{line}: {e}"));
    }
    for word in WORDS {
        assert!(!said.out.contains(word), "{}", said.out);
    }
    assert_eq!(said.err, "");
    assert_eq!((older.format(), older.copies()), (SCHEMA_VERSION, 1));
    older.is_left_for_the_app();
}

/// What another program reads, without `--json`.
#[test]
fn output_that_goes_into_a_pipe_has_no_word_of_it() {
    let older = Older::new();
    let said = older.run(&["sites"], "");
    assert!(said.ok, "{}{}", said.out, said.err);
    for word in WORDS {
        assert!(!said.out.contains(word), "{}", said.out);
    }
    assert_eq!(older.copies(), 1);
    older.is_left_for_the_app();
}

#[test]
fn an_assistant_gets_nothing_but_its_protocol() {
    let older = Older::new();
    let asked = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"kiln_sites","arguments":{}}}"#,
    ];
    let said = older.run(&["mcp"], &(asked.join("\n") + "\n"));
    let answers: Vec<Value> = said
        .out
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|e| panic!("{line}: {e}")))
        .collect();
    assert_eq!(answers.len(), 2, "{}{}", said.out, said.err);
    assert!(answers.iter().all(|a| a["jsonrpc"] == "2.0"));
    assert_eq!(answers[1]["result"]["isError"], false, "{}", said.out);
    for word in WORDS {
        assert!(!said.out.contains(word), "{}", said.out);
    }
    assert_eq!((older.format(), older.copies()), (SCHEMA_VERSION, 1));
    older.is_left_for_the_app();
}

#[test]
fn a_copy_that_fails_stops_every_command_but_those_that_stop_kiln() {
    let older = Older::new();
    older.block_the_copy();
    for args in [
        &["sites"][..],
        &["which"],
        &["service", "list"],
        &["env", "show"],
    ] {
        let said = older.run(args, "");
        assert!(!said.ok, "{args:?}: {}", said.out);
        assert!(
            said.err.contains("nothing was changed"),
            "{args:?}: {}",
            said.err
        );
        assert_eq!(said.out, "", "{args:?}");
    }
    let said = older.run(&["--json", "sites"], "");
    let last: Value = serde_json::from_str(said.out.lines().last().unwrap()).unwrap();
    assert!(!said.ok && last["type"] == "error", "{last}");
    let why = last["message"].as_str().unwrap();
    assert!(why.contains("nothing was changed"), "{why}");

    // The doctor says it as what is wrong, and the uninstaller can stop Kiln all the same.
    let said = older.run(&["doctor"], "");
    assert!(said.out.contains("nothing was changed"), "{}", said.out);
    let said = older.run(&["shutdown"], "");
    assert!(said.ok, "{}{}", said.out, said.err);
    assert_eq!((older.format(), older.copies()), (8, 0));
}

#[test]
fn looking_at_a_state_changes_nothing() {
    let older = Older::new();
    let said = older.run(&["state", "info"], "");
    assert!(
        said.ok && said.out.contains("Schema version:  8"),
        "{}",
        said.out
    );
    assert_eq!((older.format(), older.copies()), (8, 0));
    older.run(&["sites"], "");
    let said = older.run(&["state", "info"], "");
    assert!(
        said.out.contains("Copy from before: version 8"),
        "{}",
        said.out
    );
}

/// The shims in terminals are an older Kiln's: whichever program upgrades the state replaces them.
#[test]
fn an_upgrade_brings_the_shims_up_to_date() {
    let name = |tool: &str| format!("{tool}{}", std::env::consts::EXE_SUFFIX);
    let ours = PathBuf::from(env!("CARGO_BIN_EXE_kiln")).with_file_name(name("kiln-shim"));
    if !ours.is_file() {
        eprintln!("skipped: kiln-shim isn't built (cargo build)");
        return;
    }
    for args in [&["sites"][..], &["mcp"]] {
        let older = Older::new();
        let local = older.0.path().join("Local");
        let local = if cfg!(target_os = "macos") {
            older.state()
        } else {
            local.join(if cfg!(windows) { "Kiln" } else { "kiln" })
        };
        let shims = local.join("bin").join("shims");
        std::fs::create_dir_all(&shims).unwrap();
        std::fs::write(shims.join(name("php")), "an older one").unwrap();
        older.run(args, "");
        assert_eq!(older.format(), SCHEMA_VERSION, "{args:?}");
        let now = std::fs::read(shims.join(name("php"))).unwrap();
        assert!(
            now == std::fs::read(&ours).unwrap(),
            "{args:?}: still the older one"
        );
        assert!(
            !shims.join(name("node")).exists(),
            "one that was never there"
        );
        let store = StateStore::open(&older.state().join(DB_FILE)).unwrap();
        assert!(!store.shims_due().unwrap());
    }
}
