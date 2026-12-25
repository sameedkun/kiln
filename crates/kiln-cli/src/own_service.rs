//! `kiln service define|undefine` ([ADR 0110]): a program of the user's own as a kind of service.
//!
//! [ADR 0110]: ../../../docs/adr/0110-a-service-of-your-own.md

use std::path::{Path, PathBuf};

use kiln_services::defined::{Definition, LOCAL};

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

/// The instances of `kind`.
fn instances(kind: &str) -> Result<Vec<String>, String> {
    Ok(crate::web::open_store()?
        .services()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|s| s.kind == kind)
        .map(|s| s.name)
        .collect())
}

fn read(file: &Path) -> Result<(Definition, String), String> {
    let cannot = |e: std::io::Error| format!("cannot read {}: {e}", file.display());
    if std::fs::metadata(file).map_err(cannot)?.len() > MOST {
        return Err(format!("{} is too big for a definition", file.display()));
    }
    let text = std::fs::read_to_string(file).map_err(cannot)?;
    let kind = file
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix(".toml"))
        .ok_or("a definition is a .toml file called after its service, such as nats.toml")?;
    // Windows' own habit: a byte order mark in front.
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned();
    let read = Definition::read(kind, &text).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok((read, text))
}

/// `kiln service define <file>`: keeps the definition, once the user has seen what it runs.
pub fn define(file: &Path, yes: bool) -> Result<(), String> {
    let (new, text) = read(file)?;
    let kind = new.kind().to_owned();
    // `kiln.toml` means one of Kiln's by it.
    let meant = crate::services_up::kind_of(&kind);
    if meant != kind {
        return Err(format!(
            "{kind} is another name for Kiln's {meant}: call the file something else"
        ));
    }
    let to = kept(&kind)?;
    let old = std::fs::read_to_string(&to).ok();
    if old.as_deref() == Some(text.as_str()) {
        say!("Kiln has {kind} as this file says: `kiln service add {kind}` runs one.");
        return Ok(());
    }
    let before = old.and_then(|old| Definition::read(&kind, &old).ok());
    let there = instances(&kind)?;
    if let Some(before) = &before
        && new.clashes_with(before)
        && !there.is_empty()
    {
        return Err(format!(
            "{} runs version {} with another program: give this one another `version`",
            there.join(", "),
            new.version()
        ));
    }
    let before = before.map(|d| d.describe()).unwrap_or_default();
    let summary = if before.is_empty() {
        format!("{} ({kind}), a service of your own", new.name())
    } else {
        format!("{} ({kind}), changed", new.name())
    };
    let said = new.describe();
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
            summary: summary.clone(),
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
        say!("It runs as you, with all you may do. Kiln knows of it only what the file says.");
    }
    if !yes && !crate::apply::confirm("Keep this service?") {
        say!("Nothing was changed.");
        return Ok(());
    }
    std::fs::create_dir_all(folder()?)
        .and_then(|()| std::fs::write(&to, &text))
        .map_err(|e| format!("cannot write {}: {e}", to.display()))?;
    say!("Kept as {}.", to.display());
    if there.is_empty() {
        say!("`kiln service add {kind}` runs one.");
    } else {
        for name in there {
            say!(
                "{name} goes on as it is; `kiln service restart {name}` starts it as the file says now."
            );
        }
        if new.version() != LOCAL {
            say!(
                "An instance stays on the version it was added with: `kiln service add {kind} --name …` runs {}.",
                new.version()
            );
        }
    }
    Ok(())
}

/// `kiln service undefine <kind>`: refused while one is there.
pub fn undefine(kind: &str, yes: bool) -> Result<(), String> {
    // Only a name, as it becomes a file's.
    if !kind.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(format!("{kind:?} isn't a service's name"));
    }
    let file = kept(kind)?;
    if !file.is_file() {
        return Err(format!("you have no service of your own called {kind}"));
    }
    let there = instances(kind)?;
    if !there.is_empty() {
        return Err(format!(
            "{} still uses it: `kiln service remove` first",
            there.join(", ")
        ));
    }
    if crate::out::json() {
        crate::out::preview(&kiln_ops::Preview {
            summary: format!("Forget the service {kind}"),
            changes: vec![kiln_ops::Change {
                target: file.display().to_string(),
                before: Some("its definition".into()),
                after: None,
            }],
        });
    }
    if !yes && !crate::apply::confirm(&format!("Delete {}?", file.display())) {
        say!("Nothing was changed.");
        return Ok(());
    }
    std::fs::remove_file(&file).map_err(|e| format!("cannot delete {}: {e}", file.display()))?;
    say!("Forgot {kind}. The program itself, if it was on this PC, is as it was.");
    Ok(())
}
