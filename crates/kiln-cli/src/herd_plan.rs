//! What Kiln would do with the sites Laravel Herd has ([ADR 0101] §2): Herd's side as
//! `kiln_coexist::herd` read it, Kiln's own state, and the steps between the two. Nothing here
//! changes anything.
//!
//! [ADR 0101]: ../../../docs/adr/0101-moving-sites-from-herd.md

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use kiln_coexist::herd::{Herd, Php, Site};
use kiln_core::{HostName, Tld};
use kiln_runtime::Asked;
use kiln_sites::{Link, Resolved, Source};
use kiln_state::{PhpRecord, ProxyRecord, StateStore};
use kiln_web::ProxyTarget;

/// What Kiln has now.
#[derive(Debug, Clone, Default)]
pub struct Ours {
    pub tld: Tld,
    pub links: Vec<Link>,
    pub parked: Vec<PathBuf>,
    pub domains: BTreeMap<String, Vec<String>>,
    pub proxies: Vec<ProxyRecord>,
    pub pins: BTreeMap<String, String>,
    pub installed: Vec<PhpRecord>,
    pub default_php: Option<String>,
    /// The user chose that default; otherwise it is the newest version Kiln has.
    pub default_chosen: bool,
    /// Kiln has its certificate authority, without which no site has HTTPS.
    pub ca: bool,
}

impl Ours {
    pub fn read(store: &StateStore) -> Result<Self, String> {
        let installed = kiln_runtime::installed(store).map_err(|e| e.to_string())?;
        Ok(Self {
            tld: kiln_runtime::tld(store).map_err(|e| e.to_string())?,
            links: store
                .sites()
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|s| Link {
                    host: s.host,
                    project: s.root,
                    secure: s.secure,
                })
                .collect(),
            parked: store.parked().map_err(|e| e.to_string())?,
            domains: kiln_runtime::domains(store),
            proxies: store.proxies().map_err(|e| e.to_string())?,
            pins: store.isolations().map_err(|e| e.to_string())?,
            default_php: kiln_runtime::default_php(store, &installed)
                .map_err(|e| e.to_string())?
                .map(|p| p.version),
            default_chosen: store
                .setting(kiln_runtime::DEFAULT_KEY)
                .map_err(|e| e.to_string())?
                .is_some(),
            installed,
            ca: crate::apply::ca_store()?.root_exists(),
        })
    }

    /// The sites Kiln would serve with these folders parked too.
    fn with(&self, more: &[PathBuf]) -> Resolved {
        let mut parked = self.parked.clone();
        parked.extend(more.iter().cloned());
        let mut resolved = kiln_sites::resolve(&self.links, &parked, &self.tld);
        kiln_sites::add_domains(&mut resolved, &self.domains, &self.tld);
        resolved
    }

    fn has_php(&self, version: &str) -> bool {
        kiln_runtime::pick(&self.installed, version).is_some()
    }

    /// Kiln with this step taken.
    fn take(&mut self, step: &Step) {
        match step.clone() {
            Step::Park(folder) => self.parked.push(folder),
            Step::Link {
                host,
                folder,
                secure,
                ..
            } => {
                self.links.retain(|l| l.host != host.as_str());
                self.links.push(Link {
                    host: host.to_string(),
                    project: folder,
                    secure,
                });
            }
            Step::Name { main, name } => {
                let names = self.domains.entry(main.to_string()).or_default();
                names.push(name.to_string());
            }
            Step::Pin { host, php } => {
                self.pins.insert(host.to_string(), php);
            }
            Step::Proxy {
                host,
                target,
                secure,
                ..
            } => {
                self.proxies.retain(|p| p.host != host.as_str());
                self.proxies.push(ProxyRecord {
                    host: host.to_string(),
                    target: target.to_string(),
                    secure,
                });
            }
        }
    }

    /// Every name Kiln answers, and what it opens.
    fn answers(&self) -> BTreeMap<String, Answer> {
        let mut all: BTreeMap<String, Answer> = self
            .with(&[])
            .sites
            .iter()
            .map(|s| {
                let asks = asks_for(&s.project).map(|(php, _)| php);
                let answer = Answer {
                    opens: real(&s.project).display().to_string(),
                    main: s.alias_of.as_ref().map(ToString::to_string),
                    secure: s.secure,
                    php: self.pins.get(s.main_host().as_str()).cloned().or(asks),
                };
                (s.host.to_string(), answer)
            })
            .collect();
        for proxy in &self.proxies {
            let answer = Answer {
                opens: proxy.target.clone(),
                main: None,
                secure: proxy.secure,
                php: None,
            };
            all.insert(proxy.host.clone(), answer);
        }
        all
    }
}

/// What a name of Kiln's opens, and how.
#[derive(Debug, PartialEq, Eq)]
struct Answer {
    opens: String,
    /// The site it is another name of.
    main: Option<String>,
    secure: bool,
    php: Option<String>,
}

impl Answer {
    /// What is different for `host` afterwards, in words. `own`: it is what the plan's line is
    /// about, which has its HTTPS and PHP version already.
    fn turns_into(&self, host: &str, then: Option<&Self>, own: bool) -> Option<String> {
        let Some(then) = then else {
            return Some(format!(
                "{host} stops being a site in Kiln (today it opens {})",
                self.opens
            ));
        };
        if then.opens != self.opens {
            return Some(format!(
                "{host} will open {} (today it opens {})",
                then.opens, self.opens
            ));
        }
        match (&self.main, &then.main) {
            (now, then) if now == then => {}
            (Some(main), None) => {
                return Some(format!(
                    "{host} becomes a site of its own (today it is a name of {main})"
                ));
            }
            (_, Some(main)) => return Some(format!("{host} becomes a name of {main}")),
            (None, None) => {}
        }
        if own {
            return None;
        }
        match (self.secure, then.secure) {
            (false, true) => return Some(format!("{host} gets HTTPS too")),
            (true, false) => return Some(format!("{host} loses HTTPS")),
            _ => {}
        }
        (self.php != then.php).then(|| {
            let php = |php: &Option<String>| {
                php.as_ref()
                    .map_or_else(|| "Kiln's default PHP".to_owned(), |p| format!("PHP {p}"))
            };
            format!(
                "{host} will run {} (today {})",
                php(&then.php),
                php(&self.php)
            )
        })
    }
}

