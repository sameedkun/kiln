//! The sites Kiln serves: links plus the subfolders of parked folders ([ADR 0015] §5–8).
//!
//! [ADR 0015]: ../../../docs/adr/0015-parked-folders-and-drivers.md

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kiln_core::{HostName, Tld};

use crate::driver::{Driver, detect};
use crate::manifest::Manifest;

/// A linked site, as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub host: String,
    pub project: PathBuf,
    pub secure: bool,
}

/// Where a site comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Link,
    /// A subfolder of this parked folder.
    Parked(PathBuf),
}

/// A site ready to serve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    pub host: HostName,
    pub project: PathBuf,
    pub driver: Driver,
    pub document_root: PathBuf,
    /// From Kiln's state, or `secure = true` in the project's `kiln.toml`.
    pub secure: bool,
    pub source: Source,
    /// The project's `kiln.toml`, if it has a usable one (ADR 0027).
    pub manifest: Option<Manifest>,
    /// For a name from `kiln.toml`'s `aliases`, or one Kiln keeps: the site it is another
    /// name for.
    pub alias_of: Option<HostName>,
    /// An extra name Kiln keeps (`kiln domain add`, ADR 0083), not one from `kiln.toml`.
    pub domain: bool,
}

impl Site {
    /// The site whose settings (such as a `kiln isolate` pin) this one follows: itself, or
    /// the main site for an alias.
    #[must_use]
    pub fn main_host(&self) -> &HostName {
        self.alias_of.as_ref().unwrap_or(&self.host)
    }
}

/// A parked subfolder that isn't served, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    pub folder: PathBuf,
    pub reason: String,
}

/// Every site, sorted by host, plus parked subfolders that were left out and problems with
/// projects' `kiln.toml` files (shown to the user; the sites are still served).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Resolved {
    pub sites: Vec<Site>,
    pub skipped: Vec<Skipped>,
    pub warnings: Vec<String>,
}

fn site(host: HostName, project: PathBuf, secure: bool, source: Source) -> Site {
    let driver = detect(&project);
    Site {
        document_root: driver.document_root(&project),
        host,
        project,
        driver,
        secure,
        source,
        manifest: None,
        alias_of: None,
        domain: false,
    }
}

/// Reads each site's `kiln.toml` (ADR 0027 §2–4): `secure = true` turns HTTPS on, and each
/// alias becomes another site for the same folder unless that name is taken.
fn apply_manifests(by_host: &mut BTreeMap<String, Site>, tld: &Tld, warnings: &mut Vec<String>) {
    let mut aliases = Vec::new();
    for site in by_host.values_mut() {
        let manifest = match crate::manifest::read(&site.project) {
            Ok(Some(manifest)) => manifest,
            Ok(None) => continue,
            Err(e) => {
                warnings.push(format!("{}: {e} (the file is ignored)", site.host));
                // Its files may be served only because of what can't be read (ADR 0102).
                if site.driver == Driver::Static && may_say_app(&site.project) {
                    site.driver = Driver::App;
                }
                continue;
            }
        };
        for warning in &manifest.warnings {
            warnings.push(format!(
                "{} ({}): {warning}",
                site.host,
                crate::manifest::FILE
            ));
        }
        if manifest.secure == Some(true) {
            site.secure = true;
        }
        let driver = crate::app::driver_with(site.driver, Some(&manifest));
        if driver != site.driver {
            site.driver = driver;
            site.document_root = driver.document_root(&site.project);
        }
        for alias in &manifest.aliases {
            let name = alias.to_ascii_lowercase();
            let fqdn = if name.ends_with(&format!(".{tld}")) {
                name
            } else {
                format!("{name}.{tld}")
            };
            match HostName::new(&fqdn, tld) {
                Ok(host) => aliases.push((host, site.host.clone())),
                Err(e) => warnings.push(format!("{}: alias {alias:?} skipped: {e}", site.host)),
            }
        }
        site.manifest = Some(manifest);
    }
    // A worktree has its project's committed file, and so the same names: they stay the
    // project's, whichever of the two sorts first (I-122).
    let worktree = |main: &HostName| is_worktree(&by_host[main.as_str()].project);
    let (last, first): (Vec<_>, Vec<_>) = aliases.into_iter().partition(|(_, main)| worktree(main));
    for (host, main) in first.into_iter().chain(last) {
        if by_host.contains_key(host.as_str()) {
            if is_worktree(&by_host[main.as_str()].project) {
                continue;
            }
            warnings.push(format!(
                "{main}: alias {host} skipped: that name is already a site"
            ));
            continue;
        }
        let mut alias = by_host[main.as_str()].clone();
        alias.host = host.clone();
        alias.alias_of = Some(main);
        by_host.insert(host.to_string(), alias);
    }
}

