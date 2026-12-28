//! Data that was kept, run again ([ADR 0111]): `kiln service add <kind> --from-data <folder>`. What
//! `kiln uninstall --keep-data` copied to the home folder, or `kiln service remove` left.
//!
//! The folder itself is never run nor changed: the new service gets a copy.
//!
//! [ADR 0111]: ../../../docs/adr/0111-kept-data-runs-again.md

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kiln_services::{InstanceDirs, Release, ServiceProvider};
use kiln_state::StateStore;

/// Beside the folders `--keep-data` copies: which service each was. A mail or a Redis folder
/// doesn't say its version itself.
const LIST: &str = "kiln-services.json";

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Was {
    kind: String,
    version: String,
}

/// Writes down which service each folder in `kept` was.
pub fn note(store: &StateStore, kept: &Path) -> Result<(), String> {
    let all: BTreeMap<String, Was> = store
        .services()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|s| kept.join(&s.name).is_dir())
        .map(|s| {
            let was = Was {
                kind: s.kind,
                version: s.version,
            };
            (s.name, was)
        })
        .collect();
    let file = kept.join(LIST);
    let text = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
    std::fs::write(&file, text).map_err(|e| format!("cannot write {}: {e}", file.display()))
}

/// What the folder says of itself: its kind, and the version of the server that last wrote it.
fn read_folder(folder: &Path) -> Option<Was> {
    let text = |name: &str| std::fs::read_to_string(folder.join(name)).ok();
    let was = |kind: &str, version: &str| {
        // `11.8.3-MariaDB`, `8.4.10.0`: the numbers in front, three at most.
        let numbers = version.trim().split(['-', ' ']).next()?;
        let numbers: Vec<&str> = numbers.split('.').take(3).collect();
        let plain = numbers
            .iter()
            .all(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
        plain.then(|| Was {
            kind: kind.to_owned(),
            version: numbers.join("."),
        })
    };
    if let Some(version) = text("PG_VERSION") {
        return was("postgres", &version);
    }
    if folder.join("aria_log_control").is_file() {
        let version = text("mariadb_upgrade_info").or_else(|| text("mysql_upgrade_info"))?;
        return was("mariadb", &version);
    }
    if let Some(history) = text("mysql_upgrade_history") {
        let history: serde_json::Value = serde_json::from_str(&history).ok()?;
        let last = history["upgrade_history"].as_array()?.last()?.clone();
        let patch = last["update_history"]
            .as_array()
            .and_then(|all| all.last()?["version_with_update"].as_str());
        return was("mysql", patch.or(last["version"].as_str())?);
    }
    text("mysql_upgrade_info").and_then(|version| was("mysql", &version))
}

/// What `folder` was, by the list beside it or by itself.
fn was(folder: &Path) -> Option<Was> {
    let listed = || {
        let text = std::fs::read_to_string(folder.parent()?.join(LIST)).ok()?;
        let mut all: BTreeMap<String, Was> = serde_json::from_str(&text).ok()?;
        all.remove(folder.file_name()?.to_str()?)
    };
    // Its own word first: it may have been run elsewhere since.
    read_folder(folder).or_else(listed)
}

fn numbers(version: &str) -> Vec<u64> {
    version.split('.').map(|n| n.parse().unwrap_or(0)).collect()
}

/// Data to make a new service from.
#[derive(Debug)]
pub struct Kept {
    folder: PathBuf,
    /// The release that can run it.
    pub release: &'static Release,
}

/// Looks at `folder` for a new service of `provider`'s kind.
///
/// # Errors
/// Why it can't be run: another kind's, a version Kiln hasn't got, in use, or nothing Kiln can
/// tell.
pub fn look(
    store: &StateStore,
    provider: &dyn ServiceProvider,
    folder: &Path,
    version: Option<&str>,
) -> Result<Kept, String> {
    let kind = provider.kind();
    let folder = std::fs::canonicalize(folder)
        .map(crate::web::strip_verbatim)
        .map_err(|e| format!("cannot use {}: {e}", folder.display()))?;
    if let Some(inside) = kept_in(&folder) {
        return Err(format!(
            "{} has the data of more than one service: name one of its folders ({})",
            folder.display(),
            inside.join(", ")
        ));
    }
    if std::fs::read_dir(&folder).map_or(true, |mut d| d.next().is_none()) {
        return Err(format!("there is nothing in {}", folder.display()));
    }
    not_in_use(store, provider, &folder)?;

    let was = was(&folder);
    if let Some(was) = &was
        && was.kind != kind
    {
        return Err(format!(
            "{} is the data of {}: `kiln service add {} --from-data …`",
            folder.display(),
            crate::service::provider_of(&was.kind).map_or(was.kind.as_str(), |p| p.display_name()),
            was.kind
        ));
    }
    let ran = match (was, version) {
        (Some(was), _) => was.version,
        (None, Some(version)) if !provider.has_databases() => version.to_owned(),
        (None, None) if !provider.has_databases() => {
            return Err(format!(
                "Kiln can't tell which {} wrote {}: say it with --version",
                provider.display_name(),
                folder.display()
            ));
        }
        // A database's own folder says it.
        _ => {
            return Err(format!(
                "{} doesn't look like the data folder of a {}",
                folder.display(),
                provider.display_name()
            ));
        }
    };
    let release = fits(provider, &ran, version)?;
    Ok(Kept { folder, release })
}

/// The release of `provider` that can run what version `ran` wrote: of its series, and not older.
/// `asked` is what the user wants, if they said.
fn fits(
    provider: &dyn ServiceProvider,
    ran: &str,
    asked: Option<&str>,
) -> Result<&'static Release, String> {
    let name = provider.display_name();
    let series = provider.series(ran);
    let release = kiln_services::release_for_this_platform(
        provider,
        Some(asked.unwrap_or(&series)),
    )
    .or_else(|| kiln_services::release_for_this_platform(provider, asked))
    .filter(|r| provider.series(r.version) == series)
    .ok_or_else(|| {
        let mut has: Vec<String> = provider
            .releases()
            .iter()
            .map(|r| provider.series(r.version))
            .collect();
        has.dedup();
        format!(
            "it was written by {name} {ran}, and only {name} {series} runs it safely. Kiln has {}",
            has.join(", ")
        )
    })?;
    if numbers(release.version) < numbers(ran) && ran.split('.').count() > 1 {
        return Err(format!(
            "it was written by {name} {ran}, which is newer than the {} Kiln has: an older server could damage it",
            release.version
        ));
    }
    Ok(release)
}

