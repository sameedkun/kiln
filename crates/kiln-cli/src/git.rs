//! `kiln git branches|switch|trust` ([ADR 0075]): a site's Git branch switched, through the
//! user's own Git, and what the worktrees in [`crate::worktree`] need of it. Kiln never forces:
//! a tree with uncommitted changes isn't switched.
//!
//! [ADR 0075]: ../../../docs/adr/0075-git-branches-and-worktrees.md

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::json;

/// The user's Git: `git.exe` (or `git`) on `PATH`.
fn git_exe() -> Result<PathBuf, String> {
    let path = std::env::var("PATH").unwrap_or_default();
    let name = if cfg!(windows) { "git.exe" } else { "git" };
    let found = if cfg!(windows) {
        crate::apply::which_on(&path, "git")
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
    } else {
        crate::apply::which_on(&path, name)
    };
    found.ok_or_else(|| "Git isn't on PATH: install Git for Windows first".to_owned())
}

/// Runs Git in `dir` without a console window; its output, or its last lines as the error.
/// Paths over Windows' 260 characters are allowed, as `node_modules` in a worktree has them.
pub(crate) fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new(git_exe()?);
    command
        .args(["-c", "core.longpaths=true"])
        .args(args)
        .current_dir(dir);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let errors = String::from_utf8_lossy(&output.stderr);
        let lines: Vec<&str> = errors.lines().filter(|l| !l.trim().is_empty()).collect();
        Err(format!(
            "git {} failed: {}",
            args.first().unwrap_or(&""),
            lines[lines.len().saturating_sub(4)..].join(" ")
        ))
    }
}

/// Git's refusal of a folder another Windows account owns ("dubious ownership"), said plainly
/// with what fixes it (P4D-06).
pub(crate) fn ownership(error: String, project: &Path) -> String {
    if error.contains("dubious ownership") {
        format!(
            "dubious ownership: Git won't work in {} because another Windows account owns the folder (a guard since 2022). `kiln git trust` adds it to your Git's safe.directory list, as Git suggests.",
            project.display()
        )
    } else {
        error
    }
}

/// `kiln git trust <site>`: the site's folder added to the user's own Git config as a
/// `safe.directory`, which is what Git itself suggests for a folder another account owns.
/// It changes `~/.gitconfig`, so the app asks first. Nothing is added twice.
pub fn trust(name: &str) -> Result<(), String> {
    let (host, project) = site(name)?;
    let path = project.to_string_lossy().replace('\\', "/");
    let home = std::env::temp_dir();
    let listed = git(
        &home,
        &["config", "--global", "--get-all", "safe.directory"],
    )
    .unwrap_or_default();
    if listed.lines().any(|l| l.trim().eq_ignore_ascii_case(&path)) {
        say!("{path} is already a safe directory in your Git config.");
        return Ok(());
    }
    git(
        &home,
        &["config", "--global", "--add", "safe.directory", &path],
    )?;
    say!("Your Git now trusts {path} ({host}): Kiln's Git section works there.");
    Ok(())
}

/// A branch name Kiln passes to Git: not an option, and one Git itself accepts.
pub(crate) fn check_branch(dir: &Path, branch: &str) -> Result<(), String> {
    if branch.is_empty() || branch.starts_with('-') || branch.chars().any(char::is_whitespace) {
        return Err(format!("{branch:?} isn't a branch name"));
    }
    git(dir, &["check-ref-format", "--branch", branch])
        .map(|_| ())
        .map_err(|_| format!("{branch:?} isn't a branch name Git accepts"))
}

/// A branch as a site label: `feature/Checkout-2` is `feature-checkout-2`.
#[must_use]
pub fn slug(branch: &str) -> String {
    let mut out = String::new();
    for c in branch.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-');
    out.chars()
        .take(40)
        .collect::<String>()
        .trim_end_matches('-')
        .to_owned()
}

/// A served site's host and folder, by its name.
pub(crate) fn site(name: &str) -> Result<(String, PathBuf), String> {
    let store = crate::web::open_store()?;
    let tld = kiln_runtime::tld(&store).map_err(|e| e.to_string())?;
    let host = crate::web::host_name_under(name, &tld)?.as_str().to_owned();
    crate::web::resolved(&store)?
        .sites
        .iter()
        .find(|s| s.host.as_str() == host && s.alias_of.is_none())
        .map(|s| (host.clone(), s.project.clone()))
        .ok_or_else(|| format!("Kiln doesn't serve {host}"))
}

/// Whether the tree has changes Git would carry or lose: anything but ignored files.
pub(crate) fn dirty(dir: &Path) -> Result<bool, String> {
    Ok(!git(dir, &["status", "--porcelain"])?.trim().is_empty())
}

/// Whether two paths are one folder, however each is spelled.
pub(crate) fn same_folder(a: &Path, b: &Path) -> bool {
    let full = |p: &Path| {
        std::fs::canonicalize(p)
            .ok()
            .map(crate::web::strip_verbatim)
    };
    full(a).is_some() && full(a) == full(b)
}

/// The worktrees of the repository at `dir`, the main one first: (path, branch or None when
/// detached).
pub(crate) fn worktrees(dir: &Path) -> Result<Vec<(PathBuf, Option<String>)>, String> {
    let text = git(dir, &["worktree", "list", "--porcelain"])?;
    let mut all = Vec::new();
    let mut path: Option<PathBuf> = None;
    let mut branch: Option<String> = None;
    for line in text.lines().chain(std::iter::once("")) {
        if let Some(p) = line.strip_prefix("worktree ") {
            path = Some(PathBuf::from(p));
        } else if let Some(b) = line.strip_prefix("branch ") {
            branch = Some(b.trim_start_matches("refs/heads/").to_owned());
        } else if line.is_empty()
            && let Some(p) = path.take()
        {
            all.push((p, branch.take()));
        }
    }
    Ok(all)
}

