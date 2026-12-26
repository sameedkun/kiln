//! `kiln service define|definition|undefine` ([ADR 0110]): a program of the user's own as a kind of
//! service, from a file or from the app's form ([ADR 0115]).
//!
//! [ADR 0110]: ../../../docs/adr/0110-a-service-of-your-own.md
//! [ADR 0115]: ../../../docs/adr/0115-defining-a-service-in-the-app.md

use std::path::{Path, PathBuf};

use kiln_services::defined::Definition;

/// A definition is some lines; a file of another kind isn't read into memory.
const MOST: u64 = 64 * 1024;

/// Tells `kiln-services` where the definitions are. Before anything asks for a kind.
pub fn look() {
    if let Some(dir) = kiln_state::default_state_dir() {
        kiln_services::defined::look_in(dir.join("services"));
    }
}

fn folder() -> Result<&'static Path, String> {
    kiln_services::defined::folder().ok_or_else(|| "cannot determine Kiln's folder".into())
}

fn kept(kind: &str) -> Result<PathBuf, String> {
    Ok(folder()?.join(format!("{kind}.toml")))
}

/// The instances of `kind`, and the version each has.
fn instances(kind: &str) -> Result<Vec<(String, String)>, String> {
    Ok(crate::web::open_store()?
        .services()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|s| s.kind == kind)
        .map(|s| (s.name, s.version))
        .collect())
}

/// What Kiln keeps for a kind, whatever it says; `None` only when there is no such file.
fn now(file: &Path) -> Result<Option<String>, String> {
    match std::fs::read(file) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", file.display())),
    }
}

/// Where a definition comes from.
#[derive(Debug, Clone, Copy)]
pub enum From<'a> {
    /// A file, called after its service.
    File(&'a Path),
    /// The app's text, staged with kilnd, and what the service is called.
    Staged { token: &'a str, kind: &'a str },
}

fn read(from: From) -> Result<(Definition, String), String> {
    let (file, kind, said) = match from {
        From::File(file) => {
            let kind = file
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(".toml"))
                .ok_or(
                    "a definition is a .toml file called after its service, such as nats.toml",
                )?;
            (file.to_path_buf(), kind, format!("{}: ", file.display()))
        }
        From::Staged { token, kind } => (crate::config::staged_path(token)?, kind, String::new()),
    };
    let cannot = |e: std::io::Error| format!("cannot read {}: {e}", file.display());
    if std::fs::metadata(&file).map_err(cannot)?.len() > MOST {
        return Err(format!("{said}too big for a definition"));
    }
    let text = std::fs::read_to_string(&file).map_err(cannot)?;
    // Windows' own habit: a byte order mark in front.
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned();
    let read = Definition::read(kind, &text).map_err(|e| format!("{said}{e}"))?;
    Ok((read, text))
}

/// What a yes to `text` as `kind` is a yes to, where `old` is what Kiln has now.
fn digest(kind: &str, old: Option<&str>, text: &str) -> String {
    let all = serde_json::json!([kind, old, text]);
    kiln_pki::sha256_fingerprint(all.to_string().as_bytes()).replace(':', "")
}

/// What the file says now, beside what it said `before`: all of it, also what stays.
fn show_change(summary: &str, before: &[(String, String)], mut said: Vec<(String, String)>) {
    if said == before {
        // Only its comments, or how it is written: still a change to the file, and shown as one.
        said.push(("Its file".into(), "the same, written differently".into()));
    }
    let was = |what: &str| {
        before
            .iter()
            .find(|(w, _)| w == what)
            .map(|(_, v)| v.clone())
    };
    let gone: Vec<&(String, String)> = before
        .iter()
        .filter(|(what, _)| !said.iter().any(|(w, _)| w == what))
        .collect();
    if crate::out::json() {
        crate::out::preview(&kiln_ops::Preview {
            summary: summary.to_owned(),
            changes: said
                .iter()
                .map(|(what, now)| kiln_ops::Change {
                    target: what.clone(),
                    before: was(what),
                    after: Some(now.clone()),
                })
                .chain(gone.iter().map(|(what, was)| kiln_ops::Change {
                    target: what.clone(),
                    before: Some(was.clone()),
                    after: None,
                }))
                .collect(),
        });
    } else {
        say!("{summary}:");
        for (what, now) in &said {
            say!("  {what}: {now}");
            if let Some(was) = was(what).filter(|w| w != now) {
                say!("    was: {was}");
            }
        }
        for (what, was) in &gone {
            say!("  {what}: nothing any more");
            say!("    was: {was}");
        }
    }
}

