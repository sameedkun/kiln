//! Which PHP runs what ([ADR 0016]): the default version, per-site pins, and the version for a
//! folder (what the `php` / `composer` shims and `kiln which` use).
//!
//! [ADR 0016]: ../../../docs/adr/0016-per-site-php-and-shims.md

use std::collections::BTreeMap;
use std::path::Path;

use kiln_core::Tld;
use kiln_sites::{Link, Resolved, Site};
use kiln_state::{PhpRecord, StateError, StateStore};

pub mod node;
pub mod shim;

/// The `php.default` setting: the version that serves sites without a pin.
pub const DEFAULT_KEY: &str = "php.default";

/// The `tld` setting: the development TLD, chosen at `kiln ca init` ([ADR 0033]).
///
/// [ADR 0033]: ../../../docs/adr/0033-configurable-tld.md
pub const TLD_KEY: &str = "tld";

/// The `sites.domains` setting: the extra names Kiln keeps for each site, as JSON
/// (`{"shop.test": ["admin.shop.test"]}`, [ADR 0083]).
///
/// [ADR 0083]: ../../../docs/adr/0083-extra-site-names.md
pub const DOMAINS_KEY: &str = "sites.domains";

/// Every site's extra names, by its host. A setting Kiln can't read counts as none.
#[must_use]
pub fn domains(store: &StateStore) -> BTreeMap<String, Vec<String>> {
    store
        .setting(DOMAINS_KEY)
        .ok()
        .flatten()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// The development TLD sites are served under: the recorded one, else `test`. A setting Kiln
/// can't read (edited by hand) falls back to `test` rather than stopping every command.
pub fn tld(store: &StateStore) -> Result<Tld, StateError> {
    Ok(store
        .setting(TLD_KEY)?
        .and_then(|t| Tld::recorded(&t).ok())
        .unwrap_or_default())
}

/// Every site: links plus parked subfolders, with drivers (ADR 0015).
pub fn sites(store: &StateStore) -> Result<Resolved, StateError> {
    let links: Vec<Link> = store
        .sites()?
        .into_iter()
        .map(|s| Link {
            host: s.host,
            project: s.root,
            secure: s.secure,
        })
        .collect();
    let parked = store.parked()?;
    let tld = tld(store)?;
    let mut resolved = kiln_sites::resolve(&links, &parked, &tld);
    kiln_sites::add_domains(&mut resolved, &domains(store), &tld);
    Ok(resolved)
}

/// Installed versions that are complete on disk, oldest first.
pub fn installed(store: &StateStore) -> Result<Vec<PhpRecord>, StateError> {
    Ok(store
        .php_versions()?
        .into_iter()
        .filter(|r| kiln_php::is_installed(&r.dir))
        .collect())
}

fn numbers(version: &str) -> Option<Vec<u32>> {
    version.split('.').map(|p| p.parse().ok()).collect()
}

/// Whether `spec` is a minor (`8.3`) or exact (`8.3.36`) version.
#[must_use]
pub fn is_version_spec(spec: &str) -> bool {
    numbers(spec).is_some_and(|n| (2..=3).contains(&n.len()))
}

/// The installed build for `spec`: exact for `8.3.36`, the newest `8.3.x` for `8.3`.
#[must_use]
pub fn pick<'a>(installed: &'a [PhpRecord], spec: &str) -> Option<&'a PhpRecord> {
    let want = numbers(spec.trim())?;
    installed
        .iter()
        .filter(|r| {
            numbers(&r.version).is_some_and(|have| match want.len() {
                2 => have.len() >= 2 && have[..2] == want[..],
                3 => have == want,
                _ => false,
            })
        })
        .max_by_key(|r| numbers(&r.version))
}

/// The default PHP: `php.default` if installed, else the newest installed.
pub fn default_php(
    store: &StateStore,
    installed: &[PhpRecord],
) -> Result<Option<PhpRecord>, StateError> {
    let wanted = store.setting(DEFAULT_KEY)?;
    Ok(wanted
        .as_deref()
        .and_then(|spec| pick(installed, spec))
        .or_else(|| installed.last())
        .cloned())
}

