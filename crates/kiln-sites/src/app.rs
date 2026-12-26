//! Projects that serve themselves ([ADR 0102]): a Go, Rust, Python or Node app, and the command
//! that runs it. `[app]` in `kiln.toml` says it first; otherwise only what the project plainly
//! is. Everything here reads files; nothing is run, and what can't be told is an error with the
//! line to write.
//!
//! [ADR 0102]: ../../../docs/adr/0102-sites-that-serve-themselves.md

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::driver::Driver;
use crate::manifest::{self, Manifest};
use crate::repository;

/// Stands in a command for the port Kiln gives the app.
pub const PORT: &str = "{port}";

/// What runs a project's app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The program and its arguments; [`PORT`] where its port goes.
    pub command: Vec<String>,
    /// Extra environment, from `kiln.toml`.
    pub env: BTreeMap<String, String>,
    /// The port the app insists on, from `kiln.toml`; else Kiln picks one.
    pub port: Option<u16>,
    /// The `package.json` scripts the command runs, by name, with their text: what is really
    /// run when the command is `npm run dev`.
    pub scripts: Vec<(String, String)>,
    /// The command is `kiln.toml`'s own.
    pub from_file: bool,
}

/// The kind of app `project` plainly is, by its files alone (no `kiln.toml`); `None` for
/// anything else.
#[must_use]
pub fn recognise(project: &Path) -> Option<Driver> {
    // A folder with a page at its root has been served as files until now, and still is:
    // `[app]` says otherwise.
    if ["index.html", "index.htm"]
        .iter()
        .any(|f| project.join(f).is_file())
    {
        return None;
    }
    kinds(project).first().copied()
}

/// Every kind of app the project's files speak of, most telling first.
fn kinds(project: &Path) -> Vec<Driver> {
    let found: Vec<Driver> = [node(project), python(project), go(project), rust(project)]
        .into_iter()
        .flatten()
        .collect();
    if !found.is_empty() {
        return found;
    }
    // Beside another app these are its tools: a script that runs Node, a server in Python. And a
    // project Kiln already ran must not become two kinds at once.
    python_by_code(project)
        .or_else(|| plain_node(project).map(|_| Driver::Node))
        .into_iter()
        .collect()
}

/// The command that runs `project`'s app: `kiln.toml`'s, else what its kind usually runs.
///
/// # Errors
/// What can't be told, for people, with what to write in `kiln.toml`.
pub fn plan(project: &Path) -> Result<Plan, String> {
    plan_in(project, true)
}

/// [`plan`] from the project's own folder alone, as Kiln 0.1.6 made it: what was agreed to then still
/// holds, though Kiln would now take the package manager of the workspace around it (ADR 0112).
///
/// # Errors
/// As [`plan`].
pub fn plan_by_itself(project: &Path) -> Result<Plan, String> {
    plan_in(project, false)
}

/// `around`: with what the folders above say, too.
fn plan_in(project: &Path, around: bool) -> Result<Plan, String> {
    // One that can't be read may well say another command: never guessed around.
    let want = manifest::read(project)?
        .and_then(|m| m.app)
        .unwrap_or_default();
    if !want.command.is_empty() {
        // What `npm run dev` runs is the project's to change, whoever wrote that line.
        let scripts = match script_named(&want.command)? {
            // Without a package.json there is no script, whatever the word is: `bun server.ts`.
            Some(name) if project.join("package.json").is_file() => {
                let package = package_json(project).ok_or_else(|| {
                    format!("its package.json, which has the script `{name}`, can't be read")
                })?;
                scripts_behind(&package, name)
            }
            _ => Vec::new(),
        };
        return Ok(Plan {
            command: want.command,
            env: want.env,
            port: want.port,
            scripts,
            from_file: true,
        });
    }
    let (command, scripts) = guess(project, around)?;
    Ok(Plan {
        command,
        env: want.env,
        port: want.port,
        scripts,
        from_file: false,
    })
}

/// The driver of a project with this `kiln.toml`, given what its files make it.
#[must_use]
pub fn driver_with(files: Driver, manifest: Option<&Manifest>) -> Driver {
    let own_command = manifest
        .and_then(|m| m.app.as_ref())
        .is_some_and(|a| !a.command.is_empty());
    if own_command && !files.is_app() {
        Driver::App
    } else {
        files
    }
}

fn cannot_tell(why: &str, example: &str) -> String {
    format!(
        "Kiln can't tell how to run it: {why}. Write it in {}:\n\n[app]\ncommand = \"{example}\"",
        manifest::FILE
    )
}

type Guess = (Vec<String>, Vec<(String, String)>);

fn guess(project: &Path, around: bool) -> Result<Guess, String> {
    let kinds = kinds(project);
    let Some(&kind) = kinds.first() else {
        return Err(cannot_tell(
            "it isn't a Go, Rust, Django, FastAPI, Flask, Next, Nuxt, Nest, Express or Node app Kiln recognises",
            "the program and its arguments",
        ));
    };
    if kinds.len() > 1 {
        let names: Vec<_> = kinds.iter().map(|k| k.name()).collect();
        return Err(cannot_tell(
            &format!("it looks like {} at once", names.join(" and ")),
            "the program and its arguments",
        ));
    }
    match kind {
        Driver::Go => go_command(project).map(|c| (c, Vec::new())),
        Driver::Rust => rust_command(project).map(|c| (c, Vec::new())),
        Driver::Django | Driver::FastApi | Driver::Flask => {
            python_command(project, kind, around).map(|c| (c, Vec::new()))
        }
        _ => node_command(project, kind, around),
    }
}

fn read(path: &Path) -> Option<String> {
    // A name in another encoding somewhere in it doesn't make the project unknown.
    let bytes = std::fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The folders above `project`, up to its repository's own (the one with `.git`), nearest first. Never
/// far: a stray file high up on the drive says nothing about it.
fn above(project: &Path) -> impl Iterator<Item = &Path> {
    let mut inside = !project.join(".git").exists();
    project
        .ancestors()
        .skip(1)
        .take(5)
        .take_while(move |folder| {
            let here = inside;
            inside = inside && !folder.join(".git").exists();
            here
        })
}

/// The root of the npm, pnpm, Yarn or Bun workspace `project` is a member of: its lock file and most
/// of its packages are there. None for a project with a lock file of its own.
fn workspace(project: &Path) -> Option<&Path> {
    if lock_file(project).is_some() {
        return None;
    }
    above(project)
        .find(|folder| repository::is_member(folder, project, &repository::node_members(folder)))
}

fn words(line: &[&str]) -> Vec<String> {
    line.iter().map(|w| (*w).to_owned()).collect()
}

/// The names of the entries of `dir` that `keep` accepts, sorted.
fn entries(dir: &Path, keep: impl Fn(&Path) -> bool) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|e| keep(&e.path()))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    found.sort();
    found
}

// ---------------------------------------------------------------------------------------------
// Go
// ---------------------------------------------------------------------------------------------

