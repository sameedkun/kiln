//! `kiln link --apps` ([ADR 0112]): the apps in one repository, each linked under a name of its
//! own. Each is an ordinary link after that; nothing here is kept.
//!
//! [ADR 0112]: ../../../docs/adr/0112-several-apps-in-one-repository.md

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kiln_core::HostName;
use kiln_sites::repository::{Found, Repository, look};
use kiln_sites::{Driver, manifest};
use kiln_state::StateStore;

use crate::web::{host_name, open_store, resolved};

/// What `kiln link --apps` was asked for.
#[derive(Debug, Default)]
pub struct Options {
    /// The name the apps' names end in (default: the repository's folder).
    pub name: Option<String>,
    /// The repository (default: the current folder).
    pub path: Option<PathBuf>,
    /// Only the apps in these folders of it; empty for all.
    pub only: Vec<PathBuf>,
    pub secure: bool,
    pub yes: bool,
}

/// One app, and the name it is to get.
#[derive(Debug, PartialEq, Eq)]
struct Link {
    host: HostName,
    folder: PathBuf,
    path: String,
    driver: Driver,
}

/// What is to be linked, and what is said of the rest.
#[derive(Debug, Default)]
struct Plan {
    links: Vec<Link>,
    already: Vec<String>,
    left: Vec<String>,
}

/// A folder's name as a site's: `My_App` is `my-app`.
fn label(folder: &str) -> String {
    folder
        .to_ascii_lowercase()
        .replace(['_', ' ', '.', '/'], "-")
        .trim_matches('-')
        .to_owned()
}

fn at(path: &str) -> &str {
    if path.is_empty() {
        "the repository itself"
    } else {
        path
    }
}

/// Who has each name now, and which main site serves each folder.
struct Taken {
    names: BTreeMap<String, String>,
    folders: BTreeMap<PathBuf, String>,
}

fn taken(store: &StateStore) -> Result<Taken, String> {
    let sites = resolved(store)?.sites;
    let proxies = store.proxies().map_err(|e| e.to_string())?;
    Ok(Taken {
        names: sites
            .iter()
            .map(|s| (s.host.to_string(), s.project.display().to_string()))
            .chain(proxies.into_iter().map(|p| (p.host, p.target)))
            .collect(),
        // Also as the file system has each: it may have been linked by a junction, or in another case.
        folders: sites
            .into_iter()
            .filter(|s| s.alias_of.is_none())
            .flat_map(|s| {
                let real = std::fs::canonicalize(&s.project).map(crate::web::strip_verbatim);
                [Some(s.project), real.ok()]
                    .into_iter()
                    .flatten()
                    .map(move |folder| (folder, s.host.to_string()))
            })
            .collect(),
    })
}

/// The names for `apps`, under `base`: `web.shop` for `apps/web` in `shop`. `name` makes a site's
/// full name of one, or says why it can't.
fn plan(
    apps: Vec<Found>,
    base: &str,
    taken: &Taken,
    name: impl Fn(&str) -> Result<HostName, String>,
) -> Plan {
    let mut plan = Plan::default();
    for app in apps {
        if let Some(host) = taken.folders.get(&app.folder) {
            plan.already.push(format!("{host} is {}", at(&app.path)));
            continue;
        }
        // Its own kiln.toml names it, as for `kiln link` in its folder.
        let own = manifest::read(&app.folder)
            .ok()
            .flatten()
            .and_then(|m| m.name);
        let leaf = app.path.rsplit('/').next().unwrap_or_default();
        let wanted = match own {
            Some(own) => vec![own],
            None if app.path.is_empty() => vec![base.to_owned()],
            // `apps/web` and `services/web`: the second is `services-web`.
            None => vec![
                format!("{}.{base}", label(leaf)),
                format!("{}.{base}", label(&app.path)),
            ],
        };
        let mut why = String::new();
        let host = wanted.iter().find_map(|wanted| match name(wanted) {
            Err(e) => {
                why = e;
                None
            }
            Ok(host) if plan.links.iter().any(|l| l.host == host) => {
                why = format!("{host} is another app's name here");
                None
            }
            Ok(host) => match taken.names.get(host.as_str()) {
                // Never taken over: that is for the user to say, with `kiln link <name>`.
                Some(other) => {
                    why = format!("{host} leads to {other}");
                    None
                }
                None => Some(host),
            },
        });
        match host {
            Some(host) => plan.links.push(Link {
                host,
                folder: app.folder,
                path: app.path,
                driver: app.driver,
            }),
            None => plan.left.push(format!(
                "{} isn't linked: {why}. `kiln link <name> --path \"{}\"` gives it another name",
                at(&app.path),
                app.folder.display()
            )),
        }
    }
    plan
}