/// Adds to the plan what becomes different for names Kiln answers today, whatever the reason: the
/// steps say what is new, not what they take away.
fn say_what_turns(ours: &Ours, items: &mut [Item], notes: &mut Vec<String>) {
    let mut then = ours.clone();
    for step in items.iter().flat_map(|i| &i.steps) {
        then.take(step);
    }
    let then = then.answers();
    for (host, now) in ours.answers() {
        let at = items
            .iter()
            .position(|i| i.kind != Kind::Folder && i.state() != State::Blocked && i.id == host)
            .or_else(|| items.iter().position(|i| i.names.contains(&host)));
        let own = at.is_some_and(|n| items[n].id == host);
        let Some(mut turns) = now.turns_into(&host, then.get(&host), own) else {
            continue;
        };
        let keeps = ours.pins.contains_key(&host) || ours.domains.contains_key(&host);
        if keeps && then.get(&host).is_some_and(|a| a.opens != now.opens) {
            turns.push_str(", with the PHP version and other names it has in Kiln");
        }
        match at {
            Some(n) => items[n].notes.push(turns),
            None => notes.push(turns),
        }
    }
}

/// One change to Kiln's state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Park(PathBuf),
    Link {
        host: HostName,
        folder: PathBuf,
        secure: bool,
        /// Kiln has this link: only its HTTPS is new.
        had: bool,
        /// Its parked folder gives the site already.
        served: bool,
    },
    Name {
        main: HostName,
        name: HostName,
    },
    Pin {
        host: HostName,
        php: String,
    },
    Proxy {
        host: HostName,
        target: ProxyTarget,
        secure: bool,
        had: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Folder,
    Site,
    Proxy,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Self::Folder => "folder",
            Self::Site => "site",
            Self::Proxy => "proxy",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// There is something to do.
    Ready,
    /// Kiln has all of it.
    Have,
    /// It can't be brought over: `why` says so.
    Blocked,
}

impl State {
    pub fn word(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Have => "have",
            Self::Blocked => "blocked",
        }
    }
}

/// A parked folder, a project with its names, or a proxy.
#[derive(Debug, Clone)]
pub struct Item {
    pub kind: Kind,
    /// Its folder's path or its host: what the user names it by.
    pub id: String,
    pub folder: Option<PathBuf>,
    pub target: Option<String>,
    /// A project's other names, or the sites a folder gives.
    pub names: Vec<String>,
    pub https: bool,
    pub php: Option<String>,
    /// The version it has in Herd, when Kiln doesn't have it.
    pub lacks_php: Option<String>,
    /// It has HTTPS in Herd, and gets it here once Kiln has its certificates.
    pub https_waits: bool,
    /// Its PHP version is installed first, and that is all it needs.
    pub installs: bool,
    pub steps: Vec<Step>,
    /// What stays different, though the item itself is brought over.
    pub notes: Vec<String>,
    /// Projects of a folder that was chosen by itself which Kiln won't serve, and why.
    pub leaves_out: Vec<String>,
    pub why: Vec<String>,
}

impl Item {
    fn new(kind: Kind, id: String) -> Self {
        Self {
            kind,
            id,
            folder: None,
            target: None,
            names: Vec::new(),
            https: false,
            php: None,
            lacks_php: None,
            https_waits: false,
            installs: false,
            steps: Vec::new(),
            notes: Vec::new(),
            leaves_out: Vec::new(),
            why: Vec::new(),
        }
    }

    pub fn state(&self) -> State {
        if !self.why.is_empty() {
            State::Blocked
        } else if self.steps.is_empty() && !self.installs {
            State::Have
        } else {
            State::Ready
        }
    }

    /// What stays different, in words: its notes, and what Kiln doesn't have yet.
    pub fn differs(&self) -> Vec<String> {
        let mut words = Vec::new();
        if self.https_waits {
            words.push("HTTPS waits until Kiln has its certificates".to_owned());
        }
        if let Some(php) = self
            .lacks_php
            .as_ref()
            .filter(|p| self.php.as_ref() != Some(p))
        {
            words.push(format!(
                "runs Kiln's default PHP: Kiln has no PHP {php} yet"
            ));
        }
        words.extend(self.notes.iter().cloned());
        words.extend(self.leaves_out.iter().cloned());
        words
    }

    /// What its steps come to, in a few words each.
    pub fn does(&self) -> Vec<String> {
        let mut words = Vec::new();
        let mut names = Vec::new();
        for step in &self.steps {
            match step {
                Step::Park(_) => words.push(match self.names.len() {
                    0 => "each project put in it becomes a site".to_owned(),
                    1 => format!("its project becomes a site: {}", self.names[0]),
                    n => format!("its {n} projects become sites: {}", few(&self.names)),
                }),
                Step::Link {
                    folder,
                    secure,
                    served,
                    ..
                } => {
                    if !served {
                        words.push(format!("opens {}", folder.display()));
                    }
                    if *secure {
                        words.push("HTTPS".to_owned());
                    } else if *served {
                        words.push("a link of its own".to_owned());
                    }
                }
                Step::Name { name, .. } => names.push(name.to_string()),
                Step::Pin { php, .. } => words.push(format!("PHP {php}")),
                Step::Proxy {
                    target,
                    secure,
                    had,
                    ..
                } => {
                    if !had {
                        words.push(format!("goes on to {target}"));
                    }
                    if *secure {
                        words.push("HTTPS".to_owned());
                    }
                }
            }
        }
        if let Some(php) = self.lacks_php.as_ref().filter(|_| self.installs) {
            words.push(format!("PHP {php}"));
        }
        if !names.is_empty() {
            words.push(format!("also as {}", names.join(", ")));
        }
        words
    }
}

fn few(names: &[String]) -> String {
    const MOST: usize = 4;
    if names.len() <= MOST {
        return names.join(", ");
    }
    format!("{}…", names[..MOST].join(", "))
}

#[derive(Debug, Default)]
pub struct Plan {
    pub items: Vec<Item>,
    /// PHP versions sites of Herd's have to themselves, and Kiln doesn't have.
    pub php_missing: Vec<String>,
    /// Some site would have HTTPS if Kiln had its certificates.
    pub https_waits: bool,
    pub notes: Vec<String>,
    /// The line of PHP that is set as the default before a newer one is installed.
    pub default_stays: Option<String>,
}

/// A site Kiln serves, or will once the chosen folders are parked.
struct Served {
    host: HostName,
    folder: PathBuf,
    secure: bool,
    alias: bool,
    parked: Option<PathBuf>,
}

struct Planner<'a> {
    herd: &'a Herd,
    ours: &'a Ours,
    /// Versions that will be installed first.
    install: bool,
    served: Vec<Served>,
}

