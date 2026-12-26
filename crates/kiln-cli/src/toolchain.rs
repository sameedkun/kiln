//! The program behind an app's command ([ADR 0102]): found as a terminal would find it, on the
//! PC as it is. Kiln installs no compilers; it says which one is missing and where to get it.
//!
//! [ADR 0102]: ../../../docs/adr/0102-sites-that-serve-themselves.md

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use kiln_sites::Driver;

/// A program to start: its file, what goes before the command's own arguments, and the `PATH`
/// it gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tool {
    pub program: PathBuf,
    /// npm is a script: Node runs it.
    pub before: Vec<String>,
    pub path: String,
}

/// Where each toolchain comes from, by the program a command names.
fn source_of(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "go" => ("Go", "https://go.dev/dl"),
        "cargo" | "rustc" | "rustup" => ("Rust", "https://rustup.rs"),
        "python" | "python3" | "py" | "pip" => ("Python", "https://www.python.org/downloads"),
        "uv" | "uvx" => ("uv", "https://docs.astral.sh/uv"),
        "node" | "npm" | "npx" => ("Node", "`kiln node install lts`, or https://nodejs.org"),
        "pnpm" => ("pnpm", "https://pnpm.io/installation"),
        "yarn" => ("Yarn", "https://yarnpkg.com"),
        "bun" => ("Bun", "https://bun.sh"),
        _ => return None,
    })
}

fn missing(name: &str) -> String {
    match source_of(name) {
        Some((what, from)) => format!(
            "{what} isn't on this PC (no {name} on its PATH). Kiln doesn't install it: get it from {from}, then start Kiln again so that it sees it"
        ),
        None => format!("no program called {name} on this PC's PATH"),
    }
}

/// The endings a program's file may have, in the order Windows tries them.
const ENDINGS: &[&str] = if cfg!(windows) {
    &[".exe", ".cmd", ".bat", ".com"]
} else {
    &[""]
};

/// `file`, or it with a program's ending.
fn program_at(file: &Path) -> Option<PathBuf> {
    let named = file.extension().is_some_and(|x| {
        let ending = format!(".{}", x.to_string_lossy().to_ascii_lowercase());
        ENDINGS.contains(&ending.as_str())
    });
    if (named || !cfg!(windows)) && file.is_file() {
        return Some(file.to_path_buf());
    }
    ENDINGS
        .iter()
        .map(|ending| {
            let mut with = file.as_os_str().to_owned();
            with.push(ending);
            PathBuf::from(with)
        })
        .find(|f| f.is_file())
}

/// The first `name` in `folders`. Only full paths count: an entry like `.` would find a program
/// in whatever folder Kiln happens to be in.
fn on_path(name: &str, folders: &[PathBuf]) -> Option<PathBuf> {
    folders
        .iter()
        .filter(|f| f.is_absolute())
        .find_map(|f| program_at(&f.join(name)))
}

