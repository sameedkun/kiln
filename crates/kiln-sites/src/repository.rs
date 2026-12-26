//! The apps in one repository ([ADR 0112]): the members of its workspaces and the folders where
//! apps usually are, as far as each plainly is one. Everything here reads files, and nothing is
//! kept: each app becomes a site like any other.
//!
//! [ADR 0112]: ../../../docs/adr/0112-several-apps-in-one-repository.md

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use yaml_rust2::YamlLoader;

use crate::app;
use crate::driver::{Driver, detect_with_file};

/// An app in a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub folder: PathBuf,
    /// Its folder from the root, with `/`; empty for the root itself.
    pub path: String,
    pub driver: Driver,
}

/// What a repository holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Repository {
    /// Sorted by their folders, the root first.
    pub apps: Vec<Found>,
    /// Folders with a front end's own dev server, and the command that would make each an app.
    pub unsure: Vec<(String, String)>,
    /// Workspace members written in a way that isn't followed.
    pub skipped: Vec<String>,
}

/// Folders of tools and packages, never of apps.
const NEVER: &[&str] = &["node_modules", "vendor", "target", "dist", "build"];

/// Whether `folder` is an app to serve: one that serves itself, or a PHP project. A folder with
/// only an `index.php` isn't: a project's own `public` is one.
fn kind(folder: &Path) -> Option<Driver> {
    let driver = detect_with_file(folder);
    let plain = matches!(driver, Driver::Php | Driver::PhpPublic | Driver::PhpWeb);
    let counts = driver != Driver::Static && (!plain || folder.join("composer.json").is_file());
    counts.then_some(driver)
}

/// The names of the folders in `folder` an app could be in, sorted.
fn subfolders(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| !n.starts_with('.') && !NEVER.contains(&n.as_str()))
        .collect();
    names.sort();
    names
}

/// `./apps/web/` as `apps/web`; `None` for a path that leads out of the repository.
fn inside(member: &str) -> Option<String> {
    let mut parts = Vec::new();
    for part in Path::new(member).components() {
        match part {
            Component::CurDir => {}
            Component::Normal(name) => parts.push(name.to_str()?),
            _ => return None,
        }
    }
    Some(parts.join("/"))
}

/// The members of npm's or pnpm's workspace in `root`, as written.
pub(crate) fn node_members(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    if let Some(package) = app::package_json(root) {
        let listed = package["workspaces"]
            .as_array()
            .or_else(|| package["workspaces"]["packages"].as_array());
        let text = |v: &serde_json::Value| v.as_str().map(str::to_owned);
        found.extend(listed.into_iter().flatten().filter_map(text));
    }
    let pnpm = std::fs::read_to_string(root.join("pnpm-workspace.yaml")).ok();
    if let Some(docs) = pnpm.and_then(|text| YamlLoader::load_from_str(&text).ok())
        && let Some(doc) = docs.first()
    {
        let listed = doc["packages"].as_vec().into_iter().flatten();
        found.extend(listed.filter_map(|v| v.as_str().map(str::to_owned)));
    }
    found
}

/// The members every workspace of a repository names, as written: also Cargo's and Go's.
fn members(root: &Path) -> Vec<String> {
    let mut found = node_members(root);
    let read = |file: &str| std::fs::read_to_string(root.join(file)).ok();
    if let Some(cargo) = read("Cargo.toml").and_then(|text| text.parse::<toml::Table>().ok()) {
        let listed = cargo.get("workspace").and_then(|w| w.get("members"));
        let listed = listed.and_then(toml::Value::as_array).into_iter().flatten();
        found.extend(listed.filter_map(|v| v.as_str().map(str::to_owned)));
    }
    // `use ./api`, or one to a line in `use ( … )`.
    let mut listing = false;
    for line in read("go.work").unwrap_or_default().lines() {
        let line = line.split("//").next().unwrap_or_default().trim();
        let one = line.strip_prefix("use").map(str::trim);
        if one == Some("(") {
            listing = true;
        } else if line == ")" {
            listing = false;
        } else if let Some(one) = one.filter(|_| !listing).or(listing.then_some(line))
            && !one.is_empty()
        {
            found.push(one.trim_matches('"').to_owned());
        }
    }
    found
}

/// Whether `folder` is one of `members` of the workspace in `root`: patterns with `*` in a name, `**`
/// for any folders, and `!` for those left out. One with anything else in it matches nothing.
pub(crate) fn is_member(root: &Path, folder: &Path, members: &[String]) -> bool {
    let Ok(inner) = folder.strip_prefix(root) else {
        return false;
    };
    let names: Vec<String> = inner
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    // One left out in a way that can't be read here might be this one.
    let known = |pattern: &str| {
        !pattern.contains(['{', '[', '?', '('])
            && pattern
                .split('/')
                .all(|part| part == "**" || part.matches('*').count() < 2)
    };
    let mut left_out = members.iter().filter_map(|m| m.strip_prefix('!'));
    if left_out.clone().any(|m| !known(m)) {
        return false;
    }
    let matches = |pattern: &str| {
        inside(pattern).is_some_and(|p| {
            let parts: Vec<&str> = p.split('/').collect();
            fits(&parts, &names)
        })
    };
    members.iter().any(|m| !m.starts_with('!') && matches(m)) && !left_out.any(matches)
}