/// What Kiln would do. `chosen`: only these, by an item's id or one of its names; none means all
/// of them. `install`: PHP versions Kiln lacks are installed first.
///
/// # Errors
/// Something chosen isn't in Herd.
pub fn plan(herd: &Herd, ours: &Ours, chosen: &[String], install: bool) -> Result<Plan, String> {
    let mut asked: Vec<(&String, bool)> = chosen.iter().map(|c| (c, false)).collect();
    let mut wanted = |names: &[String]| {
        let mut any = asked.is_empty();
        for (ask, met) in &mut asked {
            if names.iter().any(|n| is_called(n, ask, herd, ours)) {
                *met = true;
                any = true;
            }
        }
        any
    };

    let mut items = Vec::new();
    // Folders first: what they serve needs no link.
    let folders: Vec<&PathBuf> = herd
        .parked
        .iter()
        .filter(|f| wanted(&[f.display().to_string()]))
        .collect();
    let new: Vec<PathBuf> = folders
        .iter()
        .filter(|f| f.is_dir() && !ours.parked.iter().any(|p| real(p) == real(f)))
        .map(|f| (*f).clone())
        .collect();
    let resolved = ours.with(&new);
    for path in &folders {
        let new = new.contains(path);
        items.push(folder(path, ours, &resolved, new, !chosen.is_empty()));
    }

    let planner = Planner {
        herd,
        ours,
        install,
        served: served(&resolved),
    };
    let mut projects: BTreeMap<&Path, Vec<&Site>> = BTreeMap::new();
    for site in &herd.sites {
        projects.entry(&site.folder).or_default().push(site);
    }
    let mut sites = Vec::new();
    for (folder, group) in projects {
        let called = |item: &Item| [item.names.as_slice(), std::slice::from_ref(&item.id)].concat();
        if chosen.is_empty() {
            sites.extend(planner.project(folder, &group, false));
            continue;
        }
        // One of its names was chosen: that name's site, and not the project's others.
        let mut made = planner.project(folder, &group, true);
        made.retain(|item| wanted(&called(item)));
        for site in &group {
            let host = planner.called(&site.name);
            let there = made.iter().any(|item| called(item).contains(&host));
            if !there && wanted(std::slice::from_ref(&host)) {
                made.push(planner.left_out(site, folder));
            }
        }
        sites.extend(made);
    }
    sites.sort_by(|a, b| a.id.cmp(&b.id));
    items.extend(sites);
    for proxy in &herd.proxies {
        if wanted(&[planner.called(&proxy.name)]) {
            items.push(planner.proxy(proxy));
        }
    }
    for (name, why) in &herd.gone {
        if wanted(&[planner.called(name)]) {
            let mut item = Item::new(Kind::Site, format!("{name}.{}", herd.tld));
            item.why.push(why.clone());
            items.push(item);
        }
    }
    if let Some((unknown, _)) = asked.iter().find(|(_, met)| !met) {
        return Err(format!(
            "Herd has no folder or site called {unknown} (see `kiln migrate sites --plan`)"
        ));
    }
    without_taken_names(&mut items);
    let mut notes = notes(herd, ours);
    say_what_turns(ours, &mut items, &mut notes);
    let php_missing: BTreeSet<String> = items.iter().filter_map(|i| i.lacks_php.clone()).collect();
    let default_stays = ours
        .default_php
        .as_ref()
        .filter(|_| install && !ours.default_chosen && !php_missing.is_empty())
        .map(|php| line_of(php).to_owned());
    Ok(Plan {
        php_missing: php_missing.into_iter().collect(),
        https_waits: items.iter().any(|i| i.https_waits),
        notes,
        default_stays,
        items,
    })
}

/// A folder doesn't give the sites whose name a proxy, or a link to another folder, takes.
fn without_taken_names(items: &mut [Item]) {
    let steps: Vec<Step> = items.iter().flat_map(|i| i.steps.clone()).collect();
    for item in items.iter_mut().filter(|i| i.kind == Kind::Folder) {
        let here = item.folder.clone();
        item.names.retain(|name| {
            !steps.iter().any(|step| match step {
                Step::Proxy { host, .. } => host.as_str() == name,
                Step::Link { host, folder, .. } => {
                    host.as_str() == name && folder.parent() != here.as_deref()
                }
                _ => false,
            })
        });
    }
}

/// `8.4` of `8.4.27`.
fn line_of(version: &str) -> &str {
    version
        .match_indices('.')
        .nth(1)
        .map_or(version, |(at, _)| &version[..at])
}

/// Whether `asked` names `name`: a folder however its path is written, or a host with Kiln's
/// ending, with Herd's, or with none.
fn is_called(name: &str, asked: &str, herd: &Herd, ours: &Ours) -> bool {
    if Path::new(asked).is_absolute() {
        return real(Path::new(name)) == real(Path::new(asked));
    }
    let asked = asked.to_ascii_lowercase();
    let (theirs, kilns) = (format!(".{}", herd.tld), format!(".{}", ours.tld));
    if name == asked {
        return true;
    }
    let Some(bare) = name
        .strip_suffix(&kilns)
        .or_else(|| name.strip_suffix(&theirs))
    else {
        return false;
    };
    // `shop.test` is the site shop, not one Herd calls shop.test.test.
    let bare_too = !bare.ends_with(&kilns) && !bare.ends_with(&theirs);
    (bare == asked && bare_too) || format!("{bare}{theirs}") == asked
}

/// What is true of all of it.
fn notes(herd: &Herd, ours: &Ours) -> Vec<String> {
    let mut notes = Vec::new();
    if herd.tld != ours.tld.as_str() {
        notes.push(format!(
            "Herd's names end in .{}, Kiln's in .{}: each site gets Kiln's ending",
            herd.tld, ours.tld
        ));
    }
    if let (Some(theirs), Some(default)) = (&herd.php, &ours.default_php)
        && !default.starts_with(&format!("{theirs}."))
    {
        let first = if ours.has_php(theirs) {
            String::new()
        } else {
            format!("`kiln php install {theirs}`, then ")
        };
        notes.push(format!(
            "Herd's sites run on PHP {theirs} unless they have one of their own, and Kiln's on {default}: {first}`kiln php default {theirs}` makes them the same"
        ));
    }
    if let (Some(theirs), None) = (&herd.php, &ours.default_php) {
        notes.push(format!(
            "Kiln has no PHP yet: `kiln php install {theirs}` gets the one Herd uses"
        ));
    }
    for parked in &ours.parked {
        if std::fs::read_dir(parked).is_err() {
            notes.push(format!(
                "{} is parked in Kiln and can't be read now: a name here may turn out to be one of its sites'",
                parked.display()
            ));
        }
    }
    notes.extend(herd.problems.iter().cloned());
    notes
}

/// The PHP a project's own files ask for, and which file it was (ADR 0106). `composer.json` counts
/// only where the default doesn't meet it: a version of the site's own in Herd says more.
fn asks_for(project: &Path) -> Option<(String, &'static str)> {
    let manifest = kiln_sites::manifest::read(project).ok().flatten();
    if let Some(php) = manifest.and_then(|m| m.php) {
        return Some((php, Asked::KilnToml.name()));
    }
    kiln_runtime::php_version_file(project).map(|php| (php, Asked::PhpVersion.name()))
}

/// A folder as it is on disk, to compare.
fn real(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).map_or_else(|_| path.to_owned(), crate::web::strip_verbatim)
}