/// Whether a folder holds a Go program: a file of `package main` that isn't a test.
fn go_program(dir: &Path) -> bool {
    !entries(dir, |p| {
        p.extension().is_some_and(|x| x == "go")
            && !p
                .file_stem()
                .is_some_and(|s| s.to_string_lossy().ends_with("_test"))
            && read(p).is_some_and(|text| {
                text.lines()
                    .map(str::trim)
                    .any(|l| l.split_whitespace().take(2).eq(["package", "main"]))
            })
    })
    .is_empty()
}

fn go_programs_in_cmd(project: &Path) -> Vec<String> {
    entries(&project.join("cmd"), |p| p.is_dir() && go_program(p))
}

/// A module with a program in it: a library serves nothing.
fn go(project: &Path) -> Option<Driver> {
    (project.join("go.mod").is_file()
        && (go_program(project) || !go_programs_in_cmd(project).is_empty()))
    .then_some(Driver::Go)
}

fn go_command(project: &Path) -> Result<Vec<String>, String> {
    if go_program(project) {
        return Ok(words(&["go", "run", "."]));
    }
    match go_programs_in_cmd(project).as_slice() {
        [one] => Ok(words(&["go", "run", &format!("./cmd/{one}")])),
        many => Err(cannot_tell(
            &format!("its cmd folder has several programs ({})", many.join(", ")),
            &format!("go run ./cmd/{}", many.first().map_or("web", |m| m)),
        )),
    }
}

// ---------------------------------------------------------------------------------------------
// Rust
// ---------------------------------------------------------------------------------------------

/// The programs a `Cargo.toml` builds, as Cargo finds them, and its `default-run`.
fn rust_programs(project: &Path) -> Option<(Vec<String>, Option<String>)> {
    let cargo: toml::Table = read(&project.join("Cargo.toml"))?.parse().ok()?;
    let package = cargo.get("package")?.as_table()?;
    let name = package.get("name")?.as_str()?.to_owned();
    let mut programs: Vec<String> = cargo
        .get("bin")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|b| b.get("name")?.as_str().map(str::to_owned))
        .collect();
    if package.get("autobins").and_then(toml::Value::as_bool) != Some(false) {
        if project.join("src").join("main.rs").is_file() {
            // A `[[bin]]` may give src/main.rs another name.
            let named = cargo
                .get("bin")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
                .any(|b| b.get("path").and_then(toml::Value::as_str) == Some("src/main.rs"));
            if !named {
                programs.push(name);
            }
        }
        for entry in entries(&project.join("src").join("bin"), |p| {
            p.extension().is_some_and(|x| x == "rs") || p.join("main.rs").is_file()
        }) {
            programs.push(entry.trim_end_matches(".rs").to_owned());
        }
    }
    programs.sort();
    programs.dedup();
    let default = package
        .get("default-run")
        .and_then(toml::Value::as_str)
        .map(str::to_owned);
    Some((programs, default))
}

fn rust(project: &Path) -> Option<Driver> {
    rust_programs(project)
        .is_some_and(|(programs, _)| !programs.is_empty())
        .then_some(Driver::Rust)
}

fn rust_command(project: &Path) -> Result<Vec<String>, String> {
    match rust_programs(project) {
        Some((programs, default)) if programs.len() == 1 || default.is_some() => {
            Ok(words(&["cargo", "run"]))
        }
        Some((programs, _)) => Err(cannot_tell(
            &format!("it has several programs ({})", programs.join(", ")),
            &format!("cargo run --bin {}", programs.first().map_or("web", |p| p)),
        )),
        None => Err(cannot_tell("its Cargo.toml has no program", "cargo run")),
    }
}

// ---------------------------------------------------------------------------------------------
// Python
// ---------------------------------------------------------------------------------------------

/// Whether a dependency list names `package`: a word of its own, so `flask` isn't found in
/// `flask-login`, and not in a comment.
fn names_package(text: &str, package: &str) -> bool {
    let part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    text.lines()
        .map(|l| l.split('#').next().unwrap_or_default().to_ascii_lowercase())
        .any(|line| line.split(|c| !part(c)).any(|word| word == package))
}

fn python(project: &Path) -> Option<Driver> {
    if read(&project.join("manage.py")).is_some_and(|t| t.contains("django")) {
        return Some(Driver::Django);
    }
    let needs: String = ["requirements.txt", "pyproject.toml", "Pipfile"]
        .iter()
        .filter_map(|f| read(&project.join(f)))
        .map(|t| t + "\n")
        .collect();
    if names_package(&needs, "fastapi") {
        Some(Driver::FastApi)
    } else if names_package(&needs, "flask") {
        Some(Driver::Flask)
    } else {
        None
    }
}

/// A project whose code has the app and which has no list of what it needs: so the frameworks' own
/// tutorials leave it.
fn python_by_code(project: &Path) -> Option<Driver> {
    if !python_objects(project, "FastAPI").is_empty() {
        Some(Driver::FastApi)
    } else if !flask_objects(project).is_empty() {
        Some(Driver::Flask)
    } else {
        None
    }
}

/// Flask's apps: in the usual files, else as its quickstart (`hello.py`) or its tutorial has it. Those
/// two only without another, as they may be left from a first try.
fn flask_objects(project: &Path) -> Vec<String> {
    let usual = python_objects(project, "Flask");
    if !usual.is_empty() {
        return usual;
    }
    let first_try = objects_in(project, &["hello.py"], "Flask");
    if !first_try.is_empty() {
        return first_try;
    }
    flask_factories(project)
}

/// The packages with a `create_app` of Flask's, as in its tutorial (`flaskr/__init__.py`):
/// `flask --app flaskr` calls it by itself.
fn flask_factories(project: &Path) -> Vec<String> {
    entries(project, |p| {
        read(&p.join("__init__.py")).is_some_and(|text| {
            text.lines().any(|l| l.starts_with("def create_app("))
                && text.lines().any(|l| {
                    let mut words = l.split_whitespace();
                    matches!(words.next(), Some("from" | "import")) && words.next() == Some("flask")
                })
        })
    })
}

/// Where a Python app's object usually is.
const PYTHON_FILES: &[&str] = &[
    "main.py",
    "app.py",
    "wsgi.py",
    "asgi.py",
    "server.py",
    "app/main.py",
    "app/__init__.py",
    "src/main.py",
    "src/app.py",
];

/// `app/main.py` as Python imports it: `app.main`.
fn module(file: &str) -> String {
    file.trim_end_matches(".py")
        .trim_end_matches("/__init__")
        .replace('/', ".")
}

/// The variables assigned `<class>(…)` at the top level of the usual files, as `module:name`.
fn python_objects(project: &Path, class: &str) -> Vec<String> {
    objects_in(project, PYTHON_FILES, class)
}