fn fits(pattern: &[&str], names: &[&str]) -> bool {
    match (pattern.split_first(), names.split_first()) {
        (None, None) => true,
        (Some((&"**", rest)), _) => (0..=names.len()).any(|n| fits(rest, &names[n..])),
        (Some((part, rest)), Some((name, names))) => name_fits(part, name) && fits(rest, names),
        _ => false,
    }
}

/// `app-*` for `app-web`: at most one `*`.
fn name_fits(pattern: &str, name: &str) -> bool {
    let same = |a: &str, b: &str| {
        if cfg!(windows) {
            a.eq_ignore_ascii_case(b)
        } else {
            a == b
        }
    };
    match pattern.split_once('*') {
        None => same(pattern, name),
        Some((start, end)) => {
            let long = name.len() >= start.len() + end.len();
            long && name.get(..start.len()).is_some_and(|s| same(s, start))
                && name
                    .get(name.len() - end.len()..)
                    .is_some_and(|e| same(e, end))
        }
    }
}

/// `path` as the file system has it: one spelling, and where a link leads. Without Windows' `\\?\`.
fn real(path: &Path) -> Option<PathBuf> {
    let real = std::fs::canonicalize(path).ok()?;
    let text = real.to_str()?;
    Some(match text.strip_prefix(r"\\?\") {
        Some(plain) if !plain.starts_with("UNC") => PathBuf::from(plain),
        _ => real,
    })
}

/// The folders to look at, and the members that aren't followed: only a folder, and all folders
/// in one (`apps/*`), are.
fn places(root: &Path) -> (BTreeSet<String>, Vec<String>) {
    let mut found: BTreeSet<String> = subfolders(root).into_iter().collect();
    let mut skipped = Vec::new();
    let all_in = |folder: &str| -> Vec<String> {
        subfolders(&root.join(folder))
            .into_iter()
            .map(|name| format!("{folder}/{name}"))
            .collect()
    };
    for usual in ["apps", "services"] {
        found.extend(all_in(usual));
    }
    // One that is left out again (`!apps/old`) is only shown: the user is asked.
    // The root's own folders (`*`) are looked at anyway.
    let followed = |m: &&String| !m.starts_with('!') && !matches!(m.as_str(), "*" | "./*");
    for member in members(root).iter().filter(followed) {
        let (folder, all) = member
            .strip_suffix("/*")
            .map_or((member.as_str(), false), |folder| (folder, true));
        match inside(folder).filter(|f| !f.contains(['*', '?', '[', '{'])) {
            Some(folder) if all && !folder.is_empty() => found.extend(all_in(&folder)),
            Some(folder) if !folder.is_empty() => {
                found.insert(folder);
            }
            // The root itself is looked at anyway.
            Some(_) => {}
            None => skipped.push(member.clone()),
        }
    }
    (found, skipped)
}

