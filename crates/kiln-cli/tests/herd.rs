//! `kiln migrate sites` with the real binary, a made-up Herd folder and a Kiln with folders of its
//! own (ADR 0101). With a web server and an installed PHP it is in `tests/ci/windows-services.ps1`.

#![cfg(windows)]

mod project;

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

struct Desk {
    dir: tempfile::TempDir,
}

const SECURED: &str =
    "server {\n listen 127.0.0.1:443 ssl;\n location ~ .php {\n  fastcgi_pass $herd_sock;\n }\n}\n";

impl Desk {
    /// Projects `blog` and `shop` in a parked folder; `api.shop` a link to one of them, `far` to a
    /// folder elsewhere, `lost` to one that is gone; `shop` with HTTPS and PHP 8.1; `vite` a proxy.
    fn new() -> Self {
        let desk = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        for project in ["code/blog", "code/shop", "elsewhere/far", "gone"] {
            let folder = desk.path(project);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("index.php"), "<?php").unwrap();
        }
        std::fs::write(
            desk.path("code/shop").join(".env"),
            "APP_URL=https://shop.test\n",
        )
        .unwrap();
        let valet = desk.path("home/.config/herd/config/valet");
        std::fs::create_dir_all(valet.join("Sites")).unwrap();
        std::fs::create_dir_all(valet.join("Nginx")).unwrap();
        let config =
            serde_json::json!({"tld": "test", "paths": [valet.join("Sites"), desk.path("code")]});
        std::fs::write(valet.join("config.json"), config.to_string()).unwrap();
        let link = |name: &str, to: &str| {
            project::junction(&valet.join("Sites").join(name), &desk.path(to));
        };
        link("api.shop", "code/shop");
        link("far", "elsewhere/far");
        link("lost", "gone");
        std::fs::remove_dir_all(desk.path("gone")).unwrap();
        let file = |host: &str, text: &str| {
            std::fs::write(valet.join("Nginx").join(format!("{host}.conf")), text).unwrap();
        };
        let own = SECURED.replace("$herd_sock", "\"$herd_sock_81\"");
        file("shop.test", &own);
        file("api.shop.test", &own);
        file(
            "vite.test",
            "# valet stub: proxy.valet.conf\nserver {\n listen 127.0.0.1:80;\n location / {\n  proxy_pass http://localhost:5173;\n }\n}\n",
        );
        // The usual ports, also where another program has them.
        let (mut store, _) =
            kiln_state::StateStore::open_dir(&desk.path("Roaming").join("Kiln")).unwrap();
        for (key, port) in [("web.http_port", "80"), ("web.https_port", "443")] {
            store.set_setting(key, port).unwrap();
        }
        desk
    }

    fn path(&self, path: &str) -> PathBuf {
        path.split('/')
            .fold(self.dir.path().to_owned(), |p, name| p.join(name))
    }

    fn kiln(&self, args: &[&str]) -> (bool, String) {
        let output = Command::new(env!("CARGO_BIN_EXE_kiln"))
            .args(args)
            .env("USERPROFILE", self.path("home"))
            .env("APPDATA", self.path("Roaming"))
            .env("LOCALAPPDATA", self.path("Local"))
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        (output.status.success(), text)
    }

    fn ok(&self, args: &[&str]) -> String {
        let (ok, out) = self.kiln(args);
        assert!(ok, "kiln {args:?}:\n{out}");
        out
    }

    /// Kiln's sites and proxies: `<url> <source or target>`, sorted.
    fn sites(&self) -> Vec<String> {
        let out = self.ok(&["--json", "sites"]);
        let last: Value = serde_json::from_str(out.lines().last().unwrap()).unwrap();
        let rows = |list: &str, key: &str| -> Vec<String> {
            let all = last["data"][list].as_array().unwrap();
            all.iter()
                .map(|s| {
                    format!(
                        "{} {}",
                        s["url"].as_str().unwrap(),
                        s[key].as_str().unwrap()
                    )
                })
                .collect()
        };
        let mut all = rows("sites", "source");
        all.extend(rows("proxies", "target"));
        all.sort();
        all
    }

    /// Every file of Herd's and of the projects, with its text.
    fn theirs(&self) -> Vec<(PathBuf, Vec<u8>)> {
        fn walk(folder: &Path, all: &mut Vec<(PathBuf, Vec<u8>)>) {
            for entry in std::fs::read_dir(folder).unwrap() {
                let entry = entry.unwrap();
                let kind = entry.file_type().unwrap();
                if kind.is_dir() {
                    walk(&entry.path(), all);
                } else if kind.is_file() {
                    all.push((entry.path(), std::fs::read(entry.path()).unwrap()));
                } else {
                    all.push((entry.path(), Vec::new()));
                }
            }
        }
        let mut all = Vec::new();
        for folder in ["home", "code", "elsewhere"] {
            walk(&self.path(folder), &mut all);
        }
        all.sort();
        all
    }
}