/// What to do with it, once it is kept.
fn say_next(kind: &str, there: &[(String, String)]) {
    if there.is_empty() {
        say!("`kiln service add {kind}` runs one.");
    }
    for (name, _) in there {
        say!(
            "{name} goes on as it is; `kiln service restart {name}` starts it as the file says now, on the ports it has."
        );
    }
}

/// Whether `there` can be started again with `new`: Kiln knows only the version the file has.
fn fits(
    new: &Definition,
    before: Option<&Definition>,
    there: &[(String, String)],
) -> Result<(), String> {
    if there.is_empty() {
        return Ok(());
    }
    let names: Vec<&str> = there.iter().map(|(name, _)| name.as_str()).collect();
    if let Some((name, has)) = there.iter().find(|(_, v)| v != new.version()) {
        return Err(format!(
            "{name} runs version {has}, and couldn't be started again with {}: remove it first (its data stays), or give this one another name",
            new.version()
        ));
    }
    if before.is_some_and(|before| new.clashes_with(before)) {
        return Err(format!(
            "{} runs version {} with another program: remove it first (its data stays), or give this one another name",
            names.join(", "),
            new.version()
        ));
    }
    // Nothing to compare it with: what is there under that version has to be it.
    if before.is_none() && new.is_download() {
        for (name, version) in there {
            let store = crate::web::open_store()?;
            let dirs = crate::service::dirs_at(&crate::service::record_of(&store, name)?, version)?;
            if !new.installed(&dirs.bin) {
                return Err(format!(
                    "{name} may run version {version} of another program, as Kiln can't read what it was defined with: remove it first (its data stays), or give this one another name"
                ));
            }
        }
    }
    Ok(())
}

/// `kiln service define <file>`: keeps the definition, once the user has seen what it runs. `shown`:
/// what the question of a preview gave, without which `--confirmed` keeps nothing.
pub fn define(from: From, yes: bool, shown: Option<&str>) -> Result<(), String> {
    let used = || {
        // Read once more after the question, then not needed.
        if let From::Staged { token, .. } = from
            && let Ok(file) = crate::config::staged_path(token)
        {
            let _ = std::fs::remove_file(file);
        }
    };
    let (new, text) = read(from)?;
    let kind = new.kind().to_owned();
    // `kiln.toml` means one of Kiln's by it.
    let meant = crate::services_up::kind_of(&kind);
    if meant != kind {
        return Err(format!(
            "{kind} is another name for Kiln's {meant}: call yours something else"
        ));
    }
    let to = kept(&kind)?;
    let old = now(&to)?;
    if old.as_deref() == Some(text.as_str()) {
        say!("Kiln has {kind} as this file says: `kiln service add {kind}` runs one.");
        used();
        return Ok(());
    }
    let digest = digest(&kind, old.as_deref(), &text);
    let answered = crate::out::json() && crate::out::confirmed();
    if answered && shown != Some(digest.as_str()) {
        return Err(format!(
            "what {kind} would run isn't what was shown: look at it again, then keep it"
        ));
    }
    let before = old
        .as_deref()
        .and_then(|old| Definition::read(&kind, old).ok());
    let there = instances(&kind)?;
    fits(&new, before.as_ref(), &there)?;
    new.check_stop()?;
    let tld = crate::web::current_tld()?.to_string();
    let before = before.map(|d| d.describe(&tld)).unwrap_or_default();
    let what_for = match (&old, before.is_empty()) {
        (None, _) => "a service of your own",
        (Some(_), true) => "in place of a file that can't be read",
        (Some(_), false) => "changed",
    };
    show_change(
        &format!("{} ({kind}), {what_for}", new.name()),
        &before,
        new.describe(&tld),
    );
    if new.has_page()
        && let Some(taken) = crate::service::page_taken(&kind)?
    {
        say!("{taken}, so its page gets no name: `kiln proxy` gives it another.");
    }
    if let Some(program) = new.missing() {
        say!("There is no {program} now: it can't be added before there is.");
    }
    say!("It runs as you, with all you may do. Kiln knows of it only what this says.");
    let question = "Keep this service?";
    let agrees = || {
        if crate::out::json() {
            crate::out::confirm_with(question, &["--shown", &digest])
        } else {
            crate::apply::confirm(question)
        }
    };
    if !yes && !agrees() {
        say!("Nothing was changed.");
        return Ok(());
    }
    // Something else may have changed it while the question was open.
    if now(&to)? != old {
        return Err(format!(
            "Kiln's {kind} was changed while you were asked: look at it again"
        ));
    }
    crate::service::remember_pages(&kind)?;
    std::fs::create_dir_all(folder()?)
        .map_err(|e| format!("cannot write {}: {e}", to.display()))?;
    crate::config::write(&to, &text)?;
    used();
    say!("Kept as {}.", to.display());
    say_next(&kind, &there);
    Ok(())
}