/// Whether a `kiln.toml` that can't be used speaks of `[app]`, or can't be read at all.
fn may_say_app(project: &Path) -> bool {
    std::fs::read_to_string(project.join(crate::manifest::FILE))
        .map_or(true, |text| text.contains("[app"))
}

/// Whether a folder is a Git worktree beside its project: its `.git` is a file, not a folder.
#[must_use]
pub fn is_worktree(project: &Path) -> bool {
    project.join(".git").is_file()
}

/// `name` as a host under `tld`: `admin` and `admin.test` are both `admin.test`.
///
/// # Errors
/// Not a name a site can have.
pub fn full_name(name: &str, tld: &Tld) -> Result<HostName, String> {
    let name = name.to_ascii_lowercase();
    let fqdn = if name.ends_with(&format!(".{tld}")) {
        name
    } else {
        format!("{name}.{tld}")
    };
    HostName::new(&fqdn, tld).map_err(|e| e.to_string())
}

/// Adds the extra names Kiln keeps (ADR 0083): each another site for its main site's folder,
/// unless the main site isn't served or the name is taken (a warning).
pub fn add_domains(resolved: &mut Resolved, domains: &BTreeMap<String, Vec<String>>, tld: &Tld) {
    let mut by_host: BTreeMap<String, Site> = std::mem::take(&mut resolved.sites)
        .into_iter()
        .map(|s| (s.host.to_string(), s))
        .collect();
    for (main, names) in domains {
        let Some(site) = by_host.get(main).filter(|s| s.alias_of.is_none()).cloned() else {
            continue; // its site is gone: kept until removed or the site returns
        };
        for name in names {
            let host = match full_name(name, tld) {
                Ok(host) => host,
                Err(e) => {
                    resolved
                        .warnings
                        .push(format!("{main}: name {name:?} skipped: {e}"));
                    continue;
                }
            };
            if by_host.contains_key(host.as_str()) {
                resolved.warnings.push(format!(
                    "{main}: name {host} skipped: that name is already a site"
                ));
                continue;
            }
            let mut alias = site.clone();
            alias.host = host.clone();
            alias.alias_of = Some(site.host.clone());
            alias.domain = true;
            by_host.insert(host.to_string(), alias);
        }
    }
    resolved.sites = by_host.into_values().collect();
}

/// Merges `links` with the subfolders of `parked` (in the order they were parked). A link
/// wins over a parked folder of the same name; an earlier parked folder wins over a later one.
#[must_use]
pub fn resolve(links: &[Link], parked: &[PathBuf], tld: &Tld) -> Resolved {
    let mut by_host: BTreeMap<String, Site> = BTreeMap::new();
    let mut skipped = Vec::new();

    for link in links {
        match HostName::new(&link.host, tld) {
            Ok(host) => {
                by_host.insert(
                    host.to_string(),
                    site(host, link.project.clone(), link.secure, Source::Link),
                );
            }
            Err(e) => skipped.push(Skipped {
                folder: link.project.clone(),
                reason: format!("linked as {:?}, which is no longer valid: {e}", link.host),
            }),
        }
    }

    for dir in parked {
        let mut folders = match std::fs::read_dir(dir) {
            Ok(entries) => entries
                .filter_map(Result::ok)
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| e.path())
                .collect::<Vec<_>>(),
            Err(e) => {
                skipped.push(Skipped {
                    folder: dir.clone(),
                    reason: format!("parked folder can't be read: {e}"),
                });
                continue;
            }
        };
        folders.sort();
        for folder in folders {
            let Some(name) = folder
                .file_name()
                .and_then(|n| n.to_str())
                .map(str::to_owned)
            else {
                skipped.push(Skipped {
                    folder,
                    reason: "its name isn't valid Unicode".into(),
                });
                continue;
            };
            if name.starts_with('.') {
                continue; // .git, .idea, …: never sites, not worth reporting
            }
            let host = match HostName::new(&format!("{}.{tld}", name.to_ascii_lowercase()), tld) {
                Ok(host) => host,
                Err(e) => {
                    skipped.push(Skipped {
                        folder,
                        reason: format!("{name:?} can't be a site name: {e}"),
                    });
                    continue;
                }
            };
            // A worktree beside its project, linked as `<branch>.<project>` (ADR 0098): one
            // site, not a second one with its folder's name and none of the link's settings.
            if is_worktree(&folder) && links.iter().any(|l| l.project == folder) {
                continue;
            }
            if let Some(existing) = by_host.get(host.as_str()) {
                let winner = match &existing.source {
                    Source::Link => "a link".to_owned(),
                    Source::Parked(other) => format!("{} (parked earlier)", other.display()),
                };
                if existing.project != folder {
                    skipped.push(Skipped {
                        folder,
                        reason: format!("{host} is already served from {winner}"),
                    });
                }
                continue;
            }
            by_host.insert(
                host.to_string(),
                site(host, folder, false, Source::Parked(dir.clone())),
            );
        }
    }

    let mut warnings = Vec::new();
    apply_manifests(&mut by_host, tld, &mut warnings);
    Resolved {
        sites: by_host.into_values().collect(),
        skipped,
        warnings,
    }
}