/// `kiln git branches <site>`: its branch, the local ones, whether it has uncommitted changes,
/// and its worktrees with the sites that serve them.
pub fn branches(name: &str) -> Result<(), String> {
    let (host, project) = site(name)?;
    let current = git(&project, &["branch", "--show-current"])
        .map_err(|e| ownership(e, &project))?
        .trim()
        .to_owned();
    let all: Vec<String> = git(
        &project,
        &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
    )?
    .lines()
    .map(str::to_owned)
    .collect();
    let dirty = dirty(&project)?;
    let store = crate::web::open_store()?;
    let served = crate::web::resolved(&store)?;
    let trees: Vec<_> = worktrees(&project)?
        .into_iter()
        .filter(|(path, _)| !same_folder(path, &project))
        .map(|(path, branch)| {
            let site = served
                .sites
                .iter()
                .find(|s| same_folder(&s.project, &path))
                .map(|s| s.host.as_str().to_owned());
            let own = crate::worktree_db::record_for(&store, &path).map(|r| r.database);
            json!({
                "path": path,
                "branch": branch,
                "host": site,
                // The database Kiln made for it, if any (ADR 0098).
                "database": own.map(|d| d.to_json()),
            })
        })
        .collect();
    if crate::out::json() {
        // The database a worktree would share, or why it can't have one of its own.
        let database = std::fs::read_to_string(project.join(".env"))
            .map_err(|_| "it has no .env".to_owned())
            .and_then(|env| crate::worktree_db::of_project(&store, &project, &env));
        let why = database.as_ref().err().cloned();
        crate::out::data(json!({
            "host": host,
            "current": current,
            "branches": all,
            "dirty": dirty,
            "worktrees": trees,
            "database": database.ok().map(|d| d.to_json()),
            "shared_only": why,
        }));
        return Ok(());
    }
    say!(
        "{host}: on {}{}",
        if current.is_empty() {
            "a detached HEAD"
        } else {
            &current
        },
        if dirty {
            ", with uncommitted changes"
        } else {
            ""
        }
    );
    for b in &all {
        say!("  {}{b}", if *b == current { "* " } else { "  " });
    }
    for t in &trees {
        let own = t["database"]["name"]
            .as_str()
            .map(|n| format!(", its own database {n}"));
        say!(
            "  worktree {} ({}{})",
            t["path"].as_str().unwrap_or_default(),
            t["host"].as_str().unwrap_or("not served"),
            own.unwrap_or_default()
        );
    }
    Ok(())
}

/// `kiln git switch <site> <branch>`: only on a clean tree; the site serves that branch next.
pub fn switch(name: &str, branch: &str) -> Result<(), String> {
    let (host, project) = site(name)?;
    check_branch(&project, branch)?;
    if dirty(&project)? {
        return Err(format!(
            "{} has uncommitted changes: commit or stash them first; Kiln doesn't switch over them",
            project.display()
        ));
    }
    // Another branch's migrations may not match the database (ADR 0086).
    crate::snapshot::before(&project, crate::snapshot::Reason::BeforeSwitch);
    git(&project, &["switch", branch])?;
    say!("{host} is on {branch} now.");
    Ok(())
}

/// The folder a worktree of `project` for `branch` goes in: beside it, `<project>-<slug>`.
#[must_use]
pub(crate) fn worktree_folder(project: &Path, branch: &str) -> PathBuf {
    let name = project
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    project.with_file_name(format!("{name}-{}", slug(branch)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branches_become_site_labels() {
        assert_eq!(slug("feature/Checkout-2"), "feature-checkout-2");
        assert_eq!(slug("--x__y--"), "x-y");
        assert_eq!(slug(&"a".repeat(60)).len(), 40);
    }

    #[test]
    fn a_worktree_goes_beside_its_project() {
        let project = Path::new("/code/shop");
        assert_eq!(
            worktree_folder(project, "feature/checkout"),
            Path::new("/code/shop-feature-checkout")
        );
    }

    /// With real Git, where there is one (CI's runners have it): a repository's worktrees are
    /// read back, and a change makes the tree "dirty".
    #[test]
    fn worktrees_and_changes_are_read_from_real_git() {
        if git_exe().is_err() {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("shop");
        std::fs::create_dir_all(&repo).unwrap();
        let run = |args: &[&str]| git(&repo, args).unwrap();
        run(&["init", "-q", "-b", "main"]);
        run(&["config", "user.email", "ci@kiln.invalid"]);
        run(&["config", "user.name", "Kiln CI"]);
        std::fs::write(repo.join("a.txt"), "a").unwrap();
        run(&["add", "a.txt"]);
        run(&["commit", "-q", "-m", "first"]);
        assert!(!dirty(&repo).unwrap());
        assert!(check_branch(&repo, "feature/x").is_ok());
        assert!(check_branch(&repo, "-x").is_err());
        assert!(check_branch(&repo, "a..b").is_err());
        let folder = worktree_folder(&repo, "feature/x");
        run(&[
            "worktree",
            "add",
            "-q",
            "-b",
            "feature/x",
            &folder.to_string_lossy(),
        ]);
        let trees = worktrees(&repo).unwrap();
        assert_eq!(trees.len(), 2);
        assert_eq!(trees[1].1.as_deref(), Some("feature/x"));
        std::fs::write(repo.join("a.txt"), "changed").unwrap();
        assert!(dirty(&repo).unwrap());
    }
}