/// Only the apps in the folders asked for.
fn only(found: Repository, root: &Path, only: &[PathBuf]) -> Result<Vec<Found>, String> {
    if only.is_empty() {
        return Ok(found.apps);
    }
    let mut apps = Vec::new();
    for wanted in only {
        let full = std::fs::canonicalize(root.join(wanted))
            .map(crate::web::strip_verbatim)
            .map_err(|e| format!("cannot use {}: {e}", root.join(wanted).display()))?;
        let app = found.apps.iter().find(|a| a.folder == full);
        let app = app.ok_or_else(|| {
            format!(
                "{} isn't an app Kiln recognises: `kiln link` in it links it as it is",
                full.display()
            )
        })?;
        if !apps.contains(app) {
            apps.push(app.clone());
        }
    }
    Ok(apps)
}

/// The repository named, or the current folder.
fn root_of(path: Option<&Path>) -> Result<PathBuf, String> {
    let root = match path {
        Some(path) => path.to_path_buf(),
        None => std::env::current_dir().map_err(|e| e.to_string())?,
    };
    std::fs::canonicalize(&root)
        .map(crate::web::strip_verbatim)
        .map_err(|e| format!("cannot use {}: {e}", root.display()))
}

/// The apps in a folder that is none itself: linked, it would be served as files, with every app's
/// source in them.
pub(crate) fn only_holds_apps(root: &Path) -> Vec<Found> {
    let page = ["index.html", "index.htm"]
        .iter()
        .any(|f| root.join(f).is_file());
    if page || kiln_sites::detect_with_file(root) != Driver::Static {
        return Vec::new();
    }
    look(root).apps
}

/// The apps beside the one at `root` that no site serves yet, for a word about them.
pub(crate) fn others(store: &StateStore, root: &Path) -> Vec<Found> {
    let Ok(taken) = taken(store) else {
        return Vec::new();
    };
    look(root)
        .apps
        .into_iter()
        .filter(|a| !a.path.is_empty() && !taken.folders.contains_key(&a.folder))
        .collect()
}

/// `apps/api (laravel), apps/web (next)`.
pub(crate) fn listed(apps: &[Found]) -> String {
    let each: Vec<String> = apps
        .iter()
        .map(|a| format!("{} ({})", a.path, a.driver.name()))
        .collect();
    each.join(", ")
}

/// `kiln link --apps`.
pub fn link(options: &Options) -> Result<(), String> {
    let root = root_of(options.path.as_deref())?;
    let found = look(&root);
    let (unsure, skipped) = (found.unsure.clone(), found.skipped.clone());
    let nothing = found.apps.is_empty();
    let apps = only(found, &root, &options.only)?;
    let from_file = manifest::read(&root).ok().flatten().and_then(|m| m.name);
    let base = options
        .name
        .clone()
        .or(from_file)
        .or_else(|| Some(label(root.file_name()?.to_str()?)))
        .ok_or("can't derive a name from the folder; pass one")?;
    // `shop.test` is `shop` here, as for `kiln link`.
    let full = host_name(&base)?;
    let base = full.as_str().rsplit_once('.').map_or(&*base, |(b, _)| b);
    let mut store = open_store()?;
    let taken = taken(&store)?;
    let whole = kiln_sites::detect_with_file(&root) == Driver::Static;
    let whole = taken.folders.get(&root).filter(|_| whole);
    let linked = match whole {
        Some(host) => store.site(host).map_err(|e| e.to_string())?.is_some(),
        None => false,
    };
    let plan = plan(apps, base, &taken, host_name);

    let say_rest = || {
        for line in plan.already.iter().chain(&plan.left) {
            say!("{line}.");
        }
        if let Some(host) = whole {
            let how = if linked {
                format!("`kiln unlink {host}` ends that")
            } else {
                "its folder is in a parked one".to_owned()
            };
            say!("{host} still serves the repository's files, their source included: {how}.");
        }
        for (path, command) in &unsure {
            // With one kind of separator, to be copied.
            let file: PathBuf = root.join(path).join(manifest::FILE).components().collect();
            say!(
                "{path} has a development server of its own. To serve that, write in {}:\n\n[app]\ncommand = \"{command}\"\n",
                file.display()
            );
        }
        if !skipped.is_empty() {
            say!(
                "Not looked at, as only a folder and `folder/*` are followed: {}.",
                skipped.join(", ")
            );
        }
    };
    if nothing {
        say_rest();
        return Err(format!(
            "no app Kiln recognises in {}, in its folders or in its workspaces",
            root.display()
        ));
    }
    if plan.links.is_empty() {
        say_rest();
        say!("Nothing to link.");
        return Ok(());
    }
    show(&root, &plan.links);
    say_rest();
    let question = if plan.links.len() == 1 {
        "Link it?"
    } else {
        "Link them?"
    };
    if !options.yes && !crate::apply::confirm(question) {
        say!("Nothing was changed.");
        return Ok(());
    }
    for link in &plan.links {
        crate::web::put_link(&mut store, &link.host, &link.folder, options.secure)?;
    }
    said(&store, &plan.links, options.secure)?;
    crate::web::apply_site_change(&store)
}

