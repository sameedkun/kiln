//! `kiln shutdown` while Kiln is being started, with the real programs in a sandbox ([ADR 0117]):
//! once it says that Kiln is stopped, nothing of it runs and nothing comes back.
//!
//! [ADR 0117]: ../../../docs/adr/0117-stopped-means-stopped.md

#![cfg(windows)]

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Sandbox(tempfile::TempDir);

impl Sandbox {
    fn new() -> Self {
        let kiln = PathBuf::from(env!("CARGO_BIN_EXE_kiln"));
        for beside in ["kilnd.exe", "kiln-supervisor.exe"] {
            assert!(
                kiln.with_file_name(beside).is_file(),
                "{beside} isn't built: `cargo build --workspace --bins` does"
            );
        }
        Self(tempfile::tempdir().unwrap())
    }

    fn state(&self) -> PathBuf {
        self.0.path().join("Roaming").join("Kiln")
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kiln"));
        command
            .args(args)
            .env("APPDATA", self.0.path().join("Roaming"))
            .env("LOCALAPPDATA", self.0.path().join("Local"))
            .env_remove("KILN_SETUP_PID")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn started(&self, args: &[&str]) -> Child {
        self.command(args).spawn().unwrap()
    }

    fn run(&self, args: &[&str]) -> (bool, String) {
        finished(self.started(args))
    }

    /// Whether a `kilnd` of this sandbox lives: it holds its lock from its first moment on.
    fn daemon_runs(&self) -> bool {
        std::fs::File::options()
            .write(true)
            .open(self.state().join("kilnd.lock"))
            .is_ok_and(|file| file.try_lock().is_err())
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = self.run(&["shutdown"]);
    }
}

fn finished(child: Child) -> (bool, String) {
    let out = child.wait_with_output().unwrap();
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text)
}

#[test]
fn a_daemon_that_has_only_just_been_started_is_stopped_too() {
    let sandbox = Sandbox::new();
    let mut stopped = 0;
    // From before it runs to after it answers.
    for wait in (0..16).map(|n| n * 20) {
        let start = sandbox.started(&["daemon", "start"]);
        std::thread::sleep(Duration::from_millis(wait));
        let (ok, text) = sandbox.run(&["shutdown"]);
        assert!(ok && text.contains("Kiln is stopped"), "{wait} ms: {text}");
        assert!(!sandbox.daemon_runs(), "{wait} ms: {text}");
        let (started, says) = finished(start);
        // Either it was there first and was stopped, or it was refused. Never both.
        assert!(
            started || says.contains("nothing is started") || says.contains("exited at once"),
            "{wait} ms: {says}"
        );
        assert!(!sandbox.daemon_runs(), "{wait} ms, after: {says}");
        stopped += usize::from(text.contains("Stopped Kiln's daemon"));
    }
    assert!(stopped > 0, "the daemon was never there: nothing was tried");
    let (ok, text) = sandbox.run(&["daemon", "start"]);
    assert!(ok, "and Kiln starts again: {text}");
}

#[test]
fn nothing_starts_until_the_setup_ends_and_a_setup_that_crashed_locks_nobody_out() {
    let sandbox = Sandbox::new();
    // A program that waits, in place of the setup.
    let mut setup = Command::new("powershell")
        .args(["-NoProfile", "-Command", "Start-Sleep 120"])
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let out = sandbox
        .command(&["shutdown"])
        .env("KILN_SETUP_PID", setup.id().to_string())
        .output()
        .unwrap();
    assert!(out.status.success());
    let (ok, text) = sandbox.run(&["daemon", "start"]);
    assert!(!ok && text.contains("setup is replacing"), "{text}");
    assert!(!sandbox.daemon_runs());
    setup.kill().unwrap();
    setup.wait().unwrap();
    // `setup` is still held open here, as Windows keeps a process for whoever asks after it.
    let (ok, text) = sandbox.run(&["daemon", "start"]);
    assert!(ok, "{text}");
}

/// Cut in half, an update of a service would leave it on a version with no way back.
#[test]
fn a_change_that_is_under_way_ends_first() {
    let sandbox = Sandbox::new();
    std::fs::create_dir_all(sandbox.state()).unwrap();
    let change = std::fs::File::create(sandbox.state().join("kiln.lock")).unwrap();
    change.lock().unwrap();
    let shutdown = sandbox.started(&["shutdown"]);
    std::thread::sleep(Duration::from_millis(1500));
    // It waits, and nothing is refused meanwhile: the change may still have to start something.
    let (ok, text) = sandbox.run(&["daemon", "start"]);
    assert!(ok, "{text}");
    drop(change);
    let (ok, text) = finished(shutdown);
    assert!(ok && text.contains("Waiting for a kiln command"), "{text}");
    assert!(!sandbox.daemon_runs(), "{text}");
}

/// It would only be refused half-way.
#[test]
fn a_change_that_waited_while_kiln_was_stopped_changes_nothing() {
    let sandbox = Sandbox::new();
    let locks = sandbox.state().join("locks");
    std::fs::create_dir_all(&locks).unwrap();
    // A shutdown has both.
    let change = std::fs::File::create(sandbox.state().join("kiln.lock")).unwrap();
    change.lock().unwrap();
    let stopping = std::fs::File::create(locks.join("stopping.lock")).unwrap();
    stopping.lock().unwrap();
    let folder = sandbox.0.path().join("sites");
    std::fs::create_dir(&folder).unwrap();
    let park = ["park", folder.to_str().unwrap()];
    let (ok, text) = sandbox.run(&park);
    assert!(!ok && text.contains("nothing was changed"), "{text}");
    drop((change, stopping));
    let (_, sites) = sandbox.run(&["--json", "sites"]);
    assert!(sites.contains("\"parked\":[]"), "{sites}");
    let (ok, text) = sandbox.run(&park);
    assert!(ok, "and again it does: {text}");
}

#[test]
fn a_shutdown_that_is_killed_blocks_nothing() {
    let sandbox = Sandbox::new();
    // Somebody is starting something, so the shutdown waits with its lock taken.
    std::fs::create_dir_all(sandbox.state().join("locks")).unwrap();
    let starting = std::fs::File::create(sandbox.state().join("locks/starting.lock")).unwrap();
    starting.lock_shared().unwrap();
    let mut shutdown = sandbox.started(&["shutdown"]);
    let until = Instant::now() + Duration::from_secs(20);
    while !sandbox
        .run(&["daemon", "start"])
        .1
        .contains("is being stopped")
    {
        assert!(Instant::now() < until, "it never began to stop");
        let _ = sandbox.run(&["daemon", "stop"]);
    }
    shutdown.kill().unwrap();
    shutdown.wait().unwrap();
    let (ok, text) = sandbox.run(&["daemon", "start"]);
    assert!(ok, "{text}");
}