/// The apps in the repository at `root`.
#[must_use]
pub fn look(root: &Path) -> Repository {
    let root = &real(root).unwrap_or_else(|| root.to_path_buf());
    let (places, skipped) = places(root);
    let mut found = Repository {
        skipped,
        ..Repository::default()
    };
    if let Some(driver) = kind(root) {
        found.apps.push(Found {
            folder: root.clone(),
            path: String::new(),
            driver,
        });
    }
    // Each once, whatever its case and by whichever link; one that leads out of the repository isn't
    // the repository's.
    let folders: BTreeSet<PathBuf> = places
        .iter()
        .filter_map(|path| real(&root.join(path)))
        .filter(|folder| folder != root)
        .collect();
    for folder in folders {
        let Ok(inner) = folder.strip_prefix(root) else {
            continue;
        };
        let path = inner.to_string_lossy().replace('\\', "/");
        if let Some(driver) = kind(&folder) {
            found.apps.push(Found {
                folder,
                path,
                driver,
            });
        } else if let Some(command) = app::dev_server(&folder) {
            found.unsure.push((path, command));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn repository(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (file, text) in files {
            let path = dir.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        dir
    }

    /// Each app's folder and kind.
    fn apps(files: &[(&str, &str)]) -> Vec<(String, &'static str)> {
        let dir = repository(files);
        look(dir.path())
            .apps
            .into_iter()
            .map(|a| (a.path, a.driver.name()))
            .collect()
    }

    fn is(path: &str, kind: &'static str) -> (String, &'static str) {
        (path.to_owned(), kind)
    }

    const NEXT: &str = r#"{"dependencies": {"next": "16"}, "scripts": {"dev": "next dev"}}"#;
    const LIBRARY: &str = r#"{"name": "ui", "main": "index.js"}"#;

    #[test]
    fn a_laravel_api_and_a_next_app_are_two_apps_and_a_library_is_none() {
        let files = [
            (
                "package.json",
                r#"{"workspaces": ["apps/*", "packages/*"]}"#,
            ),
            ("apps/api/artisan", ""),
            ("apps/api/public/index.php", ""),
            ("apps/web/package.json", NEXT),
            ("packages/ui/package.json", LIBRARY),
            ("node_modules/next/package.json", NEXT),
        ];
        let both = [is("apps/api", "laravel"), is("apps/web", "next")];
        assert_eq!(apps(&files), both);
        // The same without a workspace: that is where apps usually are.
        assert_eq!(apps(&files[1..]), both);
    }

    #[test]
    fn a_root_that_is_an_app_comes_with_the_ones_beside_it() {
        let files = [
            ("artisan", ""),
            ("public/index.php", ""),
            ("frontend/package.json", NEXT),
            ("docs/index.html", ""),
        ];
        // Its own `public` folder isn't a second app.
        assert_eq!(apps(&files), [is("", "laravel"), is("frontend", "next")]);
    }

    #[test]
    fn every_kind_of_workspace_names_its_members() {
        let program = ("fn main() {}", "[package]\nname = \"x\"\n");
        assert_eq!(
            apps(&[
                (
                    "Cargo.toml",
                    "[workspace]\nmembers = [\"crates/*\", \"tool\"]\n"
                ),
                ("crates/web/Cargo.toml", program.1),
                ("crates/web/src/main.rs", program.0),
                ("crates/core/Cargo.toml", program.1),
                ("crates/core/src/lib.rs", ""),
            ]),
            [is("crates/web", "rust")]
        );
        assert_eq!(
            apps(&[
                (
                    "pnpm-workspace.yaml",
                    "packages:\n  - 'sites/*'\n  - '!sites/old'\n"
                ),
                ("sites/shop/package.json", NEXT),
            ]),
            [is("sites/shop", "next")]
        );
        let go = "package main\n";
        assert_eq!(
            apps(&[
                (
                    "go.work",
                    "go 1.24\n\nuse ./cmd/one // first\nuse (\n\t./cmd/two\n\t./lib\n)\n"
                ),
                ("cmd/one/go.mod", "module one\n"),
                ("cmd/one/main.go", go),
                ("cmd/two/go.mod", "module two\n"),
                ("cmd/two/main.go", go),
                ("lib/go.mod", "module lib\n"),
            ]),
            [is("cmd/one", "go"), is("cmd/two", "go")]
        );
    }

    #[test]
    fn what_isnt_followed_or_cant_be_told_is_said() {
        let dir = repository(&[
            (
                "package.json",
                r#"{"workspaces": {"packages": ["./apps/web/", "packages/**", "../other", "*"]}}"#,
            ),
            ("apps/web/package.json", NEXT),
            ("apps/admin/index.html", ""),
            (
                "apps/admin/package.json",
                r#"{"devDependencies": {"vite": "8"}, "scripts": {"dev": "vite"}}"#,
            ),
        ]);
        let found = look(dir.path());
        assert_eq!(found.apps.len(), 1);
        assert_eq!(found.skipped, ["packages/**", "../other"]);
        assert_eq!(
            found.unsure,
            [(
                "apps/admin".to_owned(),
                "npm run dev -- --host 127.0.0.1 --port {port}".to_owned()
            )]
        );
    }

    #[test]
    #[cfg(windows)]
    fn an_app_is_found_once_whatever_the_case_it_is_named_in() {
        let files = [
            ("package.json", r#"{"workspaces": ["APPS/*", "apps/Web"]}"#),
            ("Apps/web/package.json", NEXT),
        ];
        assert_eq!(apps(&files), [is("Apps/web", "next")]);
    }

    #[test]
    fn a_member_is_told_by_its_workspaces_patterns() {
        let root = Path::new("/repo");
        let is = |patterns: &[&str], folder: &str| {
            let members: Vec<String> = patterns.iter().map(|p| (*p).to_owned()).collect();
            is_member(root, &root.join(folder), &members)
        };
        assert!(is(&["apps/*"], "apps/web"));
        assert!(is(&["./apps/web/"], "apps/web"));
        assert!(is(&["**"], "a/b/c") && is(&["packages/**"], "packages/a/b"));
        assert!(is(&["*-app"], "web-app") && !is(&["*-app"], "web"));
        assert!(!is(&["apps/*"], "apps/web/demo"));
        assert!(!is(&["packages/*"], "examples/demo"));
        assert!(!is(&["apps/*", "!apps/old"], "apps/old"));
        assert!(!is(&["apps/{web,api}"], "apps/web"));
        assert!(!is(&["apps/*", "!apps/{old,demo}"], "apps/old"));
        assert!(is(&["apps/*", "!**/test/**"], "apps/web"));
        assert!(!is(&[], "apps/web"));
        assert!(!is_member(
            root,
            Path::new("/other/apps/web"),
            &["**".into()]
        ));
    }

    #[test]
    fn a_folder_that_is_no_repository_has_no_apps() {
        assert_eq!(apps(&[("readme.md", ""), ("index.html", "")]), []);
    }
}