/// Who asks for a site's PHP version, the first that does counting ([ADR 0106]).
///
/// [ADR 0106]: ../../../docs/adr/0106-php-version-files.md
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// `kiln isolate`, on this machine.
    Pin,
    /// The project's `kiln.toml` (ADR 0027).
    KilnToml,
    /// The project's `.php-version`.
    PhpVersion,
    /// `require.php` in its `composer.json`, which the default doesn't meet.
    ComposerJson,
}

impl Asked {
    /// Its file, or `pin`: what `--json` calls it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Pin => "pin",
            Self::KilnToml => "kiln.toml",
            Self::PhpVersion => ".php-version",
            Self::ComposerJson => "composer.json",
        }
    }

    /// The words between a site's name and the version: "shop.test asks in its kiln.toml for 8.3".
    #[must_use]
    pub fn words(self) -> String {
        match self {
            Self::Pin => "is pinned to".to_owned(),
            file => format!("asks in its {} for", file.name()),
        }
    }
}

/// The version in a project's `.php-version`, if it names one Kiln can tell.
#[must_use]
pub fn php_version_file(project: &Path) -> Option<String> {
    let text = std::fs::read_to_string(project.join(".php-version")).ok()?;
    // Windows' editors put a byte order mark in front.
    let text = text.trim_start_matches('\u{feff}');
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    let version = line.strip_prefix("php-").unwrap_or(line);
    is_version_spec(version).then(|| version.to_owned())
}

/// What the files of `project` ask for beside `kiln.toml`: `.php-version`, as phpenv and others
/// read it; else, when `default` doesn't meet `composer.json`, the newest installed that does. One
/// that names no version Kiln can tell, or that nothing installed meets, is passed over.
fn asked_in_files(
    project: &Path,
    default: Option<&PhpRecord>,
    installed: &[PhpRecord],
) -> Option<(String, Asked)> {
    if let Some(version) = php_version_file(project) {
        return Some((version, Asked::PhpVersion));
    }
    let composer = std::fs::read_to_string(project.join("composer.json")).ok()?;
    let composer: serde_json::Value = serde_json::from_str(&composer).ok()?;
    let range = composer["require"]["php"].as_str()?;
    if kiln_core::php_allows(range, &default?.version) != Some(false) {
        return None;
    }
    installed
        .iter()
        .filter(|r| kiln_core::php_allows(range, &r.version) == Some(true))
        .max_by_key(|r| numbers(&r.version))
        .map(|r| {
            let minor: Vec<&str> = r.version.split('.').take(2).collect();
            let minor = minor.join(".");
            // The minor version, unless that means a patch the range leaves out.
            let is_it = pick(installed, &minor).is_some_and(|p| p.version == r.version);
            let version = if is_it { minor } else { r.version.clone() };
            (version, Asked::ComposerJson)
        })
}

/// The PHP a site runs, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SitePhp {
    /// `None`: no PHP is installed at all.
    pub php: Option<PhpRecord>,
    /// The version the site asks for, if any (`8.3`, `8.3.36`).
    pub pinned: Option<String>,
    /// Who asks for it.
    pub asked_by: Option<Asked>,
    /// That version isn't installed (or was removed), so the default is used.
    pub fell_back: bool,
}

/// The PHP for each site host (ADR 0027 §3, ADR 0106): a `kiln isolate` pin on this machine (an
/// alias follows its main site's), else the project's `kiln.toml`, its `.php-version`, or its
/// `composer.json` when the default doesn't meet it, else the default.
pub fn site_versions(
    store: &StateStore,
    sites: &[Site],
    installed: &[PhpRecord],
) -> Result<BTreeMap<String, SitePhp>, StateError> {
    let pins = store.isolations()?;
    let default = default_php(store, installed)?;
    Ok(sites
        .iter()
        .map(|site| {
            let pin = pins.get(site.main_host().as_str()).cloned();
            let manifest = || site.manifest.as_ref().and_then(|m| m.php.clone());
            let asked = pin
                .map(|v| (v, Asked::Pin))
                .or_else(|| manifest().map(|v| (v, Asked::KilnToml)))
                .or_else(|| {
                    site.driver
                        .uses_php()
                        .then(|| asked_in_files(&site.project, default.as_ref(), installed))
                        .flatten()
                });
            let (pinned, asked_by) = asked.unzip();
            let chosen = pinned.as_deref().and_then(|spec| pick(installed, spec));
            let fell_back = pinned.is_some() && chosen.is_none();
            let php = chosen.cloned().or_else(|| default.clone());
            (
                site.host.to_string(),
                SitePhp {
                    php,
                    pinned,
                    asked_by,
                    fell_back,
                },
            )
        })
        .collect())
}