fn served(resolved: &Resolved) -> Vec<Served> {
    resolved
        .sites
        .iter()
        .map(|s| Served {
            host: s.host.clone(),
            folder: real(&s.project),
            secure: s.secure,
            alias: s.alias_of.is_some(),
            parked: match &s.source {
                Source::Parked(folder) => Some(real(folder)),
                Source::Link => None,
            },
        })
        .collect()
}

/// `alone`: not everything of Herd's is in the plan, so a project's own line may not be.
fn folder(path: &Path, ours: &Ours, resolved: &Resolved, new: bool, alone: bool) -> Item {
    let mut item = Item::new(Kind::Folder, path.display().to_string());
    item.folder = Some(path.to_owned());
    match std::fs::metadata(path) {
        Ok(found) if found.is_dir() => {}
        Ok(_) => item.why.push("it isn't a folder".to_owned()),
        Err(e) => item.why.push(format!(
            "the folder {}",
            kiln_coexist::herd::why_not(path, &e)
        )),
    }
    if !item.why.is_empty() {
        return item;
    }
    let here = real(path);
    item.names = resolved
        .sites
        .iter()
        .filter(|s| s.alias_of.is_none())
        .filter(|s| matches!(&s.source, Source::Parked(p) if real(p) == here))
        .filter(|s| !ours.proxies.iter().any(|p| p.host == s.host.as_str()))
        .map(|s| s.host.to_string())
        .collect();
    if new {
        item.steps.push(Step::Park(path.to_owned()));
        for skipped in &resolved.skipped {
            let name = skipped
                .folder
                .file_name()
                .unwrap_or_default()
                .to_string_lossy();
            if skipped.folder.parent().is_none_or(|p| real(p) != here) {
                continue;
            }
            let line = format!("not {name}: {}", skipped.reason);
            if HostName::new(&format!("{name}.{}", ours.tld), &ours.tld).is_err() {
                item.notes.push(line);
            } else if alone {
                // Otherwise the name has a line of its own.
                item.leaves_out.push(line);
            }
        }
    }
    item
}

/// How well a name does as the main one of its project: the folder's own first, then the
/// shortest.
fn rank(site: &Site) -> (bool, bool, usize, &str) {
    let folder = site
        .folder
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase());
    (
        site.linked,
        folder.as_deref() != Some(site.name.as_str()),
        site.name.len(),
        &site.name,
    )
}

