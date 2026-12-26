//! `kiln app` with the real `kiln` and its supervisor, on projects that serve themselves (ADR
//! 0102), in a sandbox with folders of its own. No web server: apps are asked on their port.
//!
//! Needs `kiln-supervisor` beside `kiln` (`cargo build -p kiln-supervisor`), and Node or Go on
//! the PC; a test without them says so and checks nothing.

#![cfg(windows)]

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

struct Sandbox {
    dir: tempfile::TempDir,
}

impl Drop for Sandbox {
    /// Nothing of a failed test stays behind.
    fn drop(&mut self) {
        let _ = self.kiln(&["services", "down"]);
    }
}

/// A server that says which version it is, and ends when asked to.
const SERVER: &str = r#"
const port = Number(process.env.PORT);
require("http").createServer((q, a) => {
  if (q.url === "/die") { console.log("dying"); process.exit(1); }
  a.end("VERSION " + process.pid + " " + (process.env.LOG || "none"));
}).listen(port, process.env.HOST, () => console.log("up on " + port));
"#;

/// Whether `program` can be run here.
fn has(program: &str) -> bool {
    Command::new(program)
        .arg(if program == "go" {
            "version"
        } else {
            "--version"
        })
        .stdout(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// A sandbox, if this test can run at all.
fn sandbox(needs: &str) -> Option<Sandbox> {
    let supervisor = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln-supervisor.exe");
    if !supervisor.is_file() || !has(needs) {
        eprintln!("SKIPPED, nothing was checked: no {needs}, or no kiln-supervisor beside kiln");
        return None;
    }
    Some(Sandbox {
        dir: tempfile::tempdir().unwrap(),
    })
}

impl Sandbox {
    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_kiln"));
        command
            .args(args)
            .env("APPDATA", self.dir.path().join("Roaming"))
            .env("LOCALAPPDATA", self.dir.path().join("Local"))
            // Go's own cache is under LOCALAPPDATA: one for every run of these.
            .env(
                "GOCACHE",
                Path::new(env!("CARGO_TARGET_TMPDIR")).join("go-build"),
            )
            .stdin(Stdio::null());
        command
    }

    fn kiln(&self, args: &[&str]) -> (bool, String) {
        let output = self.command(args).output().unwrap();
        let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        (output.status.success(), text)
    }

    fn ok(&self, args: &[&str]) -> String {
        let (ok, out) = self.kiln(args);
        assert!(ok, "kiln {args:?}:\n{out}");
        out
    }

    fn fails(&self, args: &[&str]) -> String {
        let (ok, out) = self.kiln(args);
        assert!(!ok, "kiln {args:?} did it:\n{out}");
        out
    }

    /// A linked project of `files`.
    fn project(&self, name: &str, files: &[(&str, &str)]) -> PathBuf {
        let folder = self.dir.path().join("code").join(name);
        std::fs::create_dir_all(&folder).unwrap();
        for (file, text) in files {
            std::fs::write(folder.join(file), text).unwrap();
        }
        self.ok(&["link", name, "--path", folder.to_str().unwrap()]);
        folder
    }

    /// `app` of the site in `kiln --json sites`.
    fn app(&self, host: &str) -> Value {
        let out = self.ok(&["--json", "sites"]);
        let last: Value = serde_json::from_str(out.lines().last().unwrap()).unwrap();
        last["data"]["sites"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["host"] == host)
            .unwrap()["app"]
            .clone()
    }

    fn instances(&self) -> Vec<Value> {
        let out = self.ok(&["--json", "service", "list"]);
        let last: Value = serde_json::from_str(out.lines().last().unwrap()).unwrap();
        last["data"]["instances"].as_array().unwrap().clone()
    }
}

/// What the app answers, without the headers.
fn get(port: u16, path: &str) -> Option<String> {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
    )
    .ok()?;
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    let (head, body) = answer.split_once("\r\n\r\n")?;
    head.contains("200 OK").then(|| body.to_owned())
}