fn objects_in(project: &Path, files: &[&str], class: &str) -> Vec<String> {
    files
        .iter()
        .filter_map(|file| Some((file, read(&project.join(file))?)))
        .flat_map(|(file, text)| {
            text.lines()
                .filter_map(|line| {
                    let (name, value) = line.split_once('=')?;
                    // `app: FastAPI = FastAPI()` too.
                    let name = name.split(':').next().unwrap_or_default().trim_end();
                    let plain = !name.is_empty()
                        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                    let value = value.trim_start();
                    let called = value
                        .split('(')
                        .next()
                        .and_then(|call| call.trim_end().rsplit('.').next())
                        == Some(class)
                        && value.contains('(');
                    (plain && called).then(|| format!("{}:{name}", module(file)))
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The start of a Python command: the project's own environment, or `uv` for a project of
/// uv's, or the `python` on the PC.
fn python_program(project: &Path, around: bool) -> Vec<String> {
    for venv in [".venv", "venv"] {
        // Shown and run as the project has it, relative to its folder.
        let inside = if cfg!(windows) {
            format!("{venv}/Scripts/python.exe")
        } else {
            format!("{venv}/bin/python")
        };
        if project.join(&inside).is_file() {
            return vec![inside];
        }
    }
    let uv = project.join("uv.lock").is_file()
        || (around && above(project).any(|folder| is_uv_member(folder, project)))
        || read(&project.join("pyproject.toml")).is_some_and(|t| t.contains("[tool.uv"));
    words(if uv {
        &["uv", "run", "python"]
    } else {
        &["python"]
    })
}

/// Whether `project` is a member of the uv workspace in `folder`, whose lock file is there.
fn is_uv_member(folder: &Path, project: &Path) -> bool {
    let members = || -> Option<Vec<String>> {
        let table: toml::Table = read(&folder.join("pyproject.toml"))?.parse().ok()?;
        let workspace = table.get("tool")?.get("uv")?.get("workspace")?;
        let list = |key: &str| {
            let list = workspace.get(key).and_then(toml::Value::as_array);
            list.into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_owned))
        };
        let left_out = list("exclude").map(|m| format!("!{m}"));
        Some(list("members").chain(left_out).collect())
    };
    folder.join("uv.lock").is_file()
        && members().is_some_and(|members| repository::is_member(folder, project, &members))
}

fn python_command(project: &Path, kind: Driver, around: bool) -> Result<Vec<String>, String> {
    let mut command = python_program(project, around);
    if kind == Driver::Django {
        command.extend(words(&["manage.py", "runserver", "127.0.0.1:{port}"]));
        return Ok(command);
    }
    let (class, example) = if kind == Driver::FastApi {
        (
            "FastAPI",
            "python -m uvicorn package.module:app --host 127.0.0.1 --port {port} --reload",
        )
    } else {
        (
            "Flask",
            "python -m flask --app package.module run --host 127.0.0.1 --port {port} --reload",
        )
    };
    let found = if kind == Driver::Flask {
        flask_objects(project)
    } else {
        python_objects(project, class)
    };
    let object = match found.as_slice() {
        [one] => one,
        [] => {
            return Err(cannot_tell(
                &format!(
                    "no `app = {class}(…)` in the usual files (main.py, app.py, app/main.py…)"
                ),
                example,
            ));
        }
        many => {
            return Err(cannot_tell(
                &format!("it has several apps ({})", many.join(", ")),
                example,
            ));
        }
    };
    if kind == Driver::FastApi {
        command.extend(words(&["-m", "uvicorn", object]));
    } else {
        command.extend(words(&["-m", "flask", "--app", object, "run"]));
    }
    // Reloading without Flask's debugger, which runs whatever a visitor types: behind Kiln every
    // request comes from this PC, a shared site's too.
    command.extend(words(&["--host", "127.0.0.1", "--port", PORT, "--reload"]));
    Ok(command)
}

// ---------------------------------------------------------------------------------------------
// Node
// ---------------------------------------------------------------------------------------------

pub(crate) fn package_json(project: &Path) -> Option<serde_json::Value> {
    // npm reads one with a byte order mark too.
    let text = read(&project.join("package.json"))?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

/// The script a package manager's command runs: `dev` in `npm run dev`, `start` in `yarn start`.
///
/// # Errors
/// It runs another folder's, which would change without Kiln seeing it.
fn script_named(command: &[String]) -> Result<Option<&str>, String> {
    let Some((program, rest)) = command.split_first() else {
        return Ok(None);
    };
    let file = program.rsplit(['/', '\\']).next().unwrap_or_default();
    let program = file
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if program == "node" {
        let at = rest.iter().position(|w| w == "--run");
        return Ok(at
            .and_then(|at| rest.get(at + 1).map(String::as_str))
            .or_else(|| rest.iter().find_map(|w| w.strip_prefix("--run="))));
    }
    if !matches!(program.as_str(), "npm" | "pnpm" | "yarn" | "bun") {
        return Ok(None);
    }
    // What comes after `--` is the script's own.
    let own = || rest.iter().map(String::as_str).take_while(|w| *w != "--");
    let name = own().find(|w| !w.starts_with('-') && !matches!(*w, "run" | "run-script"));
    // npm takes its options anywhere before `--`; the others give what follows the name to the script.
    let until_name = own().take_while(|w| program == "npm" || Some(*w) != name);
    // Only options that can't lead elsewhere: there are too many ways to name another folder
    // (`-C`, `--prefix`, `-ws`, their abbreviations) to know them all.
    let harmless = |w: &str| {
        matches!(
            w,
            "-s" | "--silent" | "-q" | "--quiet" | "--if-present" | "--bun" | "--hot" | "--watch"
        )
    };
    let unknown = until_name
        .filter(|w| w.starts_with('-'))
        .find(|w| !harmless(w))
        .or(name.filter(|n| matches!(*n, "workspace" | "workspaces")));
    if let Some(unknown) = unknown {
        return Err(format!(
            "Kiln can't see which script `{}` runs, for its `{unknown}`: that may be another folder's. Link that folder itself, put options for the script after `--`, or name the program in its {}",
            manifest::join_command(command),
            manifest::FILE
        ));
    }
    Ok(name)
}

/// The script `name` with the ones run around it, and those they run themselves (`npm run build
/// && …`, `run-p dev:*`): every text that decides what runs.
fn scripts_behind(package: &serde_json::Value, name: &str) -> Vec<(String, String)> {
    let Some(all) = package["scripts"].as_object() else {
        return Vec::new();
    };
    let mut found: Vec<(String, String)> = Vec::new();
    let mut wanted = vec![name.to_owned()];
    while let Some(name) = wanted.pop() {
        for name in [format!("pre{name}"), name.clone(), format!("post{name}")] {
            let Some(text) = all.get(&name).and_then(serde_json::Value::as_str) else {
                continue;
            };
            if found.iter().any(|(n, _)| *n == name) {
                continue;
            }
            found.push((name, text.to_owned()));
            let runs_others = [
                "npm",
                "pnpm",
                "yarn",
                "bun",
                "run-",
                "--run",
                "concurrently",
                "turbo",
            ]
            .iter()
            .any(|tool| text.contains(tool));
            if !runs_others {
                continue;
            }
            let ends = |c: char| {
                c.is_whitespace() || matches!(c, '"' | '\'' | '&' | '|' | ';' | '(' | ')')
            };
            for word in text.split(ends) {
                let word = word.split_once("npm:").map_or(word, |(_, script)| script);
                match word.split_once('*') {
                    Some((start, _)) if !start.is_empty() => {
                        wanted.extend(all.keys().filter(|k| k.starts_with(start)).cloned());
                    }
                    _ if all.contains_key(word) => wanted.push(word.to_owned()),
                    _ => {}
                }
            }
        }
    }
    found
}

fn node(project: &Path) -> Option<Driver> {
    let Some(package) = package_json(project) else {
        // One that can't be read, as with a merge half done, is still what it was: its folder
        // isn't served as files meanwhile, and `plan` says what is wrong.
        let text = read(&project.join("package.json"))?;
        return [
            ("\"next\"", Driver::Next),
            ("\"nuxt\"", Driver::Nuxt),
            ("\"@nestjs/core\"", Driver::Nest),
            ("\"express\"", Driver::Express),
        ]
        .iter()
        .find(|(name, _)| text.contains(name))
        .map(|(_, driver)| *driver);
    };
    let needs = |name: &str| package["dependencies"][name].is_string();
    let any = |name: &str| needs(name) || package["devDependencies"][name].is_string();
    if any("next") {
        Some(Driver::Next)
    } else if any("nuxt") {
        Some(Driver::Nuxt)
    } else if needs("@nestjs/core") {
        Some(Driver::Nest)
    } else if needs("express") {
        Some(Driver::Express)
    } else {
        None
    }
}

/// Whether a script runs a server's file with Node: `node server.js`, `tsx watch src/index.ts`. Only
/// with a name servers have, as a build or a test is run the same way (`node build.js`).
fn runs_a_server(script: &str) -> bool {
    let mut words = own_words(script);
    match words.next() {
        Some("fastify") => words.next() == Some("start"),
        Some("node" | "nodemon" | "tsx" | "ts-node" | "ts-node-dev") => {
            let words: Vec<&str> = words.collect();
            let named = |word: &&str| {
                let file = word.rsplit(['/', '\\']).next().unwrap_or_default();
                let stem = file.split('.').next().unwrap_or_default();
                *word == "."
                    || matches!(stem, "app" | "index" | "main" | "www" | "api" | "web")
                    || stem.ends_with("server")
            };
            !words.iter().any(|w| w.starts_with("--test")) && words.iter().any(named)
        }
        _ => false,
    }
}

/// The script that serves a project without a framework Kiln knows: `dev` or `start`.
fn plain_node(project: &Path) -> Option<&'static str> {
    let Some(package) = package_json(project) else {
        // As with a framework's (`node`): a merge half done doesn't make its folder one of files.
        let text = read(&project.join("package.json"))?;
        return ["dev", "start"].into_iter().find(|name| {
            text.lines().any(|line| {
                let script = line.trim().strip_prefix(&format!("\"{name}\""));
                let script = script.and_then(|rest| rest.trim_start().strip_prefix(':'));
                let script = script.and_then(|rest| rest.trim_start().strip_prefix('"'));
                script.is_some_and(|rest| runs_a_server(rest.split('"').next().unwrap_or_default()))
            })
        });
    };
    ["dev", "start"].into_iter().find(|name| {
        package["scripts"][*name]
            .as_str()
            .is_some_and(runs_a_server)
    })
}

/// Whether Next refuses its hot reload at `host`: since 16.2 it does for every name its configuration
/// doesn't allow, and before that for those a list leaves out. Its pages show all the same, so
/// nothing else says it.
#[must_use]
pub fn next_refuses_reload(project: &Path, driver: Driver, plan: &Plan, host: &str) -> bool {
    // `next start` reloads nothing anyway.
    let reloads = plan
        .scripts
        .iter()
        .any(|(_, text)| text.contains("next dev"))
        || manifest::join_command(&plan.command).contains("next dev");
    if driver != Driver::Next || !reloads {
        return false;
    }
    let config = ["js", "mjs", "ts", "mts"]
        .iter()
        .find_map(|x| read(&project.join(format!("next.config.{x}"))))
        .unwrap_or_default();
    match allowed_origins(&config) {
        Some(allowed) => !allowed.iter().any(|pattern| allows(pattern, host)),
        // Named in a way that can't be read here: nothing is said that may be wrong.
        None if uncommented(&config).contains("allowedDevOrigins") => false,
        None => version(project, driver).is_some_and(|version| {
            let mut numbers = version.split('.').map(|n| n.parse::<u32>().unwrap_or(0));
            (numbers.next(), numbers.next()) >= (Some(16), Some(2))
        }),
    }
}

/// JavaScript without its comments, as far as a configuration needs it: `//` in an address stays.
fn uncommented(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("/*") {
        out.push_str(&rest[..at]);
        rest = rest[at..].split_once("*/").map_or("", |(_, after)| after);
    }
    out.push_str(rest);
    let line = |line: &str| -> String {
        let comment = line
            .match_indices("//")
            .map(|(at, _)| at)
            .find(|at| !line[..*at].ends_with(':'));
        line[..comment.unwrap_or(line.len())].to_owned()
    };
    out.lines().map(line).collect::<Vec<_>>().join("\n")
}

/// The names in a configuration's `allowedDevOrigins: ["shop.test"]`, when they are written there.
fn allowed_origins(config: &str) -> Option<Vec<String>> {
    let config = uncommented(config);
    let (_, after) = config.split_once("allowedDevOrigins")?;
    let after = after.trim_start_matches(['"', '\'']).trim_start();
    let list = after.strip_prefix(':')?.trim_start().strip_prefix('[')?;
    let (list, _) = list.split_once(']')?;
    list.split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(|name| {
            let quote = name.chars().next().filter(|c| "\"'`".contains(*c))?;
            let name = name.strip_prefix(quote)?.strip_suffix(quote)?;
            (!name.contains("${")).then(|| name.to_ascii_lowercase())
        })
        .collect()
}

/// Whether Next's `pattern` lets `host` in: `*` stands for one part of a name, `**` for several.
fn allows(pattern: &str, host: &str) -> bool {
    let (mut pattern, mut host) = (pattern.rsplit('.'), host.rsplit('.'));
    loop {
        match (pattern.next(), host.next()) {
            (None, None) | (Some("**"), Some(_)) => return true,
            (Some("*"), Some(_)) => {}
            (Some(part), Some(name)) if part == name => {}
            _ => return false,
        }
    }
}

/// The package manager whose lock file is in `folder`.
fn lock_file(folder: &Path) -> Option<&'static str> {
    [
        ("package-lock.json", "npm"),
        ("pnpm-lock.yaml", "pnpm"),
        ("yarn.lock", "yarn"),
        ("bun.lock", "bun"),
        ("bun.lockb", "bun"),
    ]
    .iter()
    .find(|(lock, _)| folder.join(lock).is_file())
    .map(|(_, manager)| *manager)
}

/// The package manager of a project, by its lock file or its workspace's.
fn package_manager(project: &Path) -> &'static str {
    lock_file(project)
        .or_else(|| lock_file(workspace(project)?))
        .unwrap_or("npm")
}

/// The command that would serve a front end which is no app of Kiln's: Vite and Astro have a server
/// of their own for developing, beside an `index.html` that Kiln serves as a file.
pub(crate) fn dev_server(project: &Path) -> Option<String> {
    let package = package_json(project)?;
    let script = package["scripts"]["dev"].as_str()?;
    let known = matches!(own_words(script).next(), Some("vite" | "astro"));
    let manager = package_manager(project);
    let dashes = if manager == "npm" { "-- " } else { "" };
    known.then(|| format!("{manager} run dev {dashes}--host 127.0.0.1 --port {PORT}"))
}

/// The words of the last command in a script, from the program on: `next`, `dev` in
/// `node gen.js && cross-env A=1 next dev`.
fn own_words(script: &str) -> impl Iterator<Item = &str> {
    let last = script.rsplit(['&', '|', ';']).next().unwrap_or_default();
    last.split_whitespace()
        .skip_while(|w| matches!(*w, "npx" | "cross-env") || w.contains('='))
}

/// Whether a script ends in the framework's own command (`next dev`), so that options added to
/// the script reach it. `concurrently "next dev" …` doesn't.
fn ends_in(script: &str, tool: &str) -> bool {
    let mut words = own_words(script);
    words.next() == Some(tool) && matches!(words.next(), Some("dev" | "start"))
}

fn node_command(project: &Path, kind: Driver, around: bool) -> Result<Guess, String> {
    let package = package_json(project).ok_or("its package.json can't be read")?;
    let script = |name: &str| package["scripts"][name].as_str().map(str::to_owned);
    let manager = if around {
        package_manager(project)
    } else {
        lock_file(project).unwrap_or("npm")
    };
    // Nest's own template calls the one that watches `start:dev`.
    let names: &[&str] = match (kind, plain_node(project)) {
        (Driver::Nest, _) => &["start:dev", "dev", "start"],
        // Its `dev` may be something else, as a bundler beside the server.
        (Driver::Node, Some("start")) => &["start"],
        _ => &["dev", "start"],
    };
    let Some((name, text)) = names.iter().find_map(|n| Some((*n, script(n)?))) else {
        return Err(cannot_tell(
            "its package.json has no `dev` or `start` script",
            "node server.js",
        ));
    };
    let mut command = words(&[manager, "run", name]);
    // These two listen on every network address, or on their own port, unless told.
    let options = match kind {
        Driver::Next if ends_in(&text, "next") => Some(["--hostname", "127.0.0.1", "--port", PORT]),
        Driver::Nuxt if ends_in(&text, "nuxt") => Some(["--host", "127.0.0.1", "--port", PORT]),
        _ => None,
    };
    if let Some(options) = options {
        // Only npm needs telling that they are the script's.
        if manager == "npm" {
            command.push("--".to_owned());
        }
        command.extend(words(&options));
    }
    Ok((command, scripts_behind(&package, name)))
}

// ---------------------------------------------------------------------------------------------
// The project's own words about its toolchain
// ---------------------------------------------------------------------------------------------

/// What the project's files ask of its toolchain: the file, and the version in it.
#[must_use]
pub fn wanted_version(project: &Path, driver: Driver) -> Option<(&'static str, String)> {
    match driver {
        Driver::Go => {
            let text = read(&project.join("go.mod"))?;
            let line = |key: &str| {
                text.lines().find_map(|l| {
                    let mut words = l.split_whitespace();
                    (words.next() == Some(key)).then(|| words.next().map(str::to_owned))?
                })
            };
            let version = line("toolchain").or_else(|| line("go"))?;
            Some(("go.mod", version.trim_start_matches("go").to_owned()))
        }
        Driver::Rust => {
            // rustup looks further up too: a workspace has one for all.
            let near = |file: &str| {
                std::iter::once(project)
                    .chain(above(project))
                    .find_map(|folder| read(&folder.join(file)))
            };
            if let Some(text) = near("rust-toolchain.toml") {
                let table: toml::Table = text.parse().ok()?;
                let channel = table.get("toolchain")?.get("channel")?.as_str()?;
                return Some(("rust-toolchain.toml", channel.to_owned()));
            }
            let text = near("rust-toolchain")?;
            Some(("rust-toolchain", text.lines().next()?.trim().to_owned()))
        }
        Driver::Django | Driver::FastApi | Driver::Flask => {
            let text = read(&project.join(".python-version"))?;
            let version = text.lines().map(str::trim).find(|l| !l.is_empty())?;
            Some((".python-version", version.to_owned()))
        }
        _ => None,
    }
}

/// The framework's version, where the project's files say it.
#[must_use]
pub fn version(project: &Path, driver: Driver) -> Option<String> {
    let package = match driver {
        Driver::Go => return wanted_version(project, driver).map(|(_, v)| v),
        Driver::Next => "next",
        Driver::Nuxt => "nuxt",
        Driver::Nest => "@nestjs/core",
        Driver::Express => "express",
        _ => return None,
    };
    // Its own, or its workspace's: npm puts what several members use into the root.
    let manifest = [Some(project), workspace(project)]
        .into_iter()
        .flatten()
        .find_map(|folder| {
            read(
                &folder
                    .join("node_modules")
                    .join(package)
                    .join("package.json"),
            )
        })?;
    let manifest: serde_json::Value = serde_json::from_str(&manifest).ok()?;
    manifest["version"].as_str().map(str::to_owned)
}

/// What has to be installed before the project can run: the command, and the folder to run it in,
/// which is its workspace's root when it is in one.
#[must_use]
pub fn missing_packages(project: &Path, plan: &Plan) -> Option<(String, PathBuf)> {
    let package = package_json(project)?;
    let has = ["dependencies", "devDependencies"]
        .iter()
        .any(|k| package[*k].as_object().is_some_and(|d| !d.is_empty()));
    let node = plan
        .command
        .first()
        .is_some_and(|c| matches!(c.as_str(), "npm" | "pnpm" | "yarn" | "bun" | "node" | "npx"));
    let there =
        |folder: &Path| folder.join("node_modules").is_dir() || folder.join(".pnp.cjs").is_file();
    let root = workspace(project);
    (node && has && !there(project) && !root.is_some_and(there)).then(|| {
        (
            format!("{} install", package_manager(project)),
            root.unwrap_or(project).to_path_buf(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (file, text) in files {
            let path = dir.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        dir
    }

    /// The kind and the command of a project of `files`.
    fn runs(files: &[(&str, &str)]) -> (Option<Driver>, Result<String, String>) {
        let dir = project(files);
        (
            recognise(dir.path()),
            plan(dir.path()).map(|p| p.command.join(" ")),
        )
    }

    const VENV: &str = if cfg!(windows) {
        ".venv/Scripts/python.exe"
    } else {
        ".venv/bin/python"
    };

    #[test]
    fn go_runs_its_own_program_or_the_one_in_cmd() {
        let module = ("go.mod", "module shop\n\ngo 1.24\n");
        let main = "// Shop.\npackage main\n\nfunc main() {}\n";
        assert_eq!(
            runs(&[module, ("main.go", main)]),
            (Some(Driver::Go), Ok("go run .".into()))
        );
        assert_eq!(
            runs(&[
                module,
                ("shop.go", "package shop\n"),
                ("cmd/web/main.go", main)
            ]),
            (Some(Driver::Go), Ok("go run ./cmd/web".into()))
        );
        let (kind, command) = runs(&[
            module,
            ("cmd/web/main.go", main),
            ("cmd/worker/main.go", main),
        ]);
        assert_eq!(kind, Some(Driver::Go));
        let why = command.unwrap_err();
        assert!(
            why.contains("web, worker") && why.contains("[app]"),
            "{why}"
        );
        // A library, and a test of `package main` alone: nothing to serve.
        assert_eq!(runs(&[module, ("shop.go", "package shop\n")]).0, None);
        assert_eq!(runs(&[module, ("main_test.go", main)]).0, None);
    }

    #[test]
    fn rust_runs_its_only_program_or_its_default_one() {
        let package = "[package]\nname = \"shop\"\n";
        let main = ("src/main.rs", "fn main() {}");
        assert_eq!(
            runs(&[("Cargo.toml", package), main]),
            (Some(Driver::Rust), Ok("cargo run".into()))
        );
        let two = [("Cargo.toml", package), main, ("src/bin/seed.rs", "")];
        assert!(runs(&two).1.unwrap_err().contains("seed, shop"));
        let default = format!("{package}default-run = \"shop\"\n");
        assert_eq!(
            runs(&[("Cargo.toml", &default), main, ("src/bin/seed.rs", "")]).1,
            Ok("cargo run".into())
        );
        // src/main.rs under another name is still one program.
        let renamed = format!("{package}[[bin]]\nname = \"web\"\npath = \"src/main.rs\"\n");
        assert_eq!(
            runs(&[("Cargo.toml", &renamed), main]).1,
            Ok("cargo run".into())
        );
        assert_eq!(runs(&[("Cargo.toml", package), ("src/lib.rs", "")]).0, None);
    }

    #[test]
    fn python_runs_in_the_projects_own_environment_on_loopback() {
        let manage = ("manage.py", "from django.core.management import execute\n");
        assert_eq!(
            runs(&[manage]),
            (
                Some(Driver::Django),
                Ok("python manage.py runserver 127.0.0.1:{port}".into())
            )
        );
        assert_eq!(
            runs(&[manage, (VENV, ""), ("uv.lock", "")]).1,
            Ok(format!("{VENV} manage.py runserver 127.0.0.1:{{port}}"))
        );
        assert_eq!(
            runs(&[manage, ("uv.lock", "")]).1,
            Ok("uv run python manage.py runserver 127.0.0.1:{port}".into())
        );
        assert_eq!(
            runs(&[
                ("requirements.txt", "fastapi[standard]>=0.115\n"),
                (
                    "app/main.py",
                    "from fastapi import FastAPI\napp = FastAPI(title=\"x\")\n"
                ),
            ]),
            (
                Some(Driver::FastApi),
                Ok("python -m uvicorn app.main:app --host 127.0.0.1 --port {port} --reload".into())
            )
        );
        let (kind, flask) = runs(&[
            (
                "pyproject.toml",
                "[project]\ndependencies = [\"Flask>=3\"]\n",
            ),
            ("app.py", "import flask\nweb = flask.Flask(__name__)\n"),
        ]);
        assert_eq!(kind, Some(Driver::Flask));
        let flask = flask.unwrap();
        assert_eq!(
            flask,
            "python -m flask --app app:web run --host 127.0.0.1 --port {port} --reload"
        );
        assert!(!flask.contains("--debug"));
    }

    #[test]
    fn a_python_app_that_isnt_where_it_usually_is_is_asked_about() {
        let needs = ("requirements.txt", "fastapi\n");
        let (kind, command) = runs(&[needs, ("service/web.py", "app = FastAPI()")]);
        assert_eq!(kind, Some(Driver::FastApi));
        let why = command.unwrap_err();
        assert!(why.contains("command = \"python -m uvicorn"), "{why}");
        let two = [
            needs,
            ("main.py", "app = FastAPI()"),
            ("app.py", "api = FastAPI()"),
        ];
        assert!(runs(&two).1.unwrap_err().contains("main:app, app:api"));
        // Its tutorials leave no list of what they need.
        assert_eq!(
            runs(&[(
                "main.py",
                "from fastapi import FastAPI\n\napp = FastAPI()\n"
            )])
            .0,
            Some(Driver::FastApi)
        );
        let (kind, command) = runs(&[("hello.py", "app = Flask(__name__)\n")]);
        assert_eq!(kind, Some(Driver::Flask));
        assert!(command.unwrap().contains("--app hello:app run"));
        let factory = "import os\n\nfrom flask import Flask\n\n\ndef create_app(test_config=None):\n    app = Flask(__name__)\n    return app\n";
        let (kind, command) = runs(&[("flaskr/__init__.py", factory), ("tests/__init__.py", "")]);
        assert_eq!(kind, Some(Driver::Flask));
        assert!(command.unwrap().contains("--app flaskr run"));
        assert_eq!(runs(&[("main.py", "print('hello')\n")]).0, None);
        // What a first try left, and what another app has beside it, change nothing.
        let (needs, app) = (("requirements.txt", "flask\n"), "app = Flask(__name__)\n");
        assert!(
            runs(&[needs, ("app.py", app), ("hello.py", app)])
                .1
                .unwrap()
                .contains("--app app:app run")
        );
        let beside = [
            ("go.mod", "module x\n"),
            ("main.go", "package main\n"),
            ("main.py", "app = FastAPI()\n"),
        ];
        assert_eq!(runs(&beside), (Some(Driver::Go), Ok("go run .".into())));
        // Not the package itself, or only in a comment.
        assert_eq!(
            runs(&[("requirements.txt", "flask-login\n# flask\n")]).0,
            None
        );
    }

    fn package(needs: &str, scripts: &str) -> String {
        format!(r#"{{"dependencies": {{{needs}}}, "scripts": {{{scripts}}}}}"#)
    }

    #[test]
    fn node_runs_the_projects_script_told_where_to_listen_when_it_can_be() {
        let next = package(r#""next": "16""#, r#""dev": "next dev --turbopack""#);
        assert_eq!(
            runs(&[("package.json", &next)]),
            (
                Some(Driver::Next),
                Ok("npm run dev -- --hostname 127.0.0.1 --port {port}".into())
            )
        );
        assert_eq!(
            runs(&[("package.json", &next), ("pnpm-lock.yaml", "")]).1,
            Ok("pnpm run dev --hostname 127.0.0.1 --port {port}".into())
        );
        // The options would reach something else.
        let both = package(r#""next": "16""#, r#""dev": "next dev & node worker.js""#);
        assert_eq!(runs(&[("package.json", &both)]).1, Ok("npm run dev".into()));
        let vue = package(r#""nuxt": "4""#, r#""dev": "nuxt dev""#);
        assert_eq!(
            runs(&[("package.json", &vue)]),
            (
                Some(Driver::Nuxt),
                Ok("npm run dev -- --host 127.0.0.1 --port {port}".into())
            )
        );
        let api = package(
            r#""@nestjs/core": "11""#,
            r#""start": "nest start", "start:dev": "nest start --watch""#,
        );
        assert_eq!(
            runs(&[("package.json", &api)]),
            (Some(Driver::Nest), Ok("npm run start:dev".into()))
        );
        let express = package(r#""express": "5""#, r#""start": "node server.js""#);
        assert_eq!(
            runs(&[("package.json", &express)]),
            (Some(Driver::Express), Ok("npm run start".into()))
        );
        let none = package(r#""express": "5""#, "");
        assert!(
            runs(&[("package.json", &none)])
                .1
                .unwrap_err()
                .contains("no `dev` or `start` script")
        );
        // A tool among the development packages doesn't make it a server.
        let tool = r#"{"devDependencies": {"express": "5"}, "scripts": {"dev": "vite"}}"#;
        assert_eq!(runs(&[("package.json", tool)]).0, None);
    }

    #[test]
    fn a_node_server_without_a_framework_is_known_by_its_script() {
        let of = |scripts: &str| runs(&[("package.json", &package("", scripts))]);
        for (scripts, command) in [
            (r#""start": "node server.js""#, "npm run start"),
            (
                r#""start": "node dist/index.js", "dev": "tsx watch src/index.ts""#,
                "npm run dev",
            ),
            (
                r#""dev": "webpack --watch", "start": "NODE_ENV=x node ."  "#,
                "npm run start",
            ),
        ] {
            assert_eq!(
                of(scripts),
                (Some(Driver::Node), Ok(command.into())),
                "{scripts}"
            );
        }
        // A bundler's, builds, tests, Node alone, and nothing.
        for scripts in [
            r#""dev": "vite""#,
            r#""dev": "node esbuild.config.mjs""#,
            r#""start": "node build.js""#,
            r#""start": "node --test server.js""#,
            r#""start": "tsx scripts/seed.ts""#,
            r#""test": "node test.js""#,
            r#""start": "node""#,
            "",
        ] {
            assert_eq!(of(scripts).0, None, "{scripts}");
        }
        // Another app's tools.
        let tools = package("", r#""dev": "node build.js""#);
        let files = [
            ("package.json", tools.as_str()),
            ("go.mod", "module x\n"),
            ("main.go", "package main\n"),
        ];
        assert_eq!(runs(&files), (Some(Driver::Go), Ok("go run .".into())));
    }

    /// npm and pnpm keep a workspace's lock file and most packages in its root (I-175).
    #[test]
    fn an_app_in_a_workspace_finds_its_packages_in_the_root() {
        let next = package(r#""next": "16""#, r#""dev": "next dev""#);
        let dir = project(&[
            (".git/HEAD", ""),
            ("pnpm-workspace.yaml", "packages: ['apps/*']\n"),
            ("pnpm-lock.yaml", ""),
            ("rust-toolchain.toml", "[toolchain]\nchannel = \"1.90\"\n"),
            ("apps/web/package.json", &next),
            ("apps/own/package.json", &next),
            ("apps/own/package-lock.json", "{}"),
            ("examples/demo/package.json", &next),
        ]);
        let web = dir.path().join("apps").join("web");
        let command = |folder: &Path| plan(folder).unwrap().command[0].clone();
        assert_eq!(command(&web), "pnpm");
        let planned = plan(&web).unwrap();
        assert_eq!(
            missing_packages(&web, &planned),
            Some(("pnpm install".to_owned(), dir.path().to_path_buf()))
        );
        let next_there = dir.path().join("node_modules").join("next");
        fs::create_dir_all(&next_there).unwrap();
        fs::write(next_there.join("package.json"), r#"{"version": "16.5.3"}"#).unwrap();
        assert_eq!(missing_packages(&web, &planned), None);
        assert_eq!(version(&web, Driver::Next).as_deref(), Some("16.5.3"));
        assert_eq!(
            wanted_version(&web, Driver::Rust),
            Some(("rust-toolchain.toml", "1.90".into()))
        );
        // What was agreed to before Kiln looked there.
        assert_eq!(plan_by_itself(&web).unwrap().command[0], "npm");
        // In the repository, and in none of the workspace's folders.
        let demo = dir.path().join("examples").join("demo");
        assert_eq!(
            missing_packages(&demo, &plan(&demo).unwrap()),
            Some(("npm install".to_owned(), demo.clone()))
        );
        // One with a lock file of its own isn't a member.
        let own = dir.path().join("apps").join("own");
        assert_eq!(command(&own), "npm");
        assert_eq!(
            missing_packages(&own, &plan(&own).unwrap()),
            Some(("npm install".to_owned(), own.clone()))
        );
        // What lies above the repository isn't its own.
        fs::create_dir(web.join(".git")).unwrap();
        assert_eq!(command(&web), "npm");
    }

    #[test]
    fn a_member_of_a_uv_workspace_runs_with_uv() {
        let dir = project(&[
            ("uv.lock", ""),
            (
                "pyproject.toml",
                "[tool.uv.workspace]\nmembers = [\"apps/*\"]\nexclude = [\"apps/old\"]\n",
            ),
            ("apps/api/main.py", "app = FastAPI()\n"),
            ("apps/old/main.py", "app = FastAPI()\n"),
        ]);
        let starts =
            |name: &str| plan(&dir.path().join("apps").join(name)).unwrap().command[0].clone();
        assert_eq!(starts("api"), "uv");
        assert_eq!(starts("old"), "python");
    }

    #[test]
    fn next_is_asked_whether_it_reloads_at_another_name() {
        let next = package(r#""next": "16""#, r#""dev": "next dev""#);
        let with = |version: &str, config: &str| {
            let installed = format!(r#"{{"version": "{version}"}}"#);
            let dir = project(&[
                ("package.json", &next),
                ("node_modules/next/package.json", &installed),
                ("next.config.ts", config),
            ]);
            next_refuses_reload(
                dir.path(),
                Driver::Next,
                &plan(dir.path()).unwrap(),
                "web.shop.test",
            )
        };
        let list = |names: &str| format!("export default {{ allowedDevOrigins: [{names}] }}");
        // Without a list: only since 16.2.
        assert!(with("16.5.3", "export default {}"));
        assert!(with("16.2.0", "// allowedDevOrigins: ['web.shop.test'],"));
        assert!(!with("16.1.7", "export default {}"));
        assert!(!with("15.5.9", "export default {}"));
        // With one, for whoever isn't in it.
        for names in ["'web.shop.test'", "'x.test', \"*.shop.test\",", "'**.test'"] {
            assert!(!with("16.5.3", &list(names)), "{names}");
        }
        for names in ["'192.168.1.5'", "", "'*.test'", "'shop.test'"] {
            assert!(with("16.5.3", &list(names)), "{names}");
            assert!(with("15.5.9", &list(names)), "{names}");
        }
        // Not to be read here.
        assert!(!with(
            "16.5.3",
            "export default { allowedDevOrigins: origins }"
        ));
        assert!(!with("16.5.3", &list("process.env.HOST")));
    }

    #[test]
    fn a_script_shows_what_it_runs_with_the_ones_npm_runs_around_it() {
        let text = package(
            r#""express": "5""#,
            r#""predev": "node gen.js", "dev": "node --watch server.js""#,
        );
        let dir = project(&[("package.json", &text)]);
        let plan = plan(dir.path()).unwrap();
        assert_eq!(
            plan.scripts,
            [
                ("predev".to_owned(), "node gen.js".to_owned()),
                ("dev".to_owned(), "node --watch server.js".to_owned())
            ]
        );
        assert_eq!(
            missing_packages(dir.path(), &plan),
            Some(("npm install".to_owned(), dir.path().to_path_buf()))
        );
        fs::create_dir(dir.path().join("node_modules")).unwrap();
        assert_eq!(missing_packages(dir.path(), &plan), None);
    }

    #[test]
    fn every_script_a_command_reaches_is_known_also_from_kiln_toml() {
        let text = package(
            "",
            r#""dev": "run-p dev:*", "dev:web": "node web.js", "dev:css": "npm run css", "css": "sass a b", "lint": "eslint""#,
        );
        for command in [
            "npm run dev",
            "pnpm dev",
            "yarn --silent dev",
            "node --run dev",
            "node --run=dev",
        ] {
            let toml = format!("[app]\ncommand = \"{command}\"\n");
            let dir = project(&[("package.json", &text), ("kiln.toml", &toml)]);
            let mut names: Vec<String> = plan(dir.path())
                .unwrap()
                .scripts
                .into_iter()
                .map(|(name, _)| name)
                .collect();
            names.sort();
            assert_eq!(names, ["css", "dev", "dev:css", "dev:web"], "{command}");
        }
        // Joined without a space, and another folder's.
        let joined = package(
            "",
            r#""dev": "(npm run build)&&npm run serve;true", "build": "b", "serve": "s""#,
        );
        let dir = project(&[
            ("package.json", &joined),
            (
                "kiln.toml",
                "[app]\ncommand = \"npm run dev -- --prefix x\"\n",
            ),
        ]);
        assert_eq!(plan(dir.path()).unwrap().scripts.len(), 3);
        for command in [
            "npm --prefix web run dev",
            "npm run --workspace=web dev",
            "npm run dev --workspace web",
            "npm run dev --prefix=web",
            "npm run dev -ws",
            "npm run dev --some-later-option",
            "pnpm --filter web dev",
            "pnpm -C web dev",
            "yarn workspace web dev",
        ] {
            let toml = format!("[app]\ncommand = \"{command}\"\n");
            let dir = project(&[("package.json", &text), ("kiln.toml", &toml)]);
            let why = plan(dir.path()).unwrap_err();
            assert!(why.contains("another folder's"), "{command}: {why}");
        }
        // No package.json, so no script; and one as Windows' editors may save it.
        let dir = project(&[("kiln.toml", "[app]\ncommand = \"bun server.ts\"\n")]);
        assert_eq!(plan(dir.path()).unwrap().scripts, []);
        let marked = format!("\u{feff}{text}");
        let dir = project(&[
            ("package.json", &marked),
            ("kiln.toml", "[app]\ncommand = \"npm run css\"\n"),
        ]);
        assert_eq!(plan(dir.path()).unwrap().scripts.len(), 1);
        let toml = "[app]\ncommand = \"node server.js\"\n";
        let dir = project(&[("package.json", &text), ("kiln.toml", toml)]);
        assert_eq!(plan(dir.path()).unwrap().scripts, []);
    }

    #[test]
    fn a_package_json_that_cant_be_read_is_no_reason_to_serve_the_files() {
        let broken = "<<<<<<< HEAD\n{\"dependencies\": {\"express\": \"5\"}}";
        let (kind, command) = runs(&[("package.json", broken)]);
        assert_eq!(kind, Some(Driver::Express));
        assert!(command.unwrap_err().contains("can't be read"));
        let dir = project(&[
            ("package.json", broken),
            ("kiln.toml", "[app]\ncommand = \"npm start\"\n"),
        ]);
        assert!(plan(dir.path()).unwrap_err().contains("can't be read"));
    }

    #[test]
    fn two_kinds_at_once_are_asked_about() {
        let next = package(r#""next": "16""#, r#""dev": "next dev""#);
        let files = [
            ("package.json", next.as_str()),
            ("go.mod", "module x\n"),
            ("main.go", "package main\n"),
        ];
        let why = runs(&files).1.unwrap_err();
        assert!(why.contains("next and go at once"), "{why}");
        // A front end's packages beside a Go app are no second app.
        let tools = r#"{"devDependencies": {"vite": "7"}}"#;
        assert_eq!(
            runs(&[("package.json", tools), files[1], files[2]]).1,
            Ok("go run .".into())
        );
    }

    #[test]
    fn kiln_toml_comes_first_and_a_broken_one_is_never_guessed_around() {
        let go = [("go.mod", "module x\n"), ("main.go", "package main\n")];
        let toml =
            "[app]\ncommand = \"air -c 'my air.toml'\"\nport = 8080\nenv = { LOG = \"debug\" }\n";
        let dir = project(&[go[0], go[1], ("kiln.toml", toml)]);
        let found = plan(dir.path()).unwrap();
        assert_eq!(found.command, ["air", "-c", "my air.toml"]);
        assert_eq!(found.port, Some(8080));
        assert_eq!(found.env["LOG"], "debug");
        assert!(found.from_file);
        // Its port and environment alone go with the usual command.
        let dir = project(&[go[0], go[1], ("kiln.toml", "[app]\nport = 8080\n")]);
        let found = plan(dir.path()).unwrap();
        assert_eq!(found.command, ["go", "run", "."]);
        assert_eq!((found.port, found.from_file), (Some(8080), false));
        let dir = project(&[go[0], go[1], ("kiln.toml", "[app\n")]);
        assert!(plan(dir.path()).unwrap_err().contains("kiln.toml"));
    }

    #[test]
    fn a_plain_servers_package_json_that_cant_be_read_is_none_either() {
        let broken = "{\n<<<<<<< HEAD\n  \"scripts\": {\n    \"start\": \"node server.js\"\n";
        let (kind, command) = runs(&[("package.json", broken)]);
        assert_eq!(kind, Some(Driver::Node));
        assert!(command.unwrap_err().contains("can't be read"));
        assert_eq!(
            runs(&[("package.json", "{\n\"start\": \"node build.js\"\n")]).0,
            None
        );
        // Latin-1 in a comment.
        let dir = project(&[]);
        fs::write(dir.path().join("main.py"), b"# gr\xfcn\napp = FastAPI()\n").unwrap();
        assert_eq!(recognise(dir.path()), Some(Driver::FastApi));
    }

    #[test]
    fn a_page_at_the_root_is_still_served_as_files() {
        assert_eq!(
            recognise(
                project(&[
                    ("index.html", ""),
                    ("go.mod", "module x\n"),
                    ("main.go", "package main\n")
                ])
                .path()
            ),
            None
        );
    }

    #[test]
    fn toolchains_are_read_from_the_projects_own_files() {
        let dir = project(&[
            ("go.mod", "module x\n\ngo 1.23\n\ntoolchain go1.24.1\n"),
            ("rust-toolchain.toml", "[toolchain]\nchannel = \"1.90\"\n"),
            (".python-version", "3.13\n"),
        ]);
        let wanted = |d| wanted_version(dir.path(), d);
        assert_eq!(wanted(Driver::Go), Some(("go.mod", "1.24.1".into())));
        assert_eq!(
            wanted(Driver::Rust),
            Some(("rust-toolchain.toml", "1.90".into()))
        );
        assert_eq!(
            wanted(Driver::Django),
            Some((".python-version", "3.13".into()))
        );
        assert_eq!(wanted(Driver::Next), None);
    }
}
