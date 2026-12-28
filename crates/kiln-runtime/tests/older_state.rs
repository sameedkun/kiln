//! The real `kiln-shim` as `php`, `composer` and `node` while the state is still in an older Kiln's
//! format (ADR 0114): it never changes it, says so where no script reads it, and runs nothing.

use std::path::{Path, PathBuf};
use std::process::Command;

use kiln_state::{DB_FILE, StateStore};

fn copy_as(shims: &Path, tool: &str) -> PathBuf {
    let to = shims.join(format!("{tool}{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(env!("CARGO_BIN_EXE_kiln-shim"), &to).unwrap();
    to
}

#[test]
fn a_shim_leaves_an_older_state_alone_and_says_so_on_standard_error() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (state, local) = if cfg!(windows) {
        (root.join("Roaming/Kiln"), root.join("Local/Kiln"))
    } else if cfg!(target_os = "macos") {
        let both = root.join("Library/Application Support/Kiln");
        (both.clone(), both)
    } else {
        (root.join("Roaming/kiln"), root.join("Local/kiln"))
    };
    drop(StateStore::open_dir(&state).unwrap());
    let db = state.join(DB_FILE);
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch("ALTER TABLE services DROP COLUMN data_root; PRAGMA user_version = 8;")
        .unwrap();
    // A Node of Kiln's: what is asked of the state is which one is the default.
    let node = local.join("node").join("24.1.0");
    let bin = if cfg!(windows) {
        node.clone()
    } else {
        node.join("bin")
    };
    std::fs::create_dir_all(&bin).unwrap();
    let info = r#"{"version":"24.1.0","lts":null}"#;
    std::fs::write(node.join("kiln-node.json"), info).unwrap();
    std::fs::write(
        bin.join(format!("node{}", std::env::consts::EXE_SUFFIX)),
        "not a program",
    )
    .unwrap();
    let shims = root.join("shims");
    std::fs::create_dir_all(&shims).unwrap();

    for tool in ["php", "composer", "node"] {
        let out = Command::new(copy_as(&shims, tool))
            .arg("--version")
            .current_dir(root)
            .env("APPDATA", root.join("Roaming"))
            .env("LOCALAPPDATA", root.join("Local"))
            .env("XDG_STATE_HOME", root.join("Roaming"))
            .env("XDG_DATA_HOME", root.join("Local"))
            .env("HOME", root)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{tool}: {said}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "", "{tool}");
        assert!(said.contains("older Kiln's format"), "{tool}: {said}");
    }
    let store = StateStore::open_read_only(&db).unwrap();
    assert_eq!(store.schema_version().unwrap(), 8);
    assert_eq!(kiln_state::copies(&state), []);
}