#[test]
fn herds_sites_come_over_once_and_go_again_and_herd_is_as_it_was() {
    let desk = Desk::new();
    let before = desk.theirs();

    // The plan alone, and a question nobody answered, change nothing.
    let shown = desk.ok(&["migrate", "sites", "--plan"]);
    for part in [
        "goes on to http://localhost:5173",
        "lost.test: its folder",
        "add --install-php",
    ] {
        assert!(shown.contains(part), "{shown}");
    }
    let asked = desk.ok(&["migrate", "sites"]);
    assert!(asked.contains("Nothing was changed."), "{asked}");
    assert_eq!(desk.sites(), Vec::<String>::new());

    // Without certificates there is no HTTPS yet; the sites come all the same.
    let out = desk.ok(&["migrate", "sites", "--yes"]);
    assert!(out.contains("run this again for HTTPS"), "{out}");
    let plain = [
        "http://api.shop.test/ alias",
        "http://blog.test/ parked",
        "http://far.test/ link",
        "http://shop.test/ parked",
        "http://vite.test/ http://localhost:5173",
    ];
    assert_eq!(desk.sites(), plain);
    let again = desk.ok(&["migrate", "sites"]);
    assert!(
        again.contains("There is nothing left to bring over."),
        "{again}"
    );

    // With them, only what was left.
    desk.ok(&["ca", "init"]);
    let out = desk.ok(&["migrate", "sites", "--yes"]);
    assert!(out.contains("shop.test: HTTPS"), "{out}");
    let secure = [
        "http://blog.test/ parked",
        "http://far.test/ link",
        "http://vite.test/ http://localhost:5173",
        "https://api.shop.test/ alias",
        "https://shop.test/ link",
    ];
    assert_eq!(desk.sites(), secure);
    let again = desk.ok(&["migrate", "sites"]);
    assert!(
        again.contains("There is nothing left to bring over."),
        "{again}"
    );

    // Back out, but for what was changed since: far is another folder's now.
    let blog = desk.path("code/blog");
    desk.ok(&["link", "far", "--path", blog.to_str().unwrap()]);
    let out = desk.ok(&["migrate", "sites", "--undo", "--yes"]);
    assert!(out.contains("so left alone: far.test."), "{out}");
    assert_eq!(desk.sites(), ["http://far.test/ link"]);
    let out = desk.ok(&["migrate", "sites", "--undo"]);
    assert!(out.contains("Nothing else that was brought over"), "{out}");
    assert!(before == desk.theirs(), "Herd's files or a project changed");
}

#[test]
fn the_app_gets_the_plan_a_preview_and_how_each_ended() {
    let desk = Desk::new();
    let lines = |args: &[&str]| -> Vec<Value> {
        desk.kiln(args)
            .1
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    };
    let asked = lines(&["--json", "migrate", "sites", "far", "vite.test"]);
    let kinds: Vec<_> = asked.iter().filter_map(|l| l["type"].as_str()).collect();
    assert_eq!(kinds, ["preview", "confirm", "note", "result"]);
    assert_eq!(asked[0]["changes"].as_array().unwrap().len(), 2);
    assert_eq!(asked[3]["data"]["items"][0]["state"], "ready");

    // A name of Kiln's own is never taken, and what was named and can't come is an error.
    let blog = desk.path("code/blog");
    desk.ok(&["link", "far", "--path", blog.to_str().unwrap()]);
    let done = lines(&["--json", "--confirmed", "migrate", "sites", "far", "vite"]);
    let last = done.last().unwrap();
    assert_eq!(last["type"], "error", "{last}");
    let items = last["data"]["items"].as_array().unwrap();
    let ended: Vec<_> = items
        .iter()
        .map(|i| (i["id"].as_str().unwrap(), i["state"].as_str().unwrap()))
        .collect();
    assert_eq!(ended, [("vite.test", "done"), ("far.test", "blocked")]);
    assert!(desk.sites().contains(&"http://far.test/ link".to_owned()));

    // No Herd: the read says so, and the change is refused.
    std::fs::remove_dir_all(desk.path("home/.config/herd")).unwrap();
    let none = lines(&["--json", "migrate", "sites", "--plan"]);
    assert_eq!(none.last().unwrap()["data"]["herd"], Value::Null);
    assert!(!desk.kiln(&["migrate", "sites"]).0);
}

/// An app started since in a project that was brought over goes when that is taken back (ADR 0102).
#[test]
fn an_app_goes_with_the_site_it_was_brought_over_with() {
    let beside = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln-supervisor.exe");
    let node = Command::new("node").arg("--version").output();
    if !beside.is_file() || node.is_err() {
        eprintln!("SKIPPED, nothing was checked: no Node, or no kiln-supervisor beside kiln");
        return;
    }
    let desk = Desk::new();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let far = desk.path("elsewhere/far");
    std::fs::write(
        far.join("server.js"),
        "require('http').createServer((q, a) => a.end('hi')).listen(process.env.PORT, '127.0.0.1');",
    )
    .unwrap();
    std::fs::write(
        far.join("kiln.toml"),
        format!("[app]\ncommand = \"node server.js\"\nport = {port}\n"),
    )
    .unwrap();
    desk.ok(&["migrate", "sites", "--yes"]);
    desk.ok(&["app", "start", "far", "--yes"]);
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_ok());
    let out = desk.ok(&["migrate", "sites", "--undo", "--yes"]);
    assert!(out.contains("Stopped its app"), "{out}");
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
}