fn show(root: &Path, links: &[Link]) {
    let summary = format!(
        "{} app{} in {}",
        links.len(),
        if links.len() == 1 { "" } else { "s" },
        root.display()
    );
    if crate::out::json() {
        let changes = links.iter().map(|l| kiln_ops::Change {
            target: l.host.to_string(),
            before: None,
            after: Some(format!("{} in {}", l.driver.name(), l.folder.display())),
        });
        crate::out::preview(&kiln_ops::Preview {
            summary,
            changes: changes.collect(),
        });
        return;
    }
    say!("{summary}:");
    let wide = |of: &dyn Fn(&Link) -> usize| links.iter().map(of).max().unwrap_or(0);
    let host = wide(&|l| l.host.as_str().len());
    let kind = wide(&|l| l.driver.name().len());
    for l in links {
        let (name, driver) = (l.host.as_str(), l.driver.name());
        say!("  {name:host$}    {driver:kind$}    {}", at(&l.path));
    }
}

/// The new sites' addresses, and what each needs next.
fn said(store: &StateStore, links: &[Link], secure: bool) -> Result<(), String> {
    let urls = crate::web::site_urls(store);
    for link in links {
        let host = link.host.as_str();
        say!("{}", urls.get(host).map_or(host, String::as_str));
        let folder = link.folder.display();
        if link.driver.is_app() {
            let install = kiln_sites::app::plan(&link.folder)
                .ok()
                .and_then(|p| kiln_sites::app::missing_packages(&link.folder, &p));
            if let Some((install, folder)) = install {
                say!("  first `{install}` in {}", folder.display());
            }
            say!("  `kiln app start {host}` shows its command and starts it");
        } else if link.folder.join("composer.json").is_file()
            && !link.folder.join("vendor").join("autoload.php").is_file()
        {
            say!("  `kiln init \"{folder}\"` sets it up: packages, .env, key");
        }
    }
    if secure {
        crate::web::trust_hint()?;
    }
    if links.iter().any(|l| !crate::web::resolves(l.host.as_str())) {
        say!("Note: these names aren't in the hosts file yet; run `kiln hosts sync`.");
    }
    let hosts: Vec<String> = links.iter().map(|l| l.host.to_string()).collect();
    crate::coexist::note_shared_names(store, &hosts);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(path: &str, driver: Driver) -> Found {
        Found {
            folder: Path::new("/repo").join(path),
            path: path.to_owned(),
            driver,
        }
    }

    fn names(apps: Vec<Found>, taken: &Taken) -> (Vec<String>, Plan) {
        let tld = kiln_core::Tld::default();
        let plan = plan(apps, "shop", taken, |name| {
            HostName::new(&format!("{name}.test"), &tld).map_err(|e| e.to_string())
        });
        (
            plan.links.iter().map(|l| l.host.to_string()).collect(),
            plan,
        )
    }

    fn nobody() -> Taken {
        Taken {
            names: BTreeMap::new(),
            folders: BTreeMap::new(),
        }
    }

    #[test]
    fn apps_are_named_after_their_folder_and_repository() {
        let apps = vec![
            found("", Driver::Laravel),
            found("apps/My_Web", Driver::Next),
            found("apps/api", Driver::Go),
            found("services/api", Driver::Rust),
        ];
        assert_eq!(
            names(apps, &nobody()).0,
            [
                "shop.test",
                "my-web.shop.test",
                "api.shop.test",
                "services-api.shop.test"
            ]
        );
    }

    #[test]
    fn a_name_that_leads_elsewhere_is_never_taken_over() {
        let mut taken = nobody();
        taken
            .names
            .insert("shop.test".into(), "D:/Other/shop".into());
        taken
            .folders
            .insert(Path::new("/repo").join("apps/api"), "api.test".into());
        let apps = vec![
            found("", Driver::Laravel),
            found("apps/api", Driver::Go),
            found("apps/web", Driver::Next),
        ];
        let (links, plan) = names(apps, &taken);
        assert_eq!(links, ["web.shop.test"]);
        assert_eq!(plan.already, ["api.test is apps/api"]);
        assert!(plan.left[0].contains("shop.test leads to D:/Other/shop"));
    }

    #[test]
    fn a_folder_whose_name_cant_be_a_sites_is_left_and_said() {
        let (links, plan) = names(vec![found("apps/приложение", Driver::Go)], &nobody());
        assert_eq!(links, Vec::<String>::new());
        assert!(plan.left[0].contains("kiln link <name>"), "{:?}", plan.left);
    }
}