impl Planner<'_> {
    /// Herd's names never have their ending: a link called `shop.test` is shop.test.test.
    fn host(&self, name: &str) -> Result<HostName, String> {
        HostName::new(&format!("{name}.{}", self.ours.tld), &self.ours.tld)
            .map_err(|e| e.to_string())
    }

    /// The host an item for `name` has as its id.
    fn called(&self, name: &str) -> String {
        self.host(name)
            .map_or_else(|_| format!("{name}.{}", self.herd.tld), |h| h.to_string())
    }

    /// A name that was asked for by itself, and can't come.
    fn left_out(&self, site: &Site, folder: &Path) -> Item {
        let mut item = Item::new(Kind::Site, self.called(&site.name));
        item.folder = Some(folder.to_owned());
        item.why.push(match self.host(&site.name) {
            Ok(host) => self
                .taken(&host, Some(folder))
                .unwrap_or_else(|| "it can't be brought over by itself".to_owned()),
            Err(e) => e,
        });
        item
    }

    fn at(&self, host: &HostName) -> Option<&Served> {
        self.served.iter().find(|s| &s.host == host)
    }

    /// Why `host` can't open `folder`: Kiln uses the name for something else. A folder parked in
    /// Herd too may lose a name to a link or a proxy, as it does there.
    fn taken(&self, host: &HostName, folder: Option<&Path>) -> Option<String> {
        if folder.is_some()
            && let Some(proxy) = self.ours.proxies.iter().find(|p| p.host == host.as_str())
        {
            return Some(format!("Kiln has {host} as a proxy to {}", proxy.target));
        }
        let there = self.at(host)?;
        if Some(there.folder.as_path()) == folder || self.as_in_herd(there) {
            return None;
        }
        Some(format!(
            "Kiln already serves {host} from {}",
            there.folder.display()
        ))
    }

    /// Herd has this name for another folder: it means that one, not Kiln's site here.
    fn elsewhere(&self, host: &HostName, folder: &Path) -> bool {
        let is = |name: &str| self.host(name).as_ref() == Ok(host);
        let sites = &self.herd.sites;
        sites.iter().any(|s| s.folder != folder && is(&s.name))
            || self.herd.proxies.iter().any(|p| is(&p.name))
            || self.herd.gone.iter().any(|(name, _)| is(name))
    }

    fn as_in_herd(&self, there: &Served) -> bool {
        !there.alias
            && there
                .parked
                .as_ref()
                .is_some_and(|p| self.herd.parked.iter().any(|h| &real(h) == p))
    }

    /// A project's names in Herd: one site with its other names, and one more for each name whose
    /// HTTPS or PHP the first can't have for it. Nothing when its parked folder is all it needs.
    fn project(&self, folder: &Path, group: &[&Site], chosen: bool) -> Vec<Item> {
        let mut group = group.to_vec();
        group.sort_by_key(|s| rank(s));
        // A parked project whose name one of Kiln's proxies has isn't served.
        let main_here = |s: &&Served| {
            s.folder == folder
                && !s.alias
                && !self.ours.proxies.iter().any(|p| p.host == s.host.as_str())
        };
        let mains = |host: &HostName| {
            self.served
                .iter()
                .filter(main_here)
                .any(|s| &s.host == host)
        };
        let known: Vec<(&Site, HostName)> = group
            .iter()
            .filter_map(|s| Some((*s, self.host(&s.name).ok()?)))
            .collect();
        let mut invalid: Vec<String> = group
            .iter()
            .filter_map(|s| {
                let e = self.host(&s.name).err()?;
                Some(format!("not {}.{}: {e}", s.name, self.herd.tld))
            })
            .collect();
        // Kiln's own main site for this folder, by one of Herd's names or by another.
        let there = known
            .iter()
            .find(|(_, h)| mains(h))
            .map(|(s, h)| (Some(*s), h.clone()))
            .or_else(|| {
                self.served
                    .iter()
                    .filter(main_here)
                    .find(|s| !self.elsewhere(&s.host, folder))
                    .map(|s| (None, s.host.clone()))
            });
        // A name Kiln uses for something else has a line that says so; the others go on.
        let (taken, known): (Vec<_>, Vec<_>) = known
            .into_iter()
            .partition(|(_, h)| self.taken(h, Some(folder)).is_some());
        let taken = taken.iter().map(|(s, h)| self.site(h, folder, Some(s)));
        let mut items: Vec<Item> = taken.collect();
        let Some((site, main)) =
            there.or_else(|| known.first().map(|(s, h)| (Some(*s), h.clone())))
        else {
            if !items.is_empty() {
                return items;
            }
            let first = group[0];
            if !first.linked && !chosen {
                return Vec::new(); // its folder says so
            }
            let mut item = Item::new(Kind::Site, format!("{}.{}", first.name, self.herd.tld));
            item.folder = Some(folder.to_owned());
            item.why = invalid;
            return vec![item];
        };

        let has_https = self
            .at(&main)
            .is_some_and(|s| s.secure && s.folder == folder);
        let https = has_https || site.is_some_and(|s| s.https);
        let php = site.map_or(Php::Global, |s| s.php.clone());
        let (apart, names): (Vec<_>, Vec<_>) =
            known
                .iter()
                .filter(|(_, h)| h != &main)
                .partition(|(s, h)| match self.at(h) {
                    // A name of this site in Kiln already: it stays one.
                    Some(there) if there.folder == folder && there.alias => false,
                    Some(_) => true,
                    None => s.php != php || (s.https && !https),
                });

        let mut item = self.site(&main, folder, site);
        if item.why.is_empty() {
            self.name_too(&mut item, &main, folder, &names, (https, &php));
        }
        item.notes.append(&mut invalid);
        let apart: Vec<Item> = apart
            .into_iter()
            .map(|(s, host)| self.site(host, folder, Some(s)))
            .collect();
        self.keep_worktree(&mut item, &main, folder, &apart);
        // What its parked folder already gives it isn't worth a line.
        let plain = site.is_some_and(|s| !s.linked && !s.https && s.php == Php::Global);
        let nothing = item.steps.is_empty()
            && item.names.is_empty()
            && item.notes.is_empty()
            && item.why.is_empty();
        if chosen || !(plain && nothing) {
            items.push(item);
        }
        items.extend(apart);
        items
    }

    /// Kiln serves a Git worktree under its links alone once it has one (ADR 0098), so its folder's
    /// own name needs a link as well when another of its names gets one.
    fn keep_worktree(&self, item: &mut Item, main: &HostName, folder: &Path, apart: &[Item]) {
        let links = |item: &Item| item.steps.iter().any(|s| matches!(s, Step::Link { .. }));
        if kiln_sites::is_worktree(folder)
            && self.at(main).is_some_and(|s| s.parked.is_some())
            && apart.iter().any(links)
            && !links(item)
        {
            item.steps.insert(
                0,
                Step::Link {
                    host: main.clone(),
                    folder: folder.to_owned(),
                    secure: item.https,
                    had: false,
                    served: true,
                },
            );
        }
    }

    /// The project's other names in Herd, as other names of `main`, which has or gets `https` and
    /// `php`.
    fn name_too(
        &self,
        item: &mut Item,
        main: &HostName,
        folder: &Path,
        names: &[&(&Site, HostName)],
        (https, php): (bool, &Php),
    ) {
        let has_https = self
            .at(main)
            .is_some_and(|s| s.secure && s.folder == folder);
        let mut upgraded = Vec::new();
        for (s, host) in names {
            if self.at(host).is_some() {
                item.names.push(host.to_string());
                if s.php != *php || (s.https && !https) {
                    item.notes.push(format!(
                        "{host} stays a name of {main} in Kiln, with its HTTPS and PHP; in Herd it has its own"
                    ));
                }
                continue;
            }
            item.names.push(host.to_string());
            item.steps.push(Step::Name {
                main: main.clone(),
                name: host.clone(),
            });
            if !s.https && https {
                upgraded.push(host.to_string());
            }
        }
        if !upgraded.is_empty() && (has_https || self.ours.ca) {
            item.notes.push(format!(
                "{} {} HTTPS too, which Herd didn't give {}",
                upgraded.join(", "),
                if upgraded.len() == 1 { "gets" } else { "get" },
                if upgraded.len() == 1 { "it" } else { "them" }
            ));
        }
    }

    /// One host for a folder, with its HTTPS and PHP version. `site` is Herd's, if it has the name.
    fn site(&self, host: &HostName, folder: &Path, site: Option<&Site>) -> Item {
        let mut item = Item::new(Kind::Site, host.to_string());
        item.folder = Some(folder.to_owned());
        if let Some(why) = self.taken(host, Some(folder)) {
            item.why.push(why);
            return item;
        }
        let there = self.at(host).filter(|s| s.folder == folder);
        let (has, secure) = (there.is_some(), there.is_some_and(|s| s.secure));
        let linked = self.ours.links.iter().any(|l| l.host == host.as_str());
        item.https = secure;
        let wants_https = site.is_some_and(|s| s.https) && !secure;
        item.https_waits = wants_https && !self.ours.ca;
        if !has || (wants_https && self.ours.ca) {
            item.https |= wants_https && self.ours.ca;
            item.steps.push(Step::Link {
                host: host.clone(),
                folder: folder.to_owned(),
                secure: item.https,
                had: has && linked,
                served: has,
            });
        }
        match site.map(|s| &s.php) {
            None | Some(Php::Global) => {}
            Some(Php::Unknown) => item.notes.push(
                "Herd may give it a PHP version of its own: its settings aren't written as Kiln knows them, so `herd isolated` has to say".to_owned(),
            ),
            Some(Php::Own(php)) => self.pin(&mut item, host, php, asks_for(folder)),
        }
        item
    }

    fn pin(&self, item: &mut Item, host: &HostName, php: &str, asks: Option<(String, &str)>) {
        let same = |have: &str| have == php || have.starts_with(&format!("{php}."));
        if let Some(pin) = self.ours.pins.get(host.as_str()) {
            item.php = Some(pin.clone());
            if !same(pin) {
                item.notes.push(format!(
                    "stays on PHP {pin}, as set in Kiln; Herd has {php}"
                ));
            }
            if !self.ours.has_php(pin) {
                item.notes.push(format!(
                    "is set to PHP {pin} in Kiln, which isn't installed: it runs the default"
                ));
            }
            return;
        }
        if let Some((asks, file)) = asks {
            if !same(&asks) {
                item.notes.push(format!(
                    "its {file} asks for PHP {asks}, and Kiln goes by that; Herd has {php}"
                ));
            }
            if self.ours.has_php(&asks) {
                item.php = Some(asks);
                return;
            }
            // Installed, it needs nothing more.
            item.installs = self.install;
            item.php = self.install.then(|| asks.clone());
            item.lacks_php = Some(asks);
            return;
        }
        if !self.ours.has_php(php) {
            item.lacks_php = Some(php.to_owned());
            if !self.install {
                return;
            }
        }
        item.php = Some(php.to_owned());
        item.steps.push(Step::Pin {
            host: host.clone(),
            php: php.to_owned(),
        });
    }

    fn proxy(&self, proxy: &kiln_coexist::herd::Proxy) -> Item {
        let mut item = Item::new(Kind::Proxy, format!("{}.{}", proxy.name, self.herd.tld));
        let to = proxy.targets.first().map_or("", String::as_str);
        item.target = Some(to.to_owned());
        let (host, target) = match (self.host(&proxy.name), ProxyTarget::parse(to)) {
            (Ok(host), Ok(target)) => (host, target),
            (host, target) => {
                item.why.extend(host.err());
                item.why.extend(target.err().map(|e| e.to_string()));
                return item;
            }
        };
        item.id = host.to_string();
        item.target = Some(target.to_string());
        let there = self.ours.proxies.iter().find(|p| p.host == host.as_str());
        if let Some(there) = there {
            if there.target != target.to_string() {
                item.why
                    .push(format!("Kiln has {host} as a proxy to {}", there.target));
                return item;
            }
        } else if let Some(why) = self.taken(&host, None) {
            item.why.push(why);
            return item;
        }
        if proxy.targets.len() > 1 {
            item.notes.push(format!(
                "Herd's settings also send parts of it to {}: Kiln sends all of it to the first",
                proxy.targets[1..].join(", ")
            ));
        }
        let secure = there.is_some_and(|p| p.secure);
        item.https_waits = proxy.https && !secure && !self.ours.ca;
        let turn_on = proxy.https && !secure && self.ours.ca;
        item.https = secure || turn_on;
        if there.is_none() || turn_on {
            item.steps.push(Step::Proxy {
                host,
                target,
                secure: item.https,
                had: there.is_some(),
            });
        }
        item
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kiln_coexist::herd::Proxy;

    struct Desk {
        dir: tempfile::TempDir,
        herd: Herd,
        ours: Ours,
    }

    impl Desk {
        /// Herd with `code` parked, and these projects in it.
        fn new(projects: &[&str]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let mut desk = Self {
                herd: Herd {
                    tld: "test".into(),
                    ..Herd::default()
                },
                ours: Ours {
                    ca: true,
                    default_chosen: true,
                    ..Ours::default()
                },
                dir,
            };
            let code = desk.folder("code");
            for name in projects {
                let folder = desk.folder(&format!("code/{name}"));
                desk.serve(name, folder, false);
            }
            desk.herd.parked.push(code);
            desk
        }

        /// A folder, made if it isn't there, in full.
        fn folder(&self, path: &str) -> PathBuf {
            let folder = path
                .split('/')
                .fold(self.dir.path().to_owned(), |p, n| p.join(n));
            std::fs::create_dir_all(&folder).unwrap();
            real(&folder)
        }

        fn serve(&mut self, name: &str, folder: PathBuf, linked: bool) -> &mut Site {
            self.herd.sites.push(Site {
                name: name.into(),
                folder,
                linked,
                https: false,
                php: Php::Global,
            });
            self.herd.sites.last_mut().unwrap()
        }

        fn link(&mut self, name: &str, project: &str) -> &mut Site {
            let folder = self.folder(project);
            self.serve(name, folder, true)
        }

        fn has_php(&mut self, version: &str) {
            self.ours.installed.push(PhpRecord {
                version: version.into(),
                dir: PathBuf::new(),
                archive: String::new(),
                sha256: String::new(),
            });
        }

        fn plan(&self) -> Plan {
            plan(&self.herd, &self.ours, &[], false).unwrap()
        }

        /// A project's `kiln.toml`.
        fn asks(&self, project: &str, toml: &str) {
            std::fs::write(self.folder(project).join("kiln.toml"), toml).unwrap();
        }

        /// Carried out, the plan leaves nothing to do, and every line had an id of its own.
        fn settles(&mut self) {
            let ids: Vec<String> = self.plan().items.into_iter().map(|i| i.id).collect();
            let unique: BTreeSet<&String> = ids.iter().collect();
            assert_eq!(unique.len(), ids.len(), "{ids:?}");
            self.carried_out();
            let left = self.plan();
            assert!(
                left.items.iter().all(|i| i.state() != State::Ready),
                "{:?}",
                lines(&left)
            );
        }

        /// Kiln once the plan was carried out.
        fn carried_out(&mut self) {
            for step in self.plan().items.iter().flat_map(|i| &i.steps) {
                self.ours.take(step);
            }
        }
    }

    /// Each item as `id state: what it does; notes`.
    fn lines(plan: &Plan) -> Vec<String> {
        plan.items
            .iter()
            .map(|i| {
                let id = Path::new(&i.id).file_name().unwrap().to_string_lossy();
                let mut words = if i.kind == Kind::Folder {
                    Vec::new()
                } else {
                    i.does()
                };
                // A temporary folder's path isn't the same twice.
                words.retain(|w| !w.starts_with("opens "));
                words.extend(i.differs());
                words.extend(i.why.iter().cloned());
                format!("{id} {}: {}", i.state().word(), words.join("; "))
            })
            .collect()
    }

    fn proxy(name: &str, target: &str, https: bool) -> Proxy {
        Proxy {
            name: name.into(),
            targets: vec![target.into()],
            https,
        }
    }

    #[test]
    fn a_second_time_there_is_nothing_left_to_do() {
        let mut desk = Desk::new(&["blog", "shop", "vite"]);
        desk.has_php("8.2.9");
        desk.herd.sites[1].https = true;
        desk.herd.sites[1].php = Php::Own("8.2".into());
        let shop = desk.link("api.shop", "code/shop");
        (shop.https, shop.php) = (true, Php::Own("8.2".into()));
        desk.link("old.shop", "code/shop");
        desk.link("far", "elsewhere/far");
        desk.link("admin.far", "elsewhere/far").https = true;
        desk.herd.sites.retain(|s| s.name != "vite");
        desk.herd.proxies = vec![proxy("vite", "http://localhost:5173", true)];

        let first = desk.plan();
        assert_eq!(
            lines(&first)[1..],
            [
                "admin.far.test ready: HTTPS",
                "far.test ready: ",
                "old.shop.test ready: ",
                "shop.test ready: HTTPS; PHP 8.2; also as api.shop.test",
                "vite.test ready: goes on to http://localhost:5173; HTTPS",
            ]
        );
        assert_eq!(
            first.items[0].names,
            ["blog.test", "shop.test"],
            "vite.test goes on to the proxy"
        );

        desk.carried_out();
        let second = desk.plan();
        assert!(
            second.items.iter().all(|i| i.state() == State::Have),
            "{:?}",
            lines(&second)
        );
        assert!(!second.https_waits && second.php_missing.is_empty());
    }

    #[test]
    fn a_folders_other_names_belong_to_its_site() {
        let mut desk = Desk::new(&["shop"]);
        desk.herd.sites[0].https = true;
        desk.link("api.shop", "code/shop");
        assert_eq!(
            lines(&desk.plan())[1],
            "shop.test ready: HTTPS; also as api.shop.test; api.shop.test gets HTTPS too, which Herd didn't give it"
        );
        // Kiln has the folder under a name of its own: Herd's become names of that site.
        desk.ours.links.push(Link {
            host: "store.test".into(),
            project: desk.folder("code/shop"),
            secure: true,
        });
        desk.herd.parked.clear();
        desk.herd.sites.remove(0);
        assert_eq!(
            lines(&desk.plan()),
            [
                "store.test ready: also as api.shop.test; api.shop.test gets HTTPS too, which Herd didn't give it"
            ]
        );
    }

    #[test]
    fn nothing_of_kilns_is_replaced() {
        let mut desk = Desk::new(&["blog", "shop"]);
        let mine = desk.folder("mine");
        for host in ["blog.test", "far.test", "vite.test"] {
            desk.ours.links.push(Link {
                host: host.into(),
                project: mine.clone(),
                secure: false,
            });
        }
        desk.ours.proxies.push(ProxyRecord {
            host: "api.test".into(),
            target: "http://localhost:1".into(),
            secure: false,
        });
        desk.ours.pins.insert("shop.test".into(), "8.3".into());
        desk.has_php("8.2.9");
        desk.has_php("8.3.1");
        desk.herd.sites[0].https = true;
        desk.herd.sites[1].php = Php::Own("8.2".into());
        desk.link("far", "elsewhere/far");
        desk.herd.proxies = vec![
            proxy("api", "http://localhost:2", false),
            proxy("lan", "http://192.168.1.5:80", false),
            proxy("vite", "http://localhost:5173", false),
        ];
        let text = lines(&desk.plan());
        let from = format!("from {}", mine.display());
        assert_eq!(text[0], "code ready: ", "each name has its own line");
        assert_eq!(
            text[1],
            format!("blog.test blocked: Kiln already serves blog.test {from}")
        );
        assert_eq!(
            text[2],
            format!("far.test blocked: Kiln already serves far.test {from}")
        );
        assert_eq!(
            text[3],
            "shop.test have: stays on PHP 8.3, as set in Kiln; Herd has 8.2"
        );
        assert_eq!(
            text[4],
            "api.test blocked: Kiln has api.test as a proxy to http://localhost:1"
        );
        assert!(text[5].starts_with("lan.test blocked: "), "{text:?}");
        assert_eq!(
            text[6],
            format!("vite.test blocked: Kiln already serves vite.test {from}")
        );
    }

    #[test]
    fn a_link_wins_over_a_folder_parked_in_both_as_it_does_in_herd() {
        let mut desk = Desk::new(&["blog"]);
        desk.herd.sites.clear();
        desk.link("blog", "elsewhere/blog");
        desk.ours.parked = desk.herd.parked.clone();
        let text = lines(&desk.plan());
        assert_eq!(text[0], "code have: ");
        assert_eq!(
            text[1],
            format!(
                "blog.test ready: blog.test will open {} (today it opens {})",
                desk.folder("elsewhere/blog").display(),
                desk.folder("code/blog").display()
            )
        );
        desk.settles();
        desk.ours.links.clear();
        // Parked only in Kiln, it is Kiln's.
        desk.herd.parked.clear();
        assert!(lines(&desk.plan())[0].starts_with("blog.test blocked: "));
    }

    #[test]
    fn a_name_the_user_gave_a_site_isnt_taken_by_a_folder_without_a_word() {
        let mut desk = Desk::new(&["shop", "admin"]);
        let mine = desk.folder("mine");
        desk.ours.links.push(Link {
            host: "mine.test".into(),
            project: mine.clone(),
            secure: false,
        });
        let names = vec!["admin.test".to_owned()];
        desk.ours.domains.insert("mine.test".into(), names);
        let text = lines(&desk.plan());
        let said = format!(
            "admin.test will open {} (today it opens {})",
            desk.folder("code/admin").display(),
            mine.display()
        );
        assert_eq!(text, [format!("code ready: {said}")]);
    }

    #[test]
    fn a_project_comes_under_the_names_that_are_free() {
        let mut desk = Desk::new(&["shop"]);
        desk.link("api.shop", "code/shop");
        let proxy = |host: &str| ProxyRecord {
            host: host.into(),
            target: "http://localhost:1".into(),
            secure: false,
        };
        desk.ours.proxies.push(proxy("shop.test"));
        let text = lines(&desk.plan());
        assert_eq!(
            text[1..],
            [
                "api.shop.test ready: ",
                "shop.test blocked: Kiln has shop.test as a proxy to http://localhost:1"
            ]
        );
        desk.settles();
    }

    #[test]
    fn a_folder_chosen_alone_says_which_projects_it_leaves_out() {
        let mut desk = Desk::new(&["blog", "admin"]);
        let mine = desk.folder("mine");
        desk.ours.links.push(Link {
            host: "blog.test".into(),
            project: mine,
            secure: false,
        });
        let code = desk.folder("code").display().to_string();
        let one = plan(&desk.herd, &desk.ours, &[code], false).unwrap();
        assert!(
            one.items[0].leaves_out[0].starts_with("not blog: "),
            "{:?}",
            one.items
        );
    }

    #[test]
    fn a_link_that_ends_like_a_host_isnt_that_host() {
        let mut desk = Desk::new(&["shop"]);
        desk.herd.sites[0].https = true;
        desk.link("shop.test", "elsewhere/other");
        let text = lines(&desk.plan());
        assert_eq!(
            text,
            [
                "code ready: ",
                "shop.test ready: HTTPS",
                "shop.test.test ready: "
            ]
        );
        let one = plan(&desk.herd, &desk.ours, &["shop.test".into()], false).unwrap();
        assert_eq!(lines(&one).len(), 1);
        desk.settles();
    }

    #[test]
    fn an_other_name_in_kiln_stays_one_and_the_difference_is_said() {
        let mut desk = Desk::new(&["shop"]);
        desk.has_php("8.1.9");
        desk.link("api.shop", "code/shop").php = Php::Own("8.1".into());
        desk.asks("code/shop", "[site]\naliases = [\"api.shop\"]\n");
        let text = lines(&desk.plan());
        assert_eq!(text.len(), 2, "{text:?}");
        assert!(
            text[1].starts_with("shop.test have: api.shop.test stays a name of shop.test"),
            "{text:?}"
        );
        desk.settles();
    }

    #[test]
    fn a_worktree_keeps_the_name_of_its_folder() {
        let mut desk = Desk::new(&["shop-fix"]);
        std::fs::write(desk.folder("code/shop-fix").join(".git"), "gitdir: x").unwrap();
        desk.link("fix.shop", "code/shop-fix").https = true;
        let text = lines(&desk.plan());
        assert_eq!(
            text[1..],
            [
                "fix.shop.test ready: HTTPS",
                "shop-fix.test ready: a link of its own"
            ]
        );
        desk.settles();
        assert!(desk.ours.answers().contains_key("shop-fix.test"));

        // Chosen alone, it says what becomes of the other.
        let mut desk = Desk::new(&["shop-fix"]);
        std::fs::write(desk.folder("code/shop-fix").join(".git"), "gitdir: x").unwrap();
        desk.link("fix.shop", "code/shop-fix").https = true;
        desk.ours.parked = desk.herd.parked.clone();
        let one = plan(&desk.herd, &desk.ours, &["fix.shop".into()], false).unwrap();
        assert!(
            one.notes[0].contains("shop-fix.test stops being a site"),
            "{:?}",
            one.notes
        );
    }

    #[test]
    fn a_plain_project_whose_name_kiln_uses_is_said() {
        let mut desk = Desk::new(&["api"]);
        desk.ours.parked = desk.herd.parked.clone();
        desk.ours.proxies.push(ProxyRecord {
            host: "api.test".into(),
            target: "http://localhost:1".into(),
            secure: false,
        });
        assert_eq!(
            lines(&desk.plan())[1],
            "api.test blocked: Kiln has api.test as a proxy to http://localhost:1"
        );
    }

    #[test]
    fn the_php_a_project_asks_for_is_installed_and_others_stay_on_theirs() {
        let mut desk = Desk::new(&["shop"]);
        desk.has_php("8.4.27");
        desk.ours.default_php = Some("8.4.27".into());
        desk.ours.default_chosen = false;
        desk.herd.sites[0].php = Php::Own("8.2".into());
        desk.asks("code/shop", "[php]\nversion = \"8.5\"\n");
        let plan = |install| super::plan(&desk.herd, &desk.ours, &[], install).unwrap();
        let without = plan(false);
        assert_eq!(without.php_missing, ["8.5"]);
        assert_eq!(without.items[1].state(), State::Have);
        let with = plan(true);
        assert_eq!(with.items[1].state(), State::Ready);
        assert_eq!(with.items[1].does(), ["PHP 8.5"]);
        assert!(with.items[1].steps.is_empty(), "its file has the version");
        // `.php-version` counts too, after kiln.toml.
        std::fs::remove_file(desk.folder("code/shop").join("kiln.toml")).unwrap();
        std::fs::write(desk.folder("code/shop").join(".php-version"), "8.4\n").unwrap();
        let by_file = super::plan(&desk.herd, &desk.ours, &[], false).unwrap();
        assert_eq!(
            lines(&by_file)[1],
            "shop.test have: its .php-version asks for PHP 8.4, and Kiln goes by that; Herd has 8.2"
        );
        assert_eq!(with.default_stays.as_deref(), Some("8.4"));
    }

    #[test]
    fn what_kiln_lacks_is_said_and_brought_later() {
        let mut desk = Desk::new(&["shop", "odd"]);
        desk.ours.ca = false;
        desk.herd.sites[0].https = true;
        desk.herd.sites[0].php = Php::Own("7.4".into());
        desk.herd.sites[1].php = Php::Unknown;
        desk.herd.gone = vec![("old".into(), "its folder is gone".into())];
        desk.herd.php = Some("8.4".into());
        desk.ours.default_php = Some("8.5.1".into());
        desk.herd.tld = "localhost".into();
        let gone = desk.dir.path().join("gone");
        desk.herd.parked.push(gone);
        let plan = desk.plan();
        let text = lines(&plan);
        assert_eq!(text[1], "gone blocked: the folder is gone");
        assert!(
            text[2].starts_with("odd.test have: Herd may give it"),
            "{text:?}"
        );
        assert_eq!(
            text[3],
            "shop.test have: HTTPS waits until Kiln has its certificates; runs Kiln's default PHP: Kiln has no PHP 7.4 yet"
        );
        assert_eq!(text[4], "old.localhost blocked: its folder is gone");
        assert!(plan.https_waits);
        assert_eq!(plan.php_missing, ["7.4"]);
        assert!(plan.notes[0].contains(".localhost"), "{:?}", plan.notes);
        assert!(plan.notes[1].contains("`kiln php install 8.4`, then `kiln php default 8.4`"));

        // Installed first, it is pinned.
        let with = super::plan(&desk.herd, &desk.ours, &[], true).unwrap();
        assert!(lines(&with)[3].contains("PHP 7.4;"), "{:?}", lines(&with));
        // Kiln has it now, and its certificates.
        desk.has_php("7.4.33");
        desk.ours.ca = true;
        assert_eq!(lines(&desk.plan())[3], "shop.test ready: HTTPS; PHP 7.4");
    }

    #[test]
    fn only_what_was_named_is_brought() {
        let mut desk = Desk::new(&["blog", "shop"]);
        desk.link("api.shop", "code/shop");
        let chosen = |names: &[&str]| {
            let names: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
            plan(&desk.herd, &desk.ours, &names, false).map(|p| lines(&p))
        };
        // Its folder isn't parked, so it needs a link, and has it under its own name.
        assert_eq!(
            chosen(&["shop"]).unwrap(),
            ["shop.test ready: also as api.shop.test"]
        );
        assert_eq!(chosen(&["API.shop.test"]).unwrap().len(), 1);
        // Two sites of one folder are chosen apart.
        desk.link("pay.shop", "code/shop").https = true;
        let chosen = |names: &[&str]| {
            let names: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
            plan(&desk.herd, &desk.ours, &names, false).map(|p| lines(&p))
        };
        assert_eq!(
            chosen(&["pay.shop.test"]).unwrap(),
            ["pay.shop.test ready: HTTPS"]
        );
        assert_eq!(chosen(&["blog"]).unwrap(), ["blog.test ready: "]);
        let code = desk.folder("code").display().to_string();
        assert_eq!(chosen(&[&code]).unwrap(), ["code ready: "]);
        assert!(chosen(&["shop", "nope"]).unwrap_err().contains("nope"));

        // One that can't come doesn't bring its project instead. Herd's ending will do too.
        desk.ours.proxies.push(ProxyRecord {
            host: "api.shop.test".into(),
            target: "http://localhost:1".into(),
            secure: false,
        });
        desk.herd.tld = "dev".into();
        let one = plan(&desk.herd, &desk.ours, &["api.shop.dev".into()], false).unwrap();
        assert_eq!(
            lines(&one),
            ["api.shop.test blocked: Kiln has api.shop.test as a proxy to http://localhost:1"]
        );
    }

    #[test]
    fn a_name_kiln_cant_use_is_said_once() {
        let mut desk = Desk::new(&["my_app"]);
        desk.link("under_score", "elsewhere/one");
        let text = lines(&desk.plan());
        assert_eq!(text.len(), 2, "{text:?}");
        assert!(text[0].contains("not my_app:"), "{text:?}");
        assert!(
            text[1].starts_with("under_score.test blocked: "),
            "{text:?}"
        );
    }
}
