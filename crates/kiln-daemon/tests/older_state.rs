//! The real `kilnd` on a state in an older Kiln's format (ADR 0114): it keeps a copy, and the app says it
//! once. If the copy fails, the app says that.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use kiln_daemon::client::Client;
use kiln_state::{DB_FILE, SCHEMA_VERSION, StateStore};

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn state(root: &Path) -> PathBuf {
    if cfg!(windows) {
        root.join("Roaming").join("Kiln")
    } else if cfg!(target_os = "macos") {
        root.join("Library/Application Support/Kiln")
    } else {
        root.join("Roaming/kiln")
    }
}

fn older(root: &Path) {
    drop(StateStore::open_dir(&state(root)).unwrap());
    rusqlite::Connection::open(state(root).join(DB_FILE))
        .unwrap()
        .execute_batch("ALTER TABLE services DROP COLUMN data_root; PRAGMA user_version = 8;")
        .unwrap();
}

fn start(root: &Path) -> Running {
    let child = Command::new(env!("CARGO_BIN_EXE_kilnd"))
        .env("APPDATA", root.join("Roaming"))
        .env("LOCALAPPDATA", root.join("Local"))
        .env("XDG_STATE_HOME", root.join("Roaming"))
        .env("XDG_DATA_HOME", root.join("Local"))
        .env("XDG_RUNTIME_DIR", root)
        .env("HOME", root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    Running(child)
}

/// The notifications the app lists, about the state.
fn told(root: &Path) -> Vec<String> {
    std::fs::read(state(root).join("notifications.json"))
        .ok()
        .and_then(|text| serde_json::from_slice::<Vec<serde_json::Value>>(&text).ok())
        .unwrap_or_default()
        .iter()
        .filter(|n| n["kind"] == "state")
        .map(|n| n["body"].as_str().unwrap().to_owned())
        .collect()
}

/// The app, open: kilnd says things only while somebody listens.
fn listen(root: &Path) -> Client {
    let socket = if cfg!(windows) {
        root.join("Local").join("Kiln")
    } else if cfg!(target_os = "macos") {
        state(root)
    } else {
        root.join("Local/kiln")
    }
    .join("kilnd.sock");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Ok(mut client) = Client::connect(&socket) {
            client.subscribe().unwrap();
            return client;
        }
        assert!(Instant::now() < deadline, "kilnd never answered");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn until_told(root: &Path) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let said = told(root);
        if !said.is_empty() {
            return said;
        }
        assert!(Instant::now() < deadline, "nothing was said");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn kilnd_keeps_a_copy_and_the_app_says_it_once() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    older(root);
    let first = start(root);
    // Nobody is there yet: it is upgraded, and waits to be said.
    let deadline = Instant::now() + Duration::from_secs(30);
    while kiln_state::copies(&state(root)).is_empty() {
        assert!(Instant::now() < deadline, "no copy");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(told(root), Vec::<String>::new());
    let mut app = listen(root);
    let said = until_told(root);
    let event = app.next_event(Duration::from_secs(10)).unwrap();
    assert_eq!(
        (event.method.as_str(), &event.params["kind"]),
        ("notification", &"state".into())
    );
    let copies = kiln_state::copies(&state(root));
    assert_eq!((copies.len(), copies[0].format), (1, 8));
    assert!(
        said[0].contains(copies[0].path.to_str().unwrap()),
        "{said:?}"
    );
    drop(first);
    let store = StateStore::open_read_only(&state(root).join(DB_FILE)).unwrap();
    assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);

    // Started again, and looking every few seconds: not a second time.
    let second = start(root);
    let _app = listen(root);
    std::thread::sleep(Duration::from_secs(6));
    drop(second);
    assert_eq!(told(root).len(), 1);
}

#[test]
fn a_copy_kilnd_cant_make_is_said_and_the_state_stays_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    older(root);
    std::fs::write(state(root).join(kiln_state::BEFORE_DIR), "in the way").unwrap();
    let running = start(root);
    let _app = listen(root);
    let said = until_told(root);
    drop(running);
    assert!(said[0].contains("nothing was changed"), "{said:?}");
    let store = StateStore::open_read_only(&state(root).join(DB_FILE)).unwrap();
    assert_eq!(store.schema_version().unwrap(), 8);
}