/// The services' folders in what `--keep-data` made, if `folder` is that.
fn kept_in(folder: &Path) -> Option<Vec<String>> {
    let text = std::fs::read_to_string(folder.join(LIST)).ok()?;
    let all: BTreeMap<String, Was> = serde_json::from_str(&text).ok()?;
    Some(all.into_keys().collect())
}

/// A server's files while it runs are no copy of its data.
fn not_in_use(
    store: &StateStore,
    provider: &dyn ServiceProvider,
    folder: &Path,
) -> Result<(), String> {
    for record in store.services().map_err(|e| e.to_string())? {
        let dirs = crate::service::dirs_of(&record)?;
        let same = std::fs::canonicalize(&dirs.data)
            .is_ok_and(|d| crate::web::strip_verbatim(d) == *folder);
        if same && record.enabled {
            return Err(format!(
                "it is the data of {}, which runs: `kiln service stop {}` first",
                record.name, record.name
            ));
        }
    }
    let dirs = InstanceDirs {
        bin: PathBuf::new(),
        data: folder.to_path_buf(),
        log: PathBuf::new(),
        auth: None,
    };
    if provider.stopped(&dirs) {
        Ok(())
    } else {
        Err(format!(
            "a server is using {}, or didn't close it: stop it first, so that the copy is whole",
            folder.display()
        ))
    }
}

impl Kept {
    /// Copies the data, and its snapshots if they lie beside it, into a new service's folders.
    ///
    /// # Errors
    /// The copy isn't whole. What was made of it is the caller's to remove.
    pub fn copy_into(&self, dirs: &InstanceDirs) -> Result<(), String> {
        whole_copy(&self.folder, &dirs.data)?;
        let beside = |name: String| self.folder.parent().map(|p| p.join(name));
        let snapshots = self
            .folder
            .file_name()
            .and_then(|n| beside(format!("{} snapshots", n.to_string_lossy())))
            .filter(|s| s.is_dir());
        if let Some(snapshots) = snapshots {
            let to = dirs.instance().join("snapshots");
            // An earlier service of that name left its own: nothing is written over them.
            if to.exists() {
                say!(
                    "Its snapshots stay in {}: {} has others.",
                    snapshots.display(),
                    to.display()
                );
            } else {
                whole_copy(&snapshots, &to)?;
            }
        }
        Ok(())
    }

    /// Where it came from, for the last word.
    pub fn from(&self) -> &Path {
        &self.folder
    }
}