/// Windows has a `python.exe` that only opens the Store, in the folder of the Store's own
/// programs. Whether this one runs says which it is.
fn only_opens_the_store(program: &Path) -> bool {
    let stores = program
        .to_string_lossy()
        .to_ascii_lowercase()
        .contains(r"\microsoft\windowsapps\");
    cfg!(windows) && stores && version_of(program, &[]).is_none()
}

/// The project's Node as Kiln picks it, if Kiln has one.
fn kilns_node(project: &Path) -> Option<kiln_node::InstalledNode> {
    let local = kiln_state::default_local_dir()?;
    let nodes = kiln_node::installed(&local.join(kiln_runtime::node::NODE_DIR));
    let default = crate::web::open_store()
        .ok()
        .and_then(|s| s.setting(kiln_runtime::node::DEFAULT_KEY).ok().flatten());
    kiln_runtime::node::node_for_dir(&nodes, default.as_deref(), project).node
}

/// The program `name` of a command run in `project`.
///
/// # Errors
/// It isn't there: what is missing, and where to get it.
pub fn find(name: &str, project: &Path) -> Result<Tool, String> {
    let mut folders: Vec<PathBuf> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    // The Node of Kiln's that its other commands use there, before the PC's.
    if let Some(node) = kilns_node(project)
        && let Some(bin) = node.node_exe().parent()
    {
        folders.insert(0, bin.to_path_buf());
    }
    find_in(name, project, folders)
}

fn find_in(name: &str, project: &Path, folders: Vec<PathBuf>) -> Result<Tool, String> {
    let program = if name.contains(['/', '\\']) {
        // One of the project's own, or a full path.
        let file: PathBuf = project.join(name).components().collect();
        program_at(&file).ok_or_else(|| format!("{} isn't there", file.display()))?
    } else {
        on_path(name, &folders)
            .filter(|p| !only_opens_the_store(p))
            .ok_or_else(|| missing(name))?
    };
    let (program, before) = npm_by_node(&program).unwrap_or((program, Vec::new()));
    let path: OsString = std::env::join_paths(folders).map_err(|e| e.to_string())?;
    Ok(Tool {
        program,
        before,
        path: path.to_string_lossy().into_owned(),
    })
}

/// npm's batch file, taken apart: the Node beside it with npm's own script.
fn npm_by_node(program: &Path) -> Option<(PathBuf, Vec<String>)> {
    let folder = program.parent()?;
    let script = match program.file_name()?.to_str()? {
        "npm.cmd" => "npm-cli.js",
        "npx.cmd" => "npx-cli.js",
        _ => return None,
    };
    let node = folder.join("node.exe");
    let script = folder
        .join("node_modules")
        .join("npm")
        .join("bin")
        .join(script);
    (node.is_file() && script.is_file())
        .then(|| (node, vec![script.to_string_lossy().into_owned()]))
}

/// How long a program gets to say its version.
const ANSWER: Duration = Duration::from_secs(10);

/// What a program answers to being asked its version, in one line. Asked away from the project,
/// whose files could make it fetch another version of itself first.
#[must_use]
pub fn version_of(program: &Path, before: &[String]) -> Option<String> {
    let go = program.file_stem().is_some_and(|s| s == "go");
    let mut command = Command::new(program);
    command
        .args(before)
        .arg(if go { "version" } else { "--version" })
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().ok()?;
    let deadline = Instant::now() + ANSWER;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let mut text = String::new();
    std::io::Read::read_to_string(&mut child.stdout.take()?, &mut text).ok()?;
    let line = text
        .lines()
        .find(|l| !l.trim().is_empty())?
        .trim()
        .to_owned();
    status.success().then_some(line)
}

impl Tool {
    /// Its version, in one line. npm is run by Node, and both are named: each has one of its own.
    #[must_use]
    pub fn version(&self) -> Option<String> {
        let version = version_of(&self.program, &self.before)?;
        let Some(script) = self.before.first() else {
            return Some(version);
        };
        let name = Path::new(script)
            .file_stem()
            .map(|s| s.to_string_lossy().trim_end_matches("-cli").to_owned())
            .unwrap_or_default();
        let node = version_of(&self.program, &[])?;
        Some(format!("Node {node}, with {name} {version}"))
    }
}

/// The first version number in a line: `3.13.2` in `Python 3.13.2`.
fn number_in(line: &str) -> Option<&str> {
    line.split_whitespace()
        .map(|w| w.trim_start_matches("go").trim_start_matches('v'))
        .find(|w| w.starts_with(|c: char| c.is_ascii_digit()))
}

/// Whether `found` is what the project's `file` asks for, or gets it by itself; else what to do.
#[must_use]
pub fn mismatch(
    driver: Driver,
    program: &Path,
    found: &str,
    (file, wanted): &(&'static str, String),
) -> Option<String> {
    match driver {
        // Go fetches the version go.mod names by itself, and so does rustup.
        Driver::Rust => {
            let rustup = program_at(&program.with_file_name("rustup")).is_some();
            (!rustup).then(|| {
                format!(
                    "{file} asks for {wanted}, which only rustup's cargo heeds, and this one isn't: https://rustup.rs"
                )
            })
        }
        Driver::Django | Driver::FastApi | Driver::Flask => {
            // uv heeds the file itself, and says its own version.
            let uv = program.file_stem().is_some_and(|s| s == "uv");
            let number = number_in(found)?;
            let same = number == wanted || number.starts_with(&format!("{wanted}."));
            let plain = wanted.starts_with(|c: char| c.is_ascii_digit());
            (!uv && plain && !same)
                .then(|| format!("{file} asks for Python {wanted}, and its Python is {number}"))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "").unwrap();
    }

    fn exe(name: &str) -> String {
        format!("{name}{}", std::env::consts::EXE_SUFFIX)
    }

    #[test]
    fn a_program_is_the_projects_own_or_the_first_on_path() {
        let dir = tempfile::tempdir().unwrap();
        let (one, two) = (dir.path().join("one"), dir.path().join("two"));
        let project = dir.path().join("shop");
        file(&two.join(exe("go")));
        file(&project.join(exe("go")));
        file(&project.join("bin").join(exe("web")));
        let folders = || vec![PathBuf::from("."), one.clone(), two.clone()];
        let found = find_in("go", &project, folders()).unwrap();
        assert_eq!(found.program, two.join(exe("go")));
        assert_eq!(found.before, Vec::<String>::new());
        // Before it once it is there; never one that lies in the project.
        file(&one.join(exe("go")));
        assert_eq!(
            find_in("go", &project, folders()).unwrap().program,
            one.join(exe("go"))
        );
        assert_eq!(
            find_in("./bin/web", &project, folders()).unwrap().program,
            project.join("bin").join(exe("web"))
        );
        assert!(find_in("web", &project, folders()).is_err());
    }

    #[test]
    fn a_missing_toolchain_is_named_with_where_to_get_it() {
        let dir = tempfile::tempdir().unwrap();
        let why = |name| find_in(name, dir.path(), Vec::new()).unwrap_err();
        assert!(why("go").contains("Go isn't on this PC") && why("go").contains("go.dev"));
        assert!(why("cargo").contains("https://rustup.rs"));
        assert!(why("npm").contains("kiln node install lts"));
        assert!(why("air").contains("no program called air"));
        assert!(why("./web").contains("isn't there"));
    }

    #[test]
    #[cfg(windows)]
    fn npm_is_run_by_the_node_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["npm.cmd", "node.exe"] {
            file(&dir.path().join(name));
        }
        let script = dir.path().join(r"node_modules\npm\bin\npm-cli.js");
        file(&script);
        let found = find_in("npm", dir.path(), vec![dir.path().to_path_buf()]).unwrap();
        assert_eq!(found.program, dir.path().join("node.exe"));
        assert_eq!(found.before, [script.to_string_lossy().into_owned()]);
    }

    #[test]
    fn a_projects_version_is_compared_where_nothing_fetches_it() {
        let says = |driver, program: &Path, found: &str, wanted: &str| {
            mismatch(driver, program, found, &("the file", wanted.to_owned()))
        };
        let dir = tempfile::tempdir().unwrap();
        let python = dir.path().join(exe("python"));
        assert_eq!(says(Driver::Flask, &python, "Python 3.13.2", "3.13"), None);
        let why = says(Driver::Flask, &python, "Python 3.12.1", "3.13").unwrap();
        assert!(why.contains("3.13") && why.contains("3.12.1"), "{why}");
        assert!(says(Driver::Flask, &python, "Python 3.1.0", "3.13").is_some());
        let uv = dir.path().join(exe("uv"));
        assert_eq!(says(Driver::Flask, &uv, "uv 0.9.1", "3.13"), None);
        let go = dir.path().join(exe("go"));
        assert_eq!(says(Driver::Go, &go, "go version go1.24", "1.26"), None);
        let cargo = dir.path().join(exe("cargo"));
        assert!(says(Driver::Rust, &cargo, "cargo 1.90.0", "1.91").is_some());
        file(&dir.path().join(exe("rustup")));
        assert_eq!(says(Driver::Rust, &cargo, "cargo 1.90.0", "1.91"), None);
    }
}