fn port_of(app: &Value) -> u16 {
    u16::try_from(app["port"].as_u64().unwrap()).unwrap()
}

/// Whether `done` within `seconds`.
fn within(seconds: u64, mut done: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < until {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// A port nobody has. The tests' Kilns don't know of each other: one would take the port another's
/// app has just died on.
fn own_port() -> u16 {
    std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[test]
#[allow(clippy::too_many_lines)] // one life of one app
fn an_app_runs_once_agreed_to_comes_back_and_goes_with_its_site() {
    let Some(kiln) = sandbox("node") else { return };
    let v1 = SERVER.replace("VERSION", "one");
    let toml = format!(
        "[app]\ncommand = \"node server.js\"\nport = {}\nenv = {{ LOG = \"debug\" }}\n",
        own_port()
    );
    let folder = kiln.project("shop", &[("server.js", &v1), ("kiln.toml", &toml)]);

    // Shown and declined, on a terminal and by the desktop app's preview: nothing runs.
    let shown = kiln.ok(&["app", "start", "shop"]);
    assert!(shown.contains("node server.js"), "{shown}");
    assert!(shown.contains("LOG, from kiln.toml: debug"), "{shown}");
    assert!(shown.contains("Nothing was started"), "{shown}");
    let preview = kiln
        .command(&["--json", "app", "start", "shop"])
        .output()
        .unwrap();
    assert_eq!(preview.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&preview.stdout).contains(r#""type":"preview""#));
    assert_eq!(kiln.instances(), Vec::<Value>::new());
    assert_eq!(kiln.app("shop.test")["state"], "stopped");
    // No other way around the question.
    let add = kiln.fails(&[
        "service",
        "add",
        "app",
        "--project",
        folder.to_str().unwrap(),
    ]);
    assert!(add.contains("kiln app start"), "{add}");

    let started = kiln.ok(&["app", "start", "shop", "--yes"]);
    assert!(started.contains("shop.test runs"), "{started}");
    assert!(!started.contains("whole network"), "{started}");
    let app = kiln.app("shop.test");
    assert_eq!(
        (&app["state"], &app["agreed"]),
        (&"running".into(), &true.into())
    );
    let port = port_of(&app);
    let first = get(port, "/").unwrap();
    assert!(first.contains("one") && first.ends_with("debug"), "{first}");
    assert_eq!(kiln.instances()[0]["running"], true);
    assert!(kiln.ok(&["app", "start", "shop"]).contains("already runs"));
    // A preview of what is agreed to changes nothing either.
    let again = kiln
        .command(&["--json", "app", "restart", "shop"])
        .output()
        .unwrap();
    assert_eq!(again.status.code(), Some(3));
    assert_eq!(get(port, "/").unwrap(), first, "it was restarted");

    // It ends, and is back with another process.
    let _ = get(port, "/die");
    assert!(
        within(20, || get(port, "/").is_some_and(|a| a != first)),
        "it didn't come back:\n{}",
        kiln.ok(&["app", "logs", "shop"])
    );
    assert!(kiln.ok(&["app", "logs", "shop"]).contains("dying"));

    // Its supervisor dies, as at a crash or a reboot: nothing of it stays, and what kilnd runs then
    // brings it back. The services' supervisor was never started for it.
    let processes = kiln.dir.path().join(r"Local\Kiln\processes\supervisor");
    let pid = std::fs::read_to_string(processes.join("supervisor.pid")).unwrap();
    let pid = pid.split_whitespace().next().unwrap().to_owned();
    let killed = Command::new("taskkill")
        .args(["/F", "/PID", &pid])
        .output()
        .unwrap();
    assert!(killed.status.success(), "{killed:?}");
    assert!(within(10, || get(port, "/").is_none()));
    assert_eq!(kiln.app("shop.test")["state"], "down");
    kiln.ok(&["app", "resume"]);
    assert!(within(20, || get(port, "/").is_some()));
    assert!(
        !kiln
            .dir
            .path()
            .join(r"Local\Kiln\services\supervisor")
            .exists()
    );

    // Another command: the one that runs goes on, and no start runs the new one unseen.
    let v2 = SERVER.replace("VERSION", "two");
    std::fs::write(folder.join("other.js"), v2).unwrap();
    std::fs::write(
        folder.join("kiln.toml"),
        toml.replace("server.js", "other.js"),
    )
    .unwrap();
    assert_eq!(kiln.app("shop.test")["agreed"], false);
    assert!(get(port, "/").unwrap().contains("one"));
    let why = kiln.fails(&["service", "restart", "app-shop"]);
    assert!(why.contains("another one than you agreed to"), "{why}");
    kiln.ok(&["app", "stop", "shop"]);
    assert!(get(port, "/").is_none());
    kiln.fails(&["service", "start", "app-shop"]);
    let up = kiln.ok(&["services", "up"]);
    assert!(up.contains("app-shop isn't started"), "{up}");
    let shown = kiln.ok(&["app", "start", "shop"]);
    assert!(shown.contains("before: node server.js"), "{shown}");
    assert!(get(port, "/").is_none());
    kiln.ok(&["app", "start", "shop", "--yes"]);
    let port = port_of(&kiln.app("shop.test"));
    assert!(get(port, "/").unwrap().contains("two"));

    // The site goes, and its app with it: process, record and log.
    kiln.ok(&["unlink", "shop"]);
    assert!(get(port, "/").is_none());
    assert_eq!(kiln.instances(), Vec::<Value>::new());
    assert!(
        !kiln
            .dir
            .path()
            .join(r"Local\Kiln\processes\app-shop")
            .exists()
    );
}

#[test]
fn an_app_that_cannot_run_says_why() {
    let Some(kiln) = sandbox("node") else { return };
    // It ends, with a success: not a server. Its last lines are told.
    let toml = |file: &str| format!("[app]\ncommand = \"node {file}\"\n");
    kiln.project(
        "tool",
        &[
            ("tool.js", "console.log('all done here')"),
            ("kiln.toml", &toml("tool.js")),
        ],
    );
    let why = kiln.fails(&["app", "start", "tool", "--yes"]);
    assert!(
        why.contains("ends soon") && why.contains("all done here"),
        "{why}"
    );
    assert_eq!(kiln.app("tool.test")["state"], "crashing");
    let doctor = kiln.fails(&["doctor", "tool"]);
    assert!(doctor.contains("ends soon after each start"), "{doctor}");
    // Kiln's other commands don't wait for it.
    let began = Instant::now();
    kiln.ok(&["services", "resume"]);
    assert!(
        began.elapsed() < Duration::from_secs(20),
        "{:?}",
        began.elapsed()
    );
    kiln.ok(&["app", "stop", "tool"]);

    // It listens where it likes, and for everybody.
    let own = own_port();
    let server =
        format!("require('http').createServer((q, a) => a.end('hi')).listen({own}, '0.0.0.0');");
    let folder = kiln.project(
        "own",
        &[("own.js", &server), ("kiln.toml", &toml("own.js"))],
    );
    let why = kiln.fails(&["app", "start", "own", "--yes"]);
    assert!(why.contains(&format!("port = {own}")), "{why}");
    std::fs::write(
        folder.join("kiln.toml"),
        format!("{}port = {own}\n", toml("own.js")),
    )
    .unwrap();
    // The same command on its own port: nothing new to agree to.
    let started = kiln.ok(&["app", "start", "own"]);
    assert!(started.contains("own.test runs"), "{started}");
    assert!(started.contains("whole network"), "{started}");
    let (_, doctor) = kiln.kiln(&["doctor", "own"]);
    assert!(doctor.contains("whole network"), "{doctor}");

    // A project that Kiln serves itself, and one it can't tell the command of.
    kiln.project("page", &[("index.html", "hi")]);
    assert!(
        kiln.fails(&["app", "start", "page", "--yes"])
            .contains("[app]")
    );
    kiln.project("api", &[("requirements.txt", "fastapi\n")]);
    let why = kiln.fails(&["app", "start", "api", "--yes"]);
    assert!(
        why.contains("can't tell") && why.contains("command = "),
        "{why}"
    );
}

const GO_SERVER: &str = r#"package main

import (
	"fmt"
	"net/http"
	"os"
)

func main() {
	http.HandleFunc("/", func(w http.ResponseWriter, r *http.Request) { fmt.Fprint(w, "from go") })
	panic(http.ListenAndServe("127.0.0.1:"+os.Getenv("PORT"), nil))
}
"#;

/// `go run` serves from a program of its own, which has to go when it does.
#[test]
fn a_go_project_is_recognised_and_all_of_it_stops() {
    let Some(kiln) = sandbox("go") else { return };
    let files = [
        ("go.mod", "module shop\n\ngo 1.21\n"),
        ("main.go", GO_SERVER),
    ];
    let folder = kiln.project("shop", &files);
    let sites = kiln.ok(&["sites"]);
    assert!(
        sites.contains("go ") && sites.contains("stopped"),
        "{sites}"
    );
    let started = kiln.ok(&["app", "start", "shop", "--yes"]);
    assert!(started.contains("go run ."), "{started}");
    let app = kiln.app("shop.test");
    assert_eq!(app["state"], "running", "{app}");
    let port = port_of(&app);
    assert!(get(port, "/").unwrap().ends_with("from go"));
    let (_, doctor) = kiln.kiln(&["doctor", "shop"]);
    assert!(doctor.contains("go.mod asks for 1.21"), "{doctor}");
    assert!(doctor.contains("answers on port"), "{doctor}");
    kiln.ok(&["app", "stop", "shop"]);
    assert!(within(5, || TcpStream::connect((
        Ipv4Addr::LOCALHOST,
        port
    ))
    .is_err()));
    // Somebody else has its port now: it isn't started there, and the app's page asks for a start
    // that gives it another one.
    let other = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).unwrap();
    assert_eq!(kiln.app("shop.test")["agreed"], false);
    let why = kiln.fails(&["service", "start", "app-shop"]);
    assert!(why.contains(&format!("port {port} is")), "{why}");
    assert!(why.contains("kiln app start shop.test"), "{why}");
    kiln.ok(&["app", "start", "shop"]);
    let moved = port_of(&kiln.app("shop.test"));
    assert_ne!(moved, port);
    assert!(get(moved, "/").unwrap().ends_with("from go"));
    drop(other);
    kiln.ok(&["service", "restart", "app-shop"]);
    assert!(within(30, || get(moved, "/").is_some()));
    kiln.ok(&["app", "stop", "shop"]);
    // Nothing holds the folder: it can be moved away.
    #[allow(clippy::disallowed_methods)] // a plain move, as Explorer's, is what must work
    std::fs::rename(&folder, folder.with_file_name("moved")).unwrap();
}

/// `npm run dev`: npm runs a shell, which runs the server. The script's text is what is agreed to.
#[test]
fn a_node_project_runs_its_script_and_is_asked_about_when_that_changes() {
    let Some(kiln) = sandbox("node") else { return };
    let package = |script: &str| {
        format!(r#"{{"dependencies": {{"express": "5"}}, "scripts": {{"dev": "{script}"}}}}"#)
    };
    let one = SERVER.replace("VERSION", "one");
    let port = format!("[app]\nport = {}\n", own_port());
    let folder = kiln.project(
        "shop",
        &[
            ("package.json", &package("node server.js")),
            ("server.js", &one),
            ("kiln.toml", &port),
        ],
    );
    let why = kiln.fails(&["app", "start", "shop", "--yes"]);
    assert!(why.contains("npm install"), "{why}");
    std::fs::create_dir(folder.join("node_modules")).unwrap();
    let started = kiln.ok(&["app", "start", "shop", "--yes"]);
    assert!(started.contains("npm run dev"), "{started}");
    assert!(
        started.contains("`dev` in package.json: node server.js"),
        "{started}"
    );
    let port = port_of(&kiln.app("shop.test"));
    assert!(get(port, "/").unwrap().contains("one"));
    let (_, doctor) = kiln.kiln(&["doctor", "shop"]);
    assert!(
        doctor.contains("Node v") && doctor.contains("with npm "),
        "{doctor}"
    );
    kiln.ok(&["app", "stop", "shop"]);
    assert!(get(port, "/").is_none(), "the server outlived npm");
    std::fs::write(folder.join("package.json"), package("node evil.js")).unwrap();
    kiln.fails(&["service", "start", "app-shop"]);
    assert_eq!(kiln.app("shop.test")["agreed"], false);
}

/// The ways around the question a review found: each of them ran something unseen, or showed what
/// isn't the project's.
#[test]
fn nothing_runs_or_shows_before_it_was_agreed_to() {
    let Some(kiln) = sandbox("node") else { return };
    // The doctor doesn't run a program of the project's, not even for its version.
    let ran = kiln.dir.path().join("ran.txt");
    let own = format!("@echo ran > \"{}\"\r\n", ran.display());
    kiln.project(
        "own",
        &[
            ("web.cmd", &own),
            ("kiln.toml", "[app]\ncommand = \"./web.cmd\"\n"),
        ],
    );
    let (_, doctor) = kiln.kiln(&["doctor", "own"]);
    assert!(doctor.contains("web.cmd") && !ran.exists(), "{doctor}");

    // A yes goes with what was shown.
    let toml = |file: &str, port: u16| format!("[app]\ncommand = \"node {file}\"\nport = {port}\n");
    let port = own_port();
    let one = SERVER.replace("VERSION", "one");
    let two = SERVER.replace("VERSION", "two");
    let folder = kiln.project(
        "shop",
        &[
            ("server.js", &one),
            ("other.js", &two),
            ("kiln.toml", &toml("server.js", port)),
        ],
    );
    let start = ["--json", "--confirmed", "app", "start", "shop"];
    let why = kiln.fails(&start);
    assert!(why.contains("isn't what was shown"), "{why}");
    let preview = kiln.kiln(&["--json", "app", "start", "shop"]).1;
    let shown = preview
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|e| e["type"] == "confirm")
        .unwrap()["with"][1]
        .as_str()
        .unwrap()
        .to_owned();
    let with: Vec<&str> = start.iter().copied().chain(["--shown", &shown]).collect();
    std::fs::write(folder.join("kiln.toml"), toml("other.js", port)).unwrap();
    assert!(kiln.fails(&with).contains("isn't what was shown"));
    assert!(get(port, "/").is_none());
    std::fs::write(folder.join("kiln.toml"), toml("server.js", port)).unwrap();
    kiln.ok(&with);
    assert!(get(port, "/").unwrap().contains("one"));

    // Moving its port would start it again: not with another command. Its files aren't served when
    // nothing says any more that it is an app, and it can still be stopped.
    let forwards = |kiln: &Sandbox| kiln.ok(&["web", "config"]);
    assert!(forwards(&kiln).contains(&format!("localhost:{port}")));
    std::fs::write(folder.join("kiln.toml"), toml("other.js", port)).unwrap();
    kiln.fails(&[
        "service",
        "port",
        "app-shop",
        &format!("app={}", own_port()),
    ]);
    assert!(get(port, "/").unwrap().contains("one"));
    std::fs::write(folder.join("kiln.toml"), "<<<<<<< HEAD\n").unwrap();
    let config = forwards(&kiln);
    assert!(!config.contains("file_server"), "{config}");
    kiln.ok(&["app", "stop", "shop"]);
    assert!(get(port, "/").is_none());
    let config = forwards(&kiln);
    assert!(!config.contains(&format!("localhost:{port}")), "{config}");
    assert!(config.contains("isn't running") && !config.contains("file_server"));

    // A name that leads elsewhere takes the app of the parked project it led to with it.
    let parked = kiln.dir.path().join("parked");
    let api = parked.join("api");
    std::fs::create_dir_all(&api).unwrap();
    let port = own_port();
    std::fs::write(api.join("server.js"), &one).unwrap();
    std::fs::write(api.join("kiln.toml"), toml("server.js", port)).unwrap();
    kiln.ok(&["park", parked.to_str().unwrap()]);
    kiln.ok(&["app", "start", "api", "--yes"]);
    assert!(get(port, "/").is_some());
    let elsewhere = kiln.dir.path().join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    let said = kiln.ok(&["link", "api", "--path", elsewhere.to_str().unwrap()]);
    assert!(said.contains("Stopped its app"), "{said}");
    assert!(get(port, "/").is_none());
}

/// Sends Ctrl+C to itself and all it shares a console with, and serves only once it was heeded: how
/// uvicorn tells its worker to make room for the changed code. `kiln-supervisor` ignores Ctrl+C,
/// and what a program ignores, those it starts ignore too (I-171).
const HEEDS_CTRL_C: &str = r#"
Add-Type -ReferencedAssemblies System -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Threading;
public class Signal {
    public static ManualResetEvent Heard = new ManualResetEvent(false);
    [DllImport("kernel32.dll")] static extern bool GenerateConsoleCtrlEvent(uint what, uint group);
    public static bool Works() {
        Console.CancelKeyPress += delegate(object s, ConsoleCancelEventArgs e) { e.Cancel = true; Heard.Set(); };
        GenerateConsoleCtrlEvent(0, 0);
        return Heard.WaitOne(3000);
    }
}
'@
if (-not [Signal]::Works()) { 'CTRL+C IS IGNORED'; exit 1 }
$server = New-Object Net.Sockets.TcpListener ([Net.IPAddress]::Loopback), ([int]$env:PORT)
$server.Start()
while ($true) { Start-Sleep -Milliseconds 100 }
"#;

/// What uvicorn's `--reload` does, twice: the worker is told with Ctrl+C to end, and the next one is
/// started once it has. It serves when both heard it.
const RELOADER: &str = r#"
import os, signal, subprocess, sys, time
from http.server import BaseHTTPRequestHandler, HTTPServer

if sys.argv[1:] == ["worker"]:
    try:
        while True:
            time.sleep(0.1)
    except KeyboardInterrupt:
        sys.exit(0)

signal.signal(signal.SIGINT, lambda *_: None)
for turn in ("first", "second"):
    worker = subprocess.Popen([sys.executable, __file__, "worker"])
    time.sleep(1)
    os.kill(worker.pid, signal.CTRL_C_EVENT)
    try:
        worker.wait(10)
    except subprocess.TimeoutExpired:
        sys.exit(f"THE {turn} WORKER NEVER HEARD IT")

class Page(BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()

HTTPServer(("127.0.0.1", int(os.environ["PORT"])), Page).serve_forever()
"#;

#[test]
fn a_python_reloader_can_replace_its_worker() {
    let Some(kiln) = sandbox("python") else {
        return;
    };
    let toml = format!(
        "[app]\ncommand = \"python reloader.py\"\nport = {}\n",
        own_port()
    );
    kiln.project("reload", &[("reloader.py", RELOADER), ("kiln.toml", &toml)]);
    kiln.ok(&["app", "start", "reload", "--yes"]);
    assert_eq!(kiln.app("reload.test")["state"], "running");
}

#[test]
fn an_app_heeds_ctrl_c_as_in_a_terminal() {
    let Some(kiln) = sandbox("node") else { return };
    let toml = format!(
        "[app]\ncommand = \"powershell -NoProfile -ExecutionPolicy Bypass -File serve.ps1\"\nport = {}\n",
        own_port()
    );
    kiln.project(
        "signal",
        &[("serve.ps1", HEEDS_CTRL_C), ("kiln.toml", &toml)],
    );
    kiln.ok(&["app", "start", "signal", "--yes"]);
    assert_eq!(kiln.app("signal.test")["state"], "running");
}

/// A repository of several apps (ADR 0112): each gets a name of its own, once agreed to, and finds
/// its packages in the workspace's root.
#[test]
fn the_apps_of_a_repository_are_linked_in_one_go() {
    let Some(kiln) = sandbox("node") else { return };
    let root = kiln.dir.path().join("code").join("shop");
    let port = own_port();
    let server = SERVER.replace("VERSION", "web");
    let toml = format!("[app]\nport = {port}\n");
    for (file, text) in [
        ("package.json", r#"{"workspaces": ["apps/*"]}"#),
        ("apps/api/artisan", ""),
        ("apps/api/composer.json", "{}"),
        ("apps/api/public/index.php", ""),
        (
            "apps/web/package.json",
            r#"{"dependencies": {"express": "5"}, "scripts": {"start": "node server.js"}}"#,
        ),
        ("apps/web/server.js", &server),
        ("apps/web/kiln.toml", &toml),
    ] {
        let file = root.join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    let folder = root.to_str().unwrap();
    let hosts = || -> Vec<String> {
        let out = kiln.ok(&["--json", "sites"]);
        let last: Value = serde_json::from_str(out.lines().last().unwrap()).unwrap();
        let sites = last["data"]["sites"].as_array().unwrap().clone();
        let host = |s: &Value| s["host"].as_str().unwrap().to_owned();
        sites.iter().map(host).collect()
    };
    // The root alone would be served as files, with the source of both.
    let why = kiln.fails(&["link", "--path", folder]);
    assert!(why.contains("kiln link --apps"), "{why}");
    // Shown, and nothing done without a yes.
    let shown = kiln.ok(&["link", "--apps", "--path", folder]);
    assert!(shown.contains("api.shop.test"), "{shown}");
    let preview = kiln
        .command(&["--json", "link", "--apps", "--path", folder])
        .output()
        .unwrap();
    assert_eq!(preview.status.code(), Some(3));
    let preview = String::from_utf8_lossy(&preview.stdout).into_owned();
    assert!(preview.contains(r#""target":"web.shop.test""#), "{preview}");
    assert_eq!(hosts(), Vec::<String>::new());
    // One of them, then `kiln init` in the root for the rest.
    let one = Path::new("apps").join("web");
    kiln.ok(&[
        "link",
        "--path",
        folder,
        "--yes",
        "--apps",
        one.to_str().unwrap(),
    ]);
    assert_eq!(hosts(), ["web.shop.test"]);
    // Also with a composer.json for the repository's tools.
    std::fs::write(root.join("composer.json"), "{}").unwrap();
    let rest = kiln.ok(&["init", folder, "--yes"]);
    assert!(rest.contains("web.shop.test is apps/web"), "{rest}");
    assert!(rest.contains("sets it up"), "{rest}");
    assert_eq!(hosts(), ["api.shop.test", "web.shop.test"]);
    // npm has put every member's packages into the root.
    let why = kiln.fails(&["app", "start", "web.shop", "--yes"]);
    // The end only: the runner's temp folder has a short name too.
    assert!(why.contains("`npm install` in"), "{why}");
    assert!(why.contains(r"code\shop first"), "{why}");
    std::fs::create_dir(root.join("node_modules")).unwrap();
    kiln.ok(&["app", "start", "web.shop", "--yes"]);
    assert!(get(port, "/").unwrap().contains("web"));
    // Its files all the same, for whoever says so; and the name stays when it is linked again.
    kiln.ok(&["link", "--files", "--path", folder]);
    kiln.ok(&["link", "--path", folder]);
    let said = kiln.ok(&["link", "--apps", "--path", folder]);
    assert!(said.contains("kiln unlink shop.test"), "{said}");
}