/// The file Kiln keeps for `kind`.
fn found(kind: &str) -> Result<PathBuf, String> {
    // Only a name, as it becomes a file's; and in small letters, as Windows finds the file by any,
    // and what runs of it is known by its own.
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    if kind.is_empty() || !kind.chars().all(plain) {
        return Err(format!(
            "{kind:?} isn't a service's name: small letters, digits and '-'"
        ));
    }
    let file = kept(kind)?;
    if file.is_file() {
        Ok(file)
    } else {
        Err(format!("you have no service of your own called {kind}"))
    }
}

/// `kiln service definition <kind>`: the file as it is, and for the app what it says, or what is wrong
/// with it.
pub fn show(kind: &str) -> Result<(), String> {
    let file = found(kind)?;
    let cannot = |e: std::io::Error| format!("cannot read {}: {e}", file.display());
    if std::fs::metadata(&file).map_err(cannot)?.len() > MOST {
        return Err(format!("{} is too big for a definition", file.display()));
    }
    let text = now(&file)?.unwrap_or_default();
    if !crate::out::json() {
        say!("# {}", file.display());
        say!("{}", text.trim_end());
        return Ok(());
    }
    let read = Definition::read(kind, &text);
    crate::out::data(serde_json::json!({
        "kind": kind,
        "path": file,
        "text": text,
        "said": read.as_ref().ok().map(Definition::said),
        "wrong": read.as_ref().err(),
        "instances": instances(kind)?.into_iter().map(|(name, _)| name).collect::<Vec<_>>(),
    }));
    Ok(())
}

/// `kiln service undefine <kind>`: refused while one is there.
pub fn undefine(kind: &str, yes: bool) -> Result<(), String> {
    let file = found(kind)?;
    let there = instances(kind)?;
    if !there.is_empty() {
        return Err(format!(
            "{} still uses it: `kiln service remove` first",
            there
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let tld = crate::web::current_tld()?.to_string();
    // What it said, as it can't be brought back: a file that can't be read has only its place.
    let said = std::fs::read_to_string(&file)
        .ok()
        .and_then(|text| Some(Definition::read(kind, &text).ok()?.describe(&tld)))
        .unwrap_or_else(|| vec![(file.display().to_string(), "its file".into())]);
    if crate::out::json() {
        crate::out::preview(&kiln_ops::Preview {
            summary: format!("Forget the service {kind}"),
            changes: said
                .into_iter()
                .map(|(target, was)| kiln_ops::Change {
                    target,
                    before: Some(was),
                    after: None,
                })
                .collect(),
        });
    } else {
        for (what, was) in said {
            say!("  {what}: {was}");
        }
    }
    if !yes && !crate::apply::confirm(&format!("Delete {}?", file.display())) {
        say!("Nothing was changed.");
        return Ok(());
    }
    std::fs::remove_file(&file).map_err(|e| format!("cannot delete {}: {e}", file.display()))?;
    say!("Forgot {kind}. The program itself, if it was on this PC, is as it was.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(version: &str, args: &str) -> Definition {
        let program = if cfg!(windows) { r"C:\x.exe" } else { "/x" };
        let text = format!(
            "name = \"X\"\nversion = \"{version}\"\nprogram = '{program}'\nargs = [{args}]\n[ports]\nmain = 4222\n"
        );
        Definition::read("x", &text).unwrap()
    }

    #[test]
    fn one_that_runs_is_never_left_without_its_version() {
        let there = [("x-1".to_owned(), "1".to_owned())];
        let was = a("1", "");
        assert_eq!(fits(&a("1", "'-v'"), Some(&was), &there), Ok(()));
        assert_eq!(fits(&a("2", ""), Some(&was), &[]), Ok(()));
        // Also when what was there can't be read any more.
        for before in [Some(&was), None] {
            let why = fits(&a("2", ""), before, &there).unwrap_err();
            assert!(why.contains("x-1 runs version 1"), "{why}");
        }
    }

    #[test]
    fn a_kind_is_only_its_own_name() {
        // Windows would find x.toml by each of these.
        for name in ["X", "x.toml", "x ", "../x", "x\\y", ""] {
            assert!(found(name).unwrap_err().contains("small letters"), "{name}");
        }
    }

    #[test]
    fn a_file_that_isnt_text_is_there_all_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("x.toml");
        assert_eq!(now(&file), Ok(None));
        std::fs::write(&file, [0xff, 0xfe]).unwrap();
        assert!(now(&file).unwrap().is_some());
    }
}