fn whole_copy(from: &Path, to: &Path) -> Result<(), String> {
    let size = crate::uninstall::dir_size(from);
    let copied = crate::uninstall::copy_dir(from, to)
        .map_err(|e| format!("cannot copy {} to {}: {e}", from.display(), to.display()))?;
    if copied == size {
        Ok(())
    } else {
        Err(format!(
            "copying {} gave {copied} bytes, not {size}",
            from.display()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            std::fs::write(dir.path().join(name), text).unwrap();
        }
        dir
    }

    fn is(kind: &str, version: &str) -> Was {
        Was {
            kind: kind.into(),
            version: version.into(),
        }
    }

    #[test]
    fn a_databases_folder_says_what_wrote_it() {
        let history = r#"{"file_format":"1","upgrade_history":[{"version":"8.4.2","initialize":true},
            {"version":"9.7.4","update_history":[{"version_with_update":"9.7.4.0"},{"version_with_update":"9.7.5.0"}]}]}"#;
        for (files, said) in [
            (
                vec![("mysql_upgrade_history", history)],
                Some(is("mysql", "9.7.5")),
            ),
            (
                vec![("mysql_upgrade_info", "8.0.36")],
                Some(is("mysql", "8.0.36")),
            ),
            (
                vec![
                    ("aria_log_control", ""),
                    ("mariadb_upgrade_info", "11.8.3-MariaDB\n"),
                ],
                Some(is("mariadb", "11.8.3")),
            ),
            (vec![("PG_VERSION", "17\n")], Some(is("postgres", "17"))),
            (vec![("aria_log_control", "")], None),
            (vec![("mysql_upgrade_history", "{")], None),
            (vec![("PG_VERSION", "../17")], None),
            (vec![("mailpit.db", "x")], None),
        ] {
            assert_eq!(read_folder(folder(&files).path()), said, "{files:?}");
        }
    }

    #[test]
    #[cfg_attr(target_os = "macos", ignore = "Kiln has no MySQL for macOS")]
    fn only_a_server_of_the_same_series_and_not_an_older_one_gets_it() {
        let mysql = kiln_services::provider("mysql").unwrap();
        let newest = kiln_services::release_for_this_platform(mysql, None).unwrap();
        let series = mysql.series(newest.version);
        assert_eq!(fits(mysql, newest.version, None).unwrap(), newest);
        assert_eq!(fits(mysql, &format!("{series}.0"), None).unwrap(), newest);
        let newer = fits(mysql, &format!("{series}.999"), None).unwrap_err();
        assert!(newer.contains("newer than"), "{newer}");
        for (ran, asked) in [
            ("5.7.44", None),
            ("8.0.36", None),
            ("8.0.36", Some(newest.version)),
        ] {
            let why = fits(mysql, ran, asked).unwrap_err();
            assert!(why.contains("only MySQL"), "{why}");
        }
        // PostgreSQL's folder names the major version only.
        let postgres = kiln_services::provider("postgres").unwrap();
        // Kiln has none for Linux.
        let Some(newest) = kiln_services::release_for_this_platform(postgres, None) else {
            return;
        };
        let major = postgres.series(newest.version);
        assert_eq!(fits(postgres, &major, None).unwrap(), newest);
        assert!(fits(postgres, "9.6", None).is_err());
    }

    #[test]
    #[cfg_attr(target_os = "macos", ignore = "Kiln has no MySQL for macOS")]
    fn a_folder_is_looked_at_before_anything_is_made() {
        let store = StateStore::open_in_memory().unwrap();
        let get = |kind: &str| kiln_services::provider(kind).unwrap();
        let mysql = get("mysql");
        let newest = kiln_services::release_for_this_platform(mysql, None).unwrap();
        let look = |kind: &str, folder: &Path, version: Option<&str>| {
            look(&store, get(kind), folder, version).map(|k| k.release.version)
        };

        let data = folder(&[("mysql_upgrade_info", newest.version)]);
        assert_eq!(look("mysql", data.path(), None), Ok(newest.version));
        assert!(
            look("postgres", data.path(), None)
                .unwrap_err()
                .contains("data of MySQL")
        );
        assert!(look("mailpit", data.path(), None).is_err());
        let empty = folder(&[]);
        assert!(
            look("mysql", empty.path(), None)
                .unwrap_err()
                .contains("nothing in")
        );
        let other = folder(&[("notes.txt", "x")]);
        let why = look("mysql", other.path(), Some(newest.version)).unwrap_err();
        assert!(why.contains("doesn't look like"), "{why}");
        assert!(look("mysql", &empty.path().join("none"), None).is_err());

        // One that can't say it itself: by the list beside it, or by the user.
        let mail = kiln_services::release_for_this_platform(get("mailpit"), None)
            .unwrap()
            .version;
        let kept = folder(&[]);
        let box_ = kept.path().join("mailpit-1");
        std::fs::create_dir(&box_).unwrap();
        std::fs::write(box_.join("mailpit.db"), "x").unwrap();
        assert!(
            look("mailpit", &box_, None)
                .unwrap_err()
                .contains("--version")
        );
        assert_eq!(look("mailpit", &box_, Some(mail)), Ok(mail));
        let list = format!(r#"{{"mailpit-1": {{"kind": "mailpit", "version": "{mail}"}}}}"#);
        std::fs::write(kept.path().join(LIST), list).unwrap();
        assert_eq!(look("mailpit", &box_, None), Ok(mail));
        let why = look("mailpit", kept.path(), None).unwrap_err();
        assert!(why.contains("mailpit-1"), "{why}");

        // A server that has it open.
        let open = folder(&[("PG_VERSION", "18"), ("postmaster.pid", "1")]);
        assert!(
            look("postgres", open.path(), None)
                .unwrap_err()
                .contains("is using")
        );
    }
}