/// The site whose project folder contains `dir` (the deepest one, if nested; the main site
/// rather than one of its aliases).
#[must_use]
pub fn site_for_dir<'a>(sites: &'a [Site], dir: &Path) -> Option<&'a Site> {
    let dir = normalise(dir);
    sites
        .iter()
        .filter(|s| dir.starts_with(normalise(&s.project)))
        .max_by_key(|s| (s.project.components().count(), s.alias_of.is_none()))
}

/// Case-insensitive on Windows, as the file system is.
fn normalise(path: &Path) -> std::path::PathBuf {
    let text = path.to_string_lossy();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    if cfg!(windows) {
        std::path::PathBuf::from(text.to_lowercase())
    } else {
        std::path::PathBuf::from(text)
    }
}

/// What `php` would run in `dir`, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirPhp {
    /// The site `dir` belongs to, if any.
    pub site: Option<String>,
    pub php: SitePhp,
}

/// The PHP for a folder: its site's version, else the default (ADR 0016 §9).
pub fn php_for_dir(store: &StateStore, dir: &Path) -> Result<DirPhp, StateError> {
    let resolved = sites(store)?;
    let installed = installed(store)?;
    match site_for_dir(&resolved.sites, dir) {
        Some(site) => {
            let mut versions = site_versions(store, std::slice::from_ref(site), &installed)?;
            Ok(DirPhp {
                site: Some(site.host.to_string()),
                php: versions.remove(site.host.as_str()).unwrap_or(SitePhp {
                    php: None,
                    pinned: None,
                    asked_by: None,
                    fell_back: false,
                }),
            })
        }
        None => Ok(DirPhp {
            site: None,
            php: SitePhp {
                php: default_php(store, &installed)?,
                pinned: None,
                asked_by: None,
                fell_back: false,
            },
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn the_tld_is_the_recorded_one_else_test() {
        let mut store = StateStore::open_in_memory().unwrap();
        assert_eq!(tld(&store).unwrap().as_str(), "test");
        store.set_setting(TLD_KEY, "internal").unwrap();
        assert_eq!(tld(&store).unwrap().as_str(), "internal");
        // Chosen under the earlier rules: still read back.
        store.set_setting(TLD_KEY, "wip").unwrap();
        assert_eq!(tld(&store).unwrap().as_str(), "wip");
        // Edited by hand into something unusable: back to the default.
        store.set_setting(TLD_KEY, "co m").unwrap();
        assert_eq!(tld(&store).unwrap().as_str(), "test");
    }

    fn record(version: &str) -> PhpRecord {
        PhpRecord {
            version: version.into(),
            dir: PathBuf::from(format!("/php/{version}")),
            archive: String::new(),
            sha256: String::new(),
        }
    }

    #[test]
    fn minor_specs_pick_the_newest_patch_and_exact_specs_match_exactly() {
        let installed = [
            record("8.1.34"),
            record("8.3.35"),
            record("8.3.36"),
            record("8.4.27"),
        ];
        assert_eq!(pick(&installed, "8.3").unwrap().version, "8.3.36");
        assert_eq!(pick(&installed, "8.3.35").unwrap().version, "8.3.35");
        assert_eq!(pick(&installed, " 8.4 ").unwrap().version, "8.4.27");
        assert!(pick(&installed, "8.2").is_none());
        assert!(pick(&installed, "8").is_none());
        assert!(pick(&installed, "8.3.99").is_none());
        assert!(is_version_spec("8.3") && is_version_spec("8.3.36"));
        assert!(!is_version_spec("8") && !is_version_spec("latest"));
    }

    #[test]
    fn the_deepest_project_containing_a_folder_is_its_site() {
        let dir = tempfile::tempdir().unwrap();
        let outer = dir.path().join("Sites").join("app");
        let inner = outer.join("packages").join("admin");
        for p in [&outer, &inner] {
            std::fs::create_dir_all(p).unwrap();
            std::fs::write(p.join("index.php"), "").unwrap();
        }
        let links = [
            Link {
                host: "app.test".into(),
                project: outer.clone(),
                secure: false,
            },
            Link {
                host: "admin.test".into(),
                project: inner.clone(),
                secure: false,
            },
        ];
        let resolved = kiln_sites::resolve(&links, &[], &Tld::default());
        let host = |p: &Path| site_for_dir(&resolved.sites, p).map(|s| s.host.to_string());
        assert_eq!(host(&outer.join("routes")).as_deref(), Some("app.test"));
        assert_eq!(host(&inner.join("src")).as_deref(), Some("admin.test"));
        assert_eq!(host(dir.path()), None);
    }

    #[test]
    fn a_projects_own_files_choose_after_a_pin_and_kiln_toml() {
        let dir = tempfile::tempdir().unwrap();
        let installed = [record("8.1.34"), record("8.2.20"), record("8.4.27")];
        let default = installed.last();
        let project = dir.path();
        let asked = || asked_in_files(project, default, &installed);
        let composer = |range: &str| {
            let text = format!(r#"{{"require": {{"php": "{range}"}}}}"#);
            std::fs::write(project.join("composer.json"), text).unwrap();
        };
        assert_eq!(asked(), None);
        // The default is kept wherever it is allowed, and where nobody can tell.
        for range in ["^8.2", ">=8.1", "*", "dev-main"] {
            composer(range);
            assert_eq!(asked(), None, "{range}");
        }
        composer(">=8.1 <8.4");
        assert_eq!(asked(), Some(("8.2".to_owned(), Asked::ComposerJson)));
        // Nothing installed meets it: the default, and Doctor says so.
        composer("^7.4");
        assert_eq!(asked(), None);
        for (text, version) in [
            ("8.1\n", "8.1"),
            ("\n php-8.2.20 \n", "8.2.20"),
            ("8.3", "8.3"),
        ] {
            std::fs::write(project.join(".php-version"), text).unwrap();
            assert_eq!(asked(), Some((version.to_owned(), Asked::PhpVersion)));
        }
        std::fs::write(project.join(".php-version"), "\u{feff}8.1\r\n").unwrap();
        assert_eq!(asked(), Some(("8.1".to_owned(), Asked::PhpVersion)));
        // Words that name no version are passed over: composer.json still counts.
        composer(">=8.1 <8.4");
        for text in ["", "system", "8"] {
            std::fs::write(project.join(".php-version"), text).unwrap();
            let by_composer = Some(("8.2".to_owned(), Asked::ComposerJson));
            assert_eq!(asked(), by_composer, "{text:?}");
        }
        // A range that leaves the newest patch out gets the one it names.
        let patches = [record("8.4.26"), record("8.4.27"), record("8.5.1")];
        composer(">=8.4 <8.4.27");
        assert_eq!(
            asked_in_files(project, patches.last(), &patches),
            Some(("8.4.26".to_owned(), Asked::ComposerJson))
        );
        assert_eq!(asked_in_files(project, None, &[]), None);
    }

    #[test]
    fn pins_win_and_a_missing_pinned_version_falls_back_to_the_default() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = StateStore::open_in_memory().unwrap();
        // "Installed" builds: folders with this platform's binaries.
        for version in ["8.1.34", "8.4.27"] {
            let php = dir.path().join(version);
            std::fs::create_dir_all(&php).unwrap();
            std::fs::write(php.join(kiln_php::PHP_EXE), "").unwrap();
            std::fs::write(php.join(kiln_php::linux::PHP_FPM_BIN), "").unwrap();
            store
                .put_php(&PhpRecord {
                    version: version.into(),
                    dir: php,
                    archive: String::new(),
                    sha256: String::new(),
                })
                .unwrap();
        }
        for name in ["legacy", "modern", "gone"] {
            let project = dir.path().join("Sites").join(name);
            std::fs::create_dir_all(&project).unwrap();
            std::fs::write(project.join("index.php"), "").unwrap();
        }
        store.park(&dir.path().join("Sites")).unwrap();
        store.isolate("legacy.test", "8.1").unwrap();
        store.isolate("gone.test", "8.2").unwrap();

        let installed = installed(&store).unwrap();
        let resolved = sites(&store).unwrap();
        let versions = site_versions(&store, &resolved.sites, &installed).unwrap();
        let version = |host: &str| versions[host].php.as_ref().unwrap().version.clone();
        assert_eq!(version("legacy.test"), "8.1.34");
        assert_eq!(
            version("modern.test"),
            "8.4.27",
            "default = newest installed"
        );
        assert_eq!(version("gone.test"), "8.4.27");
        assert!(versions["gone.test"].fell_back);

        let here =
            php_for_dir(&store, &dir.path().join("Sites").join("legacy").join("app")).unwrap();
        assert_eq!(here.site.as_deref(), Some("legacy.test"));
        assert_eq!(here.php.php.unwrap().version, "8.1.34");
        let elsewhere = php_for_dir(&store, dir.path()).unwrap();
        assert_eq!(elsewhere.site, None);
        assert_eq!(elsewhere.php.php.unwrap().version, "8.4.27");

        store.set_setting(DEFAULT_KEY, "8.1.34").unwrap();
        assert_eq!(
            default_php(&store, &installed).unwrap().unwrap().version,
            "8.1.34"
        );
    }

    #[test]
    fn kiln_toml_sets_the_version_a_local_pin_beats_it_and_aliases_follow_their_site() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = StateStore::open_in_memory().unwrap();
        for version in ["8.1.34", "8.3.36", "8.4.27"] {
            let php = dir.path().join(version);
            std::fs::create_dir_all(&php).unwrap();
            std::fs::write(php.join(kiln_php::PHP_EXE), "").unwrap();
            std::fs::write(php.join(kiln_php::linux::PHP_FPM_BIN), "").unwrap();
            store
                .put_php(&PhpRecord {
                    version: version.into(),
                    dir: php,
                    archive: String::new(),
                    sha256: String::new(),
                })
                .unwrap();
        }
        let sites_dir = dir.path().join("Sites");
        for name in ["shop", "blog"] {
            std::fs::create_dir_all(sites_dir.join(name)).unwrap();
            std::fs::write(sites_dir.join(name).join("index.php"), "").unwrap();
            std::fs::write(
                sites_dir.join(name).join("kiln.toml"),
                "[site]\naliases = [\"admin-NAME\"]\n[php]\nversion = \"8.3\"\n"
                    .replace("NAME", name),
            )
            .unwrap();
        }
        store.park(&sites_dir).unwrap();
        store.isolate("blog.test", "8.1").unwrap();

        let installed = installed(&store).unwrap();
        let resolved = sites(&store).unwrap();
        let versions = site_versions(&store, &resolved.sites, &installed).unwrap();
        let version = |host: &str| versions[host].php.as_ref().unwrap().version.clone();
        assert_eq!(version("shop.test"), "8.3.36", "from kiln.toml");
        assert_eq!(versions["shop.test"].asked_by, Some(Asked::KilnToml));
        assert_eq!(version("admin-shop.test"), "8.3.36", "the alias too");
        assert_eq!(version("blog.test"), "8.1.34", "the local pin wins");
        assert_ne!(versions["blog.test"].asked_by, Some(Asked::KilnToml));
        assert_eq!(
            version("admin-blog.test"),
            "8.1.34",
            "an alias follows its site's pin"
        );

        let here = php_for_dir(&store, &sites_dir.join("shop").join("app")).unwrap();
        assert_eq!(
            here.site.as_deref(),
            Some("shop.test"),
            "the site, not its alias"
        );
        assert_eq!(here.php.php.unwrap().version, "8.3.36");
    }
}
