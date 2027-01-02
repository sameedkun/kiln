//! A `kiln` with folders of its own, whose service its own supervisor runs, for the tests that stop
//! and start it.

#![allow(dead_code)] // each test file uses some of it

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use kiln_services::{InstanceDirs, ServiceProvider};

pub struct Kiln {
    dir: tempfile::TempDir,
    /// The instance.
    pub name: String,
    bin: PathBuf,
}

impl Kiln {
    /// An instance of `version`, running, as `kiln service add` left it. `put` puts the programs into
    /// the folder it is given, and gets Kiln's own folder for downloads.
    pub fn with(kind: &str, version: &str, put: impl FnOnce(&Path, &Path)) -> Self {
        Self::with_what_is_in(None, kind, version, put)
    }

    /// The same, beginning with the data and snapshots of a stopped `other` of that kind and version.
    pub fn with_what_is_in(
        other: Option<&Self>,
        kind: &str,
        version: &str,
        put: impl FnOnce(&Path, &Path),
    ) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().join("Local").join("Kiln");
        let provider: &dyn ServiceProvider = kiln_services::provider(kind).unwrap();
        let name = format!("{kind}-{}", provider.series(version));
        let dirs = InstanceDirs::new(&local.join("services"), kind, version, &name);
        std::fs::create_dir_all(dirs.bin.parent().unwrap()).unwrap();
        put(&dirs.bin, &local.join("downloads"));
        provider.check(&dirs.bin).unwrap();
        let ports: BTreeMap<String, u16> = provider
            .ports()
            .iter()
            .map(|role| {
                let free = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
                (role.role.to_owned(), free.local_addr().unwrap().port())
            })
            .collect();
        std::fs::create_dir_all(dirs.instance()).unwrap();
        if let Some(text) = provider.config(&dirs, &ports) {
            std::fs::write(dirs.config(), text).unwrap();
            if let Some(user) = provider.user_config(&dirs)
                && user.parent() == Some(dirs.instance())
            {
                // What a user may have in it; and nothing here has to outlive the machine, so no write
                // waits for the disk: many load at once on a slow one.
                let own = "[mysqld]\nmax_connections=77\ninnodb_flush_log_at_trx_commit=0\ninnodb_doublewrite=0\n";
                std::fs::write(user, own).unwrap();
            }
        }
        match other {
            None => provider.init_data(&dirs, &ports).unwrap(),
            Some(other) => {
                for folder in ["data", "snapshots"] {
                    copy_tree(
                        &other.instance().join(folder),
                        &dirs.instance().join(folder),
                    );
                }
            }
        }
        let state = dir.path().join("Roaming").join("Kiln");
        let (mut store, _) = kiln_state::StateStore::open_dir(&state).unwrap();
        store
            .put_service(&kiln_state::ServiceRecord {
                name: name.clone(),
                kind: kind.to_owned(),
                version: version.to_owned(),
                ports,
                enabled: true,
                project: None,
                data_root: None,
            })
            .unwrap();
        drop(store);
        let kiln = Self {
            dir,
            name,
            bin: dirs.bin,
        };
        kiln.ok(&["services", "up"]);
        kiln
    }

    pub fn root(&self) -> &Path {
        self.dir.path()
    }

    /// Kiln's own folder in the sandbox.
    pub fn local(&self) -> PathBuf {
        self.root().join("Local").join("Kiln")
    }

    /// The instance's own folder.
    pub fn instance(&self) -> PathBuf {
        self.local().join("services").join(&self.name)
    }

    /// `kiln` with `args`, going on while the test does something else.
    pub fn started(&self, args: &[&str]) -> Child {
        self.command(args).stdin(Stdio::null()).spawn().unwrap()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kiln"));
        command
            .args(args)
            .env("APPDATA", self.root().join("Roaming"))
            .env("LOCALAPPDATA", self.root().join("Local"))
            // Where `uninstall --keep-data` keeps it.
            .env("USERPROFILE", self.root())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    pub fn run(&self, args: &[&str], input: &str) -> (bool, String) {
        let mut child = self.command(args).stdin(Stdio::piped()).spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        // One that asks for nothing may have ended already.
        let _ = stdin.write_all(input.as_bytes());
        drop(stdin);
        finished(child)
    }

    pub fn ok(&self, args: &[&str]) -> String {
        let (ok, text) = self.run(args, "");
        assert!(ok, "kiln {args:?}:\n{text}");
        text
    }

    pub fn port(&self) -> u16 {
        let state = self.root().join("Roaming").join("Kiln");
        let (store, _) = kiln_state::StateStore::open_dir(&state).unwrap();
        let record = store.service(&self.name).unwrap().unwrap();
        *record.ports.values().next().unwrap()
    }

    /// What a `MySQL` answers, asked with its own client: rows by line, columns by tab.
    pub fn sql(&self, port: u16, sql: &str) -> Result<String, String> {
        let mut client = Command::new(self.bin.join("bin").join("mysql.exe"))
            .args([
                "--no-defaults",
                "--host=127.0.0.1",
                "--user=root",
                "--batch",
            ])
            .args(["--skip-column-names", &format!("--port={port}")])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let _ = client.stdin.take().unwrap().write_all(sql.as_bytes());
        let out = client.wait_with_output().unwrap();
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).into_owned())
        }
    }
}

/// How it ended, and all it said.
pub fn finished(child: Child) -> (bool, String) {
    let out = child.wait_with_output().unwrap();
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text)
}

pub fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}

impl Drop for Kiln {
    fn drop(&mut self) {
        let _ = self.run(&["service", "stop", &self.name], "");
        let _ = self.run(&["shutdown"], "");
        // A junction to the programs, if it is one: itself, never what it leads to.
        let _ = std::fs::remove_dir(&self.bin);
    }
}
