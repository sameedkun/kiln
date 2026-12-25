//! A throwaway project in a Git repository, linked as `shop` by a `kiln` with folders of its
//! own.

#![allow(dead_code)] // each test file uses some of it

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub struct Project {
    dir: tempfile::TempDir,
    root: PathBuf,
}

impl Project {
    /// With `env` as its `.env`, which Git ignores, as Laravel's does.
    pub fn new(env: &str) -> Self {
        let project = Self::sandbox();
        project.fill(env, ".env\n*.sqlite\npublic/storage\n");
        project
    }

    /// With its `.env` committed.
    pub fn committing_env(env: &str) -> Self {
        let project = Self::sandbox();
        project.fill(env, "*.sqlite\n");
        project
    }

    /// With an `.env` Git neither has nor ignores.
    pub fn seeing_env(env: &str) -> Self {
        let project = Self::sandbox();
        project.fill("", "*.sqlite\n");
        project.git(&["rm", "-q", "--cached", ".env"]);
        project.git(&["commit", "-q", "-m", "no .env"]);
        std::fs::write(project.folder().join(".env"), env).unwrap();
        project
    }

    fn sandbox() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        Self { dir, root }
    }

    /// In a sandbox that is there already, such as a test server's.
    pub fn within(root: &Path, env: &str) -> Self {
        let project = Self {
            dir: tempfile::tempdir().unwrap(),
            root: root.to_path_buf(),
        };
        project.fill(env, ".env\n*.sqlite\n");
        project
    }

    fn fill(&self, env: &str, ignore: &str) {
        let folder = self.folder();
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("index.php"), "<?php echo 'shop';").unwrap();
        std::fs::write(folder.join(".gitignore"), ignore).unwrap();
        std::fs::write(folder.join(".env"), env).unwrap();
        self.git(&["init", "-q", "-b", "main"]);
        for (key, value) in [
            ("user.email", "ci@kiln.invalid"),
            ("user.name", "Kiln CI"),
            ("core.autocrlf", "false"),
        ] {
            self.git(&["config", key, value]);
        }
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", "first"]);
        // The usual ports, also where another program has them: the addresses are compared.
        let (mut store, _) =
            kiln_state::StateStore::open_dir(&self.root.join("Roaming").join("Kiln")).unwrap();
        for (key, port) in [("web.http_port", "80"), ("web.https_port", "443")] {
            store.set_setting(key, port).unwrap();
        }
        drop(store);
        self.kiln_ok(&["link", "shop", "--path", folder.to_str().unwrap()]);
    }

    pub fn folder(&self) -> PathBuf {
        self.dir.path().join("code").join("shop")
    }

    /// A folder or file beside the project.
    pub fn beside(&self, name: &str) -> PathBuf {
        self.folder().with_file_name(name)
    }

    pub fn local(&self) -> PathBuf {
        self.root.join("Local").join("Kiln")
    }

    pub fn env(&self) -> String {
        std::fs::read_to_string(self.folder().join(".env")).unwrap()
    }

    pub fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .current_dir(self.folder())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kiln"));
        command
            .args(args)
            .env("APPDATA", self.root.join("Roaming"))
            .env("LOCALAPPDATA", self.root.join("Local"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    pub fn kiln(&self, args: &[&str]) -> (bool, String) {
        let output = self.command(args).output().unwrap();
        let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        (output.status.success(), text)
    }

    pub fn kiln_ok(&self, args: &[&str]) -> String {
        let (ok, out) = self.kiln(args);
        assert!(ok, "kiln {args:?}:\n{out}");
        out
    }
}

/// A path as Kiln writes it into a `.env`: in full, where the temporary folder's own name may be
/// a short one (`RUNNER~1`), and with `/`.
pub fn in_env(path: &Path) -> String {
    std::fs::canonicalize(path)
        .unwrap()
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('\\', "/")
}

/// A junction, as `php artisan storage:link` makes on Windows.
pub fn junction(link: &Path, to: &Path) {
    let made = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(to)
        .output()
        .unwrap();
    assert!(made.status.success());
}