/// The parked folder `project` belongs to, if any.
#[must_use]
pub fn parked_parent<'a>(project: &Path, parked: &'a [PathBuf]) -> Option<&'a PathBuf> {
    parked
        .iter()
        .find(|dir| project.parent() == Some(dir.as_path()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn touch(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }

    fn hosts(resolved: &Resolved) -> Vec<&str> {
        resolved.sites.iter().map(|s| s.host.as_str()).collect()
    }

    #[test]
    fn every_parked_subfolder_is_a_site_with_its_driver() {
        let dir = tempfile::tempdir().unwrap();
        let sites = dir.path().join("Sites");
        touch(&sites.join("blog").join("artisan"));
        touch(&sites.join("blog").join("public").join("index.php"));
        touch(&sites.join("Shop").join("wp-config.php"));
        touch(&sites.join("docs").join("index.html"));
        touch(&sites.join(".git").join("HEAD"));
        touch(&sites.join("my_app").join("index.php"));
        touch(&sites.join("notes.txt"));

        let resolved = resolve(&[], std::slice::from_ref(&sites), &Tld::default());
        assert_eq!(hosts(&resolved), ["blog.test", "docs.test", "shop.test"]);
        let blog = &resolved.sites[0];
        assert_eq!(blog.driver, Driver::Laravel);
        assert_eq!(blog.document_root, sites.join("blog").join("public"));
        assert_eq!(blog.source, Source::Parked(sites.clone()));
        assert_eq!(resolved.sites[1].driver, Driver::Static);
        assert_eq!(resolved.sites[2].driver, Driver::WordPress);
        assert_eq!(resolved.skipped.len(), 1, "{:?}", resolved.skipped);
        assert!(
            resolved.skipped[0].folder.ends_with("my_app"),
            "underscore isn't a valid label"
        );
    }

    #[test]
    fn kilns_extra_names_serve_as_aliases_unless_taken() {
        let dir = tempfile::tempdir().unwrap();
        let shop = dir.path().join("shop");
        let blog = dir.path().join("blog");
        touch(&shop.join("index.php"));
        touch(&blog.join("index.php"));
        let links = [
            Link {
                host: "shop.test".into(),
                project: shop.clone(),
                secure: true,
            },
            Link {
                host: "blog.test".into(),
                project: blog,
                secure: false,
            },
        ];
        let tld = Tld::default();
        let mut resolved = resolve(&links, &[], &tld);
        let domains = BTreeMap::from([
            (
                "shop.test".to_owned(),
                vec![
                    "admin".to_owned(),
                    "API.test".to_owned(),
                    "blog".to_owned(),
                    "v2.api.shop".to_owned(),
                ],
            ),
            ("gone.test".to_owned(), vec!["old".to_owned()]),
        ]);
        add_domains(&mut resolved, &domains, &tld);
        assert_eq!(
            hosts(&resolved),
            [
                "admin.test",
                "api.test",
                "blog.test",
                "shop.test",
                "v2.api.shop.test"
            ]
        );
        let admin = &resolved.sites[0];
        assert!(admin.domain && admin.secure);
        assert_eq!(admin.project, shop);
        assert_eq!(
            admin.alias_of.as_ref().map(HostName::as_str),
            Some("shop.test")
        );
        assert!(!resolved.sites[2].domain, "blog.test stays its own site");
        assert_eq!(
            resolved.warnings,
            ["shop.test: name blog.test skipped: that name is already a site"]
        );
    }

    #[test]
    fn links_win_and_earlier_parked_folders_win() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b, elsewhere) = (
            dir.path().join("a"),
            dir.path().join("b"),
            dir.path().join("x"),
        );
        for d in [&a, &b] {
            touch(&d.join("blog").join("index.php"));
            touch(&d.join("api").join("index.php"));
        }
        touch(&elsewhere.join("index.html"));
        let links = [Link {
            host: "api.test".into(),
            project: elsewhere.clone(),
            secure: true,
        }];
        let resolved = resolve(&links, &[a.clone(), b.clone()], &Tld::default());
        assert_eq!(hosts(&resolved), ["api.test", "blog.test"]);
        assert_eq!(resolved.sites[0].project, elsewhere);
        assert!(resolved.sites[0].secure);
        assert_eq!(resolved.sites[0].source, Source::Link);
        assert_eq!(
            resolved.sites[1].project,
            a.join("blog"),
            "parked first wins"
        );
        assert_eq!(resolved.skipped.len(), 3, "{:?}", resolved.skipped);
    }

    #[test]
    fn a_secured_parked_site_is_a_link_to_the_same_folder_and_not_reported() {
        let dir = tempfile::tempdir().unwrap();
        touch(&dir.path().join("blog").join("index.php"));
        let links = [Link {
            host: "blog.test".into(),
            project: dir.path().join("blog"),
            secure: true,
        }];
        let resolved = resolve(&links, &[dir.path().to_path_buf()], &Tld::default());
        assert_eq!(resolved.sites.len(), 1);
        assert!(resolved.sites[0].secure);
        assert!(resolved.skipped.is_empty(), "{:?}", resolved.skipped);
        assert_eq!(
            parked_parent(&dir.path().join("blog"), &[dir.path().to_path_buf()]),
            Some(&dir.path().to_path_buf())
        );
    }

    #[test]
    fn an_unreadable_parked_folder_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let resolved = resolve(&[], &[dir.path().join("gone")], &Tld::default());
        assert_eq!(resolved.sites, Vec::new());
        assert_eq!(resolved.skipped.len(), 1);
    }

    #[test]
    fn kiln_toml_turns_https_on_and_adds_aliases_for_the_same_folder() {
        let dir = tempfile::tempdir().unwrap();
        touch(&dir.path().join("shop").join("public").join("index.php"));
        touch(&dir.path().join("shop").join("artisan"));
        touch(&dir.path().join("blog").join("index.php"));
        fs::write(
            dir.path().join("shop").join("kiln.toml"),
            "[site]\nsecure = true\naliases = [\"admin\", \"api.test\", \"blog\", \"bad name\"]\n[php]\nversion = \"8.3\"\n",
        )
        .unwrap();
        let resolved = resolve(&[], &[dir.path().to_path_buf()], &Tld::default());
        let hosts: Vec<&str> = resolved.sites.iter().map(|s| s.host.as_str()).collect();
        assert_eq!(hosts, ["admin.test", "api.test", "blog.test", "shop.test"]);
        let shop = resolved
            .sites
            .iter()
            .find(|s| s.host.as_str() == "shop.test")
            .unwrap();
        assert!(shop.secure, "secure = true");
        assert_eq!(shop.manifest.as_ref().unwrap().php.as_deref(), Some("8.3"));
        let admin = &resolved.sites[0];
        assert_eq!(
            admin.alias_of.as_ref().map(HostName::as_str),
            Some("shop.test")
        );
        assert_eq!(admin.main_host().as_str(), "shop.test");
        assert_eq!(
            admin.document_root, shop.document_root,
            "same folder, same driver"
        );
        assert!(admin.secure);
        let blog = resolved
            .sites
            .iter()
            .find(|s| s.host.as_str() == "blog.test")
            .unwrap();
        assert_eq!(
            blog.alias_of, None,
            "an alias never takes another site's name"
        );
        assert_eq!(resolved.warnings.len(), 2, "{:?}", resolved.warnings);
    }

    /// A worktree has the same committed `kiln.toml`, and `feature.shop.test` sorts first (I-122).
    #[test]
    fn a_worktree_leaves_its_projects_other_names_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (shop, worktree) = (dir.path().join("shop"), dir.path().join("shop-feature"));
        for folder in [&shop, &worktree] {
            touch(&folder.join("index.php"));
            fs::write(
                folder.join("kiln.toml"),
                "[site]\nsecure = true\naliases = [\"admin\"]\n",
            )
            .unwrap();
        }
        touch(&shop.join(".git").join("HEAD"));
        fs::write(worktree.join(".git"), "gitdir: ../shop/.git/worktrees/x").unwrap();
        let link = |host: &str, project: &Path| Link {
            host: host.into(),
            project: project.to_path_buf(),
            secure: false,
        };
        let links = [
            link("shop.test", &shop),
            link("feature.shop.test", &worktree),
        ];
        let resolved = resolve(&links, &[], &Tld::default());
        assert_eq!(
            hosts(&resolved),
            ["admin.test", "feature.shop.test", "shop.test"]
        );
        assert_eq!(resolved.sites[0].main_host().as_str(), "shop.test");
        assert!(resolved.sites[1].secure, "the rest of the file counts");
        assert_eq!(resolved.warnings, Vec::<String>::new());

        // On its own, with the project not served, a worktree has them.
        let resolved = resolve(&links[1..], &[], &Tld::default());
        assert_eq!(hosts(&resolved), ["admin.test", "feature.shop.test"]);
    }

    /// Beside a project in a parked folder, a linked worktree was a second site, `shop-x.test`,
    /// without the link's HTTPS and PHP version.
    #[test]
    fn a_linked_worktree_in_a_parked_folder_is_one_site() {
        let dir = tempfile::tempdir().unwrap();
        let parked = dir.path().join("Sites");
        let (shop, worktree) = (parked.join("shop"), parked.join("shop-x"));
        touch(&shop.join("index.php"));
        touch(&worktree.join("index.php"));
        fs::write(worktree.join(".git"), "gitdir: ../shop/.git/worktrees/x").unwrap();
        let link = Link {
            host: "x.shop.test".into(),
            project: worktree.clone(),
            secure: true,
        };
        let resolved = resolve(&[link], std::slice::from_ref(&parked), &Tld::default());
        assert_eq!(hosts(&resolved), ["shop.test", "x.shop.test"]);
        assert_eq!(resolved.skipped, Vec::new());
        // Not linked, it is a parked folder like any other.
        let resolved = resolve(&[], &[parked], &Tld::default());
        assert_eq!(hosts(&resolved), ["shop-x.test", "shop.test"]);
    }

    #[test]
    fn an_app_whose_kiln_toml_broke_isnt_served_as_files() {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in [
            ("shop", "<<<<<<< HEAD\n[app]\ncommand = \"x\"\n"),
            ("docs", "[php\n"),
        ] {
            fs::create_dir(dir.path().join(name)).unwrap();
            fs::write(dir.path().join(name).join("kiln.toml"), text).unwrap();
        }
        let resolved = resolve(&[], &[dir.path().to_path_buf()], &Tld::default());
        let drivers: Vec<Driver> = resolved.sites.iter().map(|s| s.driver).collect();
        assert_eq!(drivers, [Driver::Static, Driver::App]);
    }

    #[test]
    fn a_broken_kiln_toml_is_reported_and_the_site_still_served() {
        let dir = tempfile::tempdir().unwrap();
        touch(&dir.path().join("shop").join("index.php"));
        fs::write(
            dir.path().join("shop").join("kiln.toml"),
            "[php]\nversion = 8.3\n",
        )
        .unwrap();
        let resolved = resolve(&[], &[dir.path().to_path_buf()], &Tld::default());
        assert_eq!(resolved.sites.len(), 1);
        assert_eq!(resolved.sites[0].manifest, None);
        assert!(
            resolved.warnings[0].contains("must be quoted"),
            "{:?}",
            resolved.warnings
        );
    }
}
