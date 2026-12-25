//! `kiln migrate sites` ([ADR 0101]): Laravel Herd's parked folders, links, HTTPS, PHP versions
//! and proxies, brought into Kiln after showing what will happen.
//!
//! Herd's files are only read, and no project is changed. What an import made is kept as a list
//! in Kiln's settings, so `--undo` can take back that and nothing else.
//!
//! [ADR 0101]: ../../../docs/adr/0101-moving-sites-from-herd.md

use std::path::{Path, PathBuf};

use kiln_coexist::herd;
use kiln_core::HostName;
use kiln_state::StateStore;
use serde_json::{Value, json};

use crate::herd_plan::{Item, Kind, Ours, Plan, State, Step, plan};

/// The setting with what the imports made, as `kiln migrate sites --undo` takes it back.
const MADE_KEY: &str = "migrate.herd.made";

#[allow(clippy::struct_excessive_bools)] // the command's own flags
pub struct Options {
    /// Only these: a folder's path, or a site or proxy by a name of its.
    pub what: Vec<String>,
    /// Say what would happen, and end.
    pub plan: bool,
    pub install_php: bool,
    pub undo: bool,
    pub yes: bool,
}

pub fn run(options: &Options) -> Result<(), String> {
    if options.undo {
        return undo(options.yes);
    }
    let mut store = crate::web::open_store()?;
    // One that can't be read is for --undo to say: here it must not be written over.
    let before = made(&store);
    let can_undo = before.as_ref().map_or(true, |all| {
        all.iter().any(|m| m.still(&store, all).unwrap_or(true))
    });
    let imported = before.as_ref().is_ok_and(|all| !all.is_empty());
    let Some(folder) = herd::folder_here() else {
        if options.plan {
            say!("Laravel Herd isn't on this PC.");
            crate::out::data(json!({"herd": null, "items": [], "can_undo": can_undo}));
            return Ok(());
        }
        return Err(
            "Laravel Herd isn't on this PC: %USERPROFILE%\\.config\\herd isn't there".into(),
        );
    };
    let theirs = herd::read(&folder)?;
    let ours = Ours::read(&store)?;
    let plan = plan(&theirs, &ours, &options.what, options.install_php)?;
    let ready = plan
        .items
        .iter()
        .filter(|i| i.state() == State::Ready)
        .count();

    show(&folder, &plan, options.install_php);
    crate::out::data(json!({
        "herd": {"folder": folder, "tld": theirs.tld},
        "tld": ours.tld.as_str(),
        "notes": plan.notes,
        "php_missing": plan.php_missing,
        "https_waits": plan.https_waits,
        "items": plan.items.iter().map(item_json).collect::<Vec<_>>(),
        "can_undo": can_undo,
    }));
    let blocked = plan.items.iter().any(|i| i.state() == State::Blocked);
    if options.plan {
        return Ok(());
    }
    if ready == 0 {
        // As an import ends: the app may have shown a plan that is no longer true.
        crate::out::data(json!({
            "items": plan.items.iter().map(item_json).collect::<Vec<_>>(),
            "names_missing": [],
            "https_waits": plan.https_waits,
            "address": null,
            "can_undo": can_undo,
        }));
        if blocked && !options.what.is_empty() {
            return Err("none of them can be brought over as it is".into());
        }
        say!("There is nothing left to bring over.");
        // One that was cut off may have left the web server without the last of it.
        if imported && crate::out::may_act() && crate::web::is_running()? {
            return crate::web::apply_site_change(&store);
        }
        return Ok(());
    }
    before?;
    if crate::out::json() {
        crate::out::preview(&preview(&plan));
    }
    let question = if ready == 1 {
        "Bring it into Kiln?".to_owned()
    } else {
        format!("Bring these {ready} into Kiln?")
    };
    if !options.yes && !crate::apply::confirm(&question) {
        say!("Nothing was changed.");
        return Ok(());
    }
    if options.install_php {
        // Unless the user chose a default, it is the newest version there is: a newer one for
        // a site of Herd's would move every other site to it.
        if let Some(default) = &plan.default_stays {
            store
                .set_setting(kiln_runtime::DEFAULT_KEY, default)
                .map_err(|e| e.to_string())?;
        }
        for version in &plan.php_missing {
            // Its sites say it when their version isn't there; the rest goes on.
            if let Err(e) = crate::php::install(version, false, true) {
                crate::out::warning(&format!("PHP {version} wasn't installed: {e}"));
            }
        }
    }
    carry_out(&mut store, &plan, !options.what.is_empty())
}

/// The one line under a heading for each item, and what is true of all.
fn show(folder: &Path, plan: &Plan, install: bool) {
    if crate::out::json() {
        return;
    }
    say!("Laravel Herd, in {} (only read):", folder.display());
    for (heading, kind) in [
        ("Folders", Kind::Folder),
        ("Sites with settings or names of their own", Kind::Site),
        ("Proxies", Kind::Proxy),
    ] {
        let ready: Vec<&Item> = plan
            .items
            .iter()
            .filter(|i| i.kind == kind && i.state() == State::Ready)
            .collect();
        if ready.is_empty() {
            continue;
        }
        say!("{heading}:");
        for item in ready {
            say!("  {}: {}", item.id, item.does().join("; "));
            for note in item.differs() {
                say!("    {note}");
            }
        }
    }
    let of = |state| plan.items.iter().filter(move |i| i.state() == state);
    let have: Vec<&str> = of(State::Have).map(|i| i.id.as_str()).collect();
    if !have.is_empty() {
        say!("In Kiln already: {}", have.join(", "));
    }
    for item in of(State::Have) {
        for note in item.differs() {
            say!("    {}: {note}", item.id);
        }
    }
    if of(State::Blocked).count() > 0 {
        say!("Not brought over:");
    }
    for item in of(State::Blocked) {
        say!("  {}: {}", item.id, item.why.join("; "));
    }
    if !plan.php_missing.is_empty() {
        let missing = plan.php_missing.join(", ");
        if install {
            say!("PHP {missing} is installed first.");
            if let Some(default) = &plan.default_stays {
                say!("Sites without a version of their own stay on PHP {default}.");
            }
        } else {
            say!("Kiln has no PHP {missing}: add --install-php to install it first.");
        }
    }
    if plan.https_waits {
        say!(
            "Kiln has no certificates yet: after `kiln ca init` and `kiln ca trust`, run this again for HTTPS."
        );
    }
    for note in &plan.notes {
        say!("Note: {note}.");
    }
}

fn preview(plan: &Plan) -> kiln_ops::Preview {
    kiln_ops::Preview {
        summary: "Bring Laravel Herd's sites into Kiln. Herd stays as it is.".to_owned(),
        changes: plan
            .items
            .iter()
            .filter(|i| i.state() == State::Ready)
            .map(|i| kiln_ops::Change {
                target: i.id.clone(),
                before: None,
                after: Some(i.does().join("; ")),
            })
            .collect(),
    }
}

fn item_json(item: &Item) -> Value {
    json!({
        "id": item.id,
        "kind": item.kind.word(),
        "folder": item.folder,
        "target": item.target,
        "names": item.names,
        "https": item.https,
        "php": item.php,
        "lacks_php": item.lacks_php,
        "https_waits": item.https_waits,
        "state": item.state().word(),
        "does": item.does(),
        "notes": item.notes,
        "why": item.why,
    })
}

fn carry_out(store: &mut StateStore, plan: &Plan, named: bool) -> Result<(), String> {
    let ready = plan.items.iter().filter(|i| i.state() == State::Ready);
    let mut report = Vec::new();
    let mut failed = 0;
    let mut hosts: Vec<String> = Vec::new();
    for item in ready {
        let mut why = Vec::new();
        let mut done = 0;
        for step in &item.steps {
            match take(store, step) {
                Ok(()) => done += 1,
                Err(e) => {
                    why.push(e);
                    // Without its site, what follows would be another's.
                    if !matches!(step, Step::Name { .. } | Step::Pin { .. }) {
                        break;
                    }
                }
            }
        }
        if let Some(php) = item.lacks_php.as_ref().filter(|_| item.installs) {
            let installed = kiln_runtime::installed(store).map_err(|e| e.to_string())?;
            if kiln_runtime::pick(&installed, php).is_none() {
                why.push(format!("PHP {php} isn't installed"));
            }
        }
        if item.kind != Kind::Folder {
            hosts.push(item.id.clone());
        }
        hosts.extend(item.names.iter().cloned());
        let state = if why.is_empty() { "done" } else { "failed" };
        if why.is_empty() {
            say!("{}: done.", item.id);
        } else {
            failed += 1;
            crate::out::warning(&format!("{}: {}", item.id, why.join("; ")));
        }
        let mut ended = item_json(item);
        ended["state"] = state.into();
        ended["partly"] = (!why.is_empty() && done > 0).into();
        ended["why"] = json!(why);
        crate::out::item(&ended);
        report.push(ended);
    }
    // Once for all of them: each `kiln link` alone would reload the server.
    let served = crate::web::apply_site_change(store);

    let urls = crate::web::site_urls(store);
    let listed = crate::web::hosts_names();
    let missing: Vec<&String> = hosts
        .iter()
        .filter(|h| urls.contains_key(*h) && !listed.contains(h))
        .filter(|_| !crate::web::wildcard_dns(store))
        .collect();
    let claims = crate::coexist::hosts_claims();
    let shared = crate::coexist::shared_names(&hosts, &claims);
    // One address says it for all: the port is the same.
    let beside = shared
        .iter()
        .find_map(|(host, _)| urls.get(host))
        .or_else(|| hosts.iter().find_map(|h| urls.get(h)));
    if !missing.is_empty() {
        say!(
            "{} name(s) aren't in the hosts file yet: `kiln hosts sync` adds them, and `kiln dns on` makes every name work without it.",
            missing.len()
        );
    }
    if let Some(url) = beside {
        say!(
            "Kiln serves them at addresses like {url}. Herd has ports 80 and 443 while it runs, and Kiln uses others then."
        );
    }
    say!("Herd is as it was. `kiln migrate sites --undo` takes back what was brought over.");
    report.extend(
        plan.items
            .iter()
            .filter(|i| named && i.state() == State::Blocked)
            .map(item_json),
    );
    crate::out::data(json!({
        "items": report,
        "names_missing": missing,
        "https_waits": plan.https_waits,
        "address": beside,
        "can_undo": true,
    }));
    served?;
    // One the user named and Kiln couldn't bring is a failure; one of "all of them" was said.
    if named {
        failed += plan
            .items
            .iter()
            .filter(|i| i.state() == State::Blocked)
            .count();
    }
    if failed > 0 {
        return Err(format!(
            "{failed} not brought over, or not all of it; Herd is as it was"
        ));
    }
    Ok(())
}

/// Something an import made, as it is kept: enough to know it again. A name alone isn't: what
/// has it may be another by now.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Made {
    Parked(PathBuf),
    /// Whether with HTTPS, and the names Kiln had for that host before.
    Linked(String, PathBuf, bool, Vec<String>),
    /// HTTPS for a link that was there.
    Secured(String, PathBuf),
    Named(String, String),
    Pinned(String, String),
    Proxied(String, String, bool),
    ProxySecured(String, String),
}

/// How HTTPS is written in the list.
const HTTPS: &str = "https";

impl Made {
    fn to_json(&self) -> Value {
        let path = |p: &PathBuf| p.to_string_lossy().into_owned();
        let with = |secure: bool| if secure { HTTPS } else { "" };
        match self {
            Self::Parked(folder) => json!(["park", path(folder), ""]),
            Self::Linked(host, folder, secure, names) => {
                json!(["link", host, path(folder), with(*secure), names])
            }
            Self::Secured(host, folder) => json!(["https", host, path(folder)]),
            Self::Named(main, name) => json!(["name", main, name]),
            Self::Pinned(host, php) => json!(["php", host, php]),
            Self::Proxied(host, target, secure) => json!(["proxy", host, target, with(*secure)]),
            Self::ProxySecured(host, target) => json!(["proxy-https", host, target]),
        }
    }

    fn from_json(value: &Value) -> Option<Self> {
        let word = |n: usize| value[n].as_str().map(str::to_owned);
        let (first, second) = (word(1)?, word(2)?);
        Some(match value[0].as_str()? {
            "park" => Self::Parked(first.into()),
            "link" => {
                let names = value[4].as_array().into_iter().flatten();
                let names = names.filter_map(|n| n.as_str().map(str::to_owned));
                Self::Linked(first, second.into(), value[3] == HTTPS, names.collect())
            }
            "https" => Self::Secured(first, second.into()),
            "name" => Self::Named(first, second),
            "php" => Self::Pinned(first, second),
            "proxy" => Self::Proxied(first, second, value[3] == HTTPS),
            "proxy-https" => Self::ProxySecured(first, second),
            _ => return None,
        })
    }

    /// Its name, and what it is, for `--undo` to list.
    fn back(&self) -> (String, &'static str) {
        match self {
            Self::Parked(folder) => (folder.display().to_string(), "parked folder"),
            Self::Linked(host, ..) => (host.clone(), "site"),
            Self::Secured(host, _) | Self::ProxySecured(host, _) => (host.clone(), "HTTPS"),
            Self::Named(_, name) => (name.clone(), "extra name"),
            Self::Pinned(host, _) => (host.clone(), "PHP version"),
            Self::Proxied(host, ..) => (host.clone(), "proxy"),
        }
    }

    /// Whether it is still as the imports, `all` they made, left it: anything else is the user's own.
    fn still(&self, store: &StateStore, all: &[Self]) -> Result<bool, String> {
        let link = |host: &str| store.site(host).map_err(|e| e.to_string());
        let proxy = |host: &str| store.proxy(host).map_err(|e| e.to_string());
        Ok(match self {
            Self::Parked(folder) => store.parked().map_err(|e| e.to_string())?.contains(folder),
            Self::Linked(host, folder, secure, names) => {
                // A later import may have added the HTTPS, and names. One that was cut off has
                // it in the list and not on the link. Names the user gave it since would be
                // left without their site.
                let later = all.contains(&Self::Secured(host.clone(), folder.clone()));
                let has = kiln_runtime::domains(store)
                    .remove(host)
                    .unwrap_or_default();
                link(host)?.is_some_and(|l| {
                    &l.root == folder && (l.secure == *secure || (l.secure && later))
                }) && has.into_iter().all(|name| {
                    names.contains(&name) || all.contains(&Self::Named(host.clone(), name))
                })
            }
            Self::Secured(host, folder) => {
                link(host)?.is_some_and(|l| &l.root == folder && l.secure)
            }
            Self::Named(main, name) => kiln_runtime::domains(store)
                .get(main)
                .is_some_and(|names| names.contains(name)),
            Self::Pinned(host, php) => {
                store.isolations().map_err(|e| e.to_string())?.get(host) == Some(php)
            }
            Self::Proxied(host, target, secure) => {
                let later = all.contains(&Self::ProxySecured(host.clone(), target.clone()));
                proxy(host)?.is_some_and(|p| {
                    &p.target == target && (p.secure == *secure || (p.secure && later))
                })
            }
            Self::ProxySecured(host, target) => {
                proxy(host)?.is_some_and(|p| &p.target == target && p.secure)
            }
        })
    }

    fn take_back(&self, store: &mut StateStore) -> Result<(), String> {
        match self {
            Self::Parked(folder) => store.unpark(folder).map(|_| ()),
            Self::Linked(host, ..) => store.remove_site(host).map(|_| ()),
            Self::Secured(host, _) => store.set_site_secure(host, false).map(|_| ()),
            Self::Named(main, name) => {
                return crate::domain::drop_name(store, main, name).map(|_| ());
            }
            Self::Pinned(host, _) => store.unisolate(host).map(|_| ()),
            Self::Proxied(host, ..) => store.remove_proxy(host).map(|_| ()),
            Self::ProxySecured(host, _) => store.set_proxy_secure(host, false).map(|_| ()),
        }
        .map_err(|e| e.to_string())
    }
}

/// Takes a step. What it makes is in the list first: an import cut off in between can be taken back.
fn take(store: &mut StateStore, step: &Step) -> Result<(), String> {
    let Some(new) = makes(store, step)? else {
        return Ok(());
    };
    let before = made(store)?;
    let mut all = before.clone();
    all.retain(|m| m != &new);
    all.push(new);
    keep(store, &all)?;
    let taken = match step {
        Step::Park(folder) => store.park(folder).map(|_| ()).map_err(|e| e.to_string()),
        Step::Link {
            host,
            folder,
            secure,
            ..
        } => crate::web::put_link(store, host, folder, *secure).map(|_| ()),
        Step::Name { main, name } => {
            crate::domain::put_names(store, main, &[name.to_string()]).map(|_| ())
        }
        Step::Pin { host, php } => crate::php::put_pin(store, host.as_str(), php).map(|_| ()),
        Step::Proxy {
            host,
            target,
            secure,
            ..
        } => crate::proxy::put_proxy(store, host, target, *secure).map(|_| ()),
    };
    if taken.is_err() {
        keep(store, &before)?;
    }
    taken
}

/// What a step makes; none when it is there already.
///
/// # Errors
/// Kiln got something else under that name since the plan.
fn makes(store: &StateStore, step: &Step) -> Result<Option<Made>, String> {
    let already = |host: &HostName| format!("{host} got another use in Kiln meanwhile");
    Ok(match step {
        Step::Park(folder) => {
            let parked = store.parked().map_err(|e| e.to_string())?;
            (!parked.contains(folder)).then(|| Made::Parked(folder.clone()))
        }
        Step::Link {
            host,
            folder,
            secure,
            had,
            ..
        } => {
            let there = store.site(host.as_str()).map_err(|e| e.to_string())?;
            if there.is_some_and(|l| &l.root != folder) {
                return Err(already(host));
            }
            Some(if *had {
                Made::Secured(host.to_string(), folder.clone())
            } else {
                let names = kiln_runtime::domains(store).remove(host.as_str());
                Made::Linked(
                    host.to_string(),
                    folder.clone(),
                    *secure,
                    names.unwrap_or_default(),
                )
            })
        }
        Step::Name { main, name } => {
            let new = Made::Named(main.to_string(), name.to_string());
            (!new.still(store, &[])?).then_some(new)
        }
        Step::Pin { host, php } => {
            let pins = store.isolations().map_err(|e| e.to_string())?;
            if pins.contains_key(host.as_str()) {
                return Err(already(host));
            }
            Some(Made::Pinned(host.to_string(), php.clone()))
        }
        Step::Proxy {
            host,
            target,
            secure,
            had,
        } => {
            let there = store.proxy(host.as_str()).map_err(|e| e.to_string())?;
            if there.is_some_and(|p| p.target != target.to_string()) {
                return Err(already(host));
            }
            Some(if *had {
                Made::ProxySecured(host.to_string(), target.to_string())
            } else {
                Made::Proxied(host.to_string(), target.to_string(), *secure)
            })
        }
    })
}

/// What the imports made, the first first.
///
/// # Errors
/// The list can't be read, or a newer Kiln wrote something into it: it isn't guessed at, nor
/// written over.
fn made(store: &StateStore) -> Result<Vec<Made>, String> {
    let Some(text) = store.setting(MADE_KEY).map_err(|e| e.to_string())? else {
        return Ok(Vec::new());
    };
    serde_json::from_str::<Vec<Value>>(&text)
        .ok()
        .and_then(|all| all.iter().map(Made::from_json).collect())
        .ok_or_else(|| {
            "Kiln's list of what it brought over from Herd can't be read, so it isn't touched. The sites themselves can be removed one by one: `kiln unlink`, `kiln unpark`, `kiln unproxy`.".to_owned()
        })
}

fn keep(store: &mut StateStore, all: &[Made]) -> Result<(), String> {
    if all.is_empty() {
        return store
            .remove_setting(MADE_KEY)
            .map(|_| ())
            .map_err(|e| e.to_string());
    }
    let text = Value::from(all.iter().map(Made::to_json).collect::<Vec<_>>()).to_string();
    store
        .set_setting(MADE_KEY, &text)
        .map_err(|e| e.to_string())
}

/// `kiln migrate sites --undo`: Kiln without what the imports brought.
fn undo(yes: bool) -> Result<(), String> {
    let mut store = crate::web::open_store()?;
    // The last first: a site's names and PHP version before the site.
    let all: Vec<Made> = made(&store)?.into_iter().rev().collect();
    let mut back = Vec::new();
    let mut changed = Vec::new();
    for one in &all {
        if one.still(&store, &all)? {
            back.push(one.clone());
        } else {
            changed.push(one.back().0);
        }
    }
    if !changed.is_empty() {
        say!(
            "Changed or removed since, so left alone: {}.",
            changed.join(", ")
        );
    }
    if back.is_empty() {
        say!("Nothing else that was brought over from Herd is in Kiln.");
        crate::out::data(json!({"items": [], "can_undo": false}));
        if !all.is_empty() && crate::out::may_act() {
            // One that was cut off may have left the web server with what is gone.
            if crate::web::is_running()? {
                crate::web::apply_site_change(&store)?;
            }
            return keep(&mut store, &[]);
        }
        return Ok(());
    }
    let summary = "Take what was brought over from Laravel Herd out of Kiln. Herd and your projects stay as they are.";
    let lines: Vec<String> = back
        .iter()
        .map(|m| {
            let (what, how) = m.back();
            format!("{what}: {how}")
        })
        .collect();
    if crate::out::json() {
        crate::out::preview(&kiln_ops::Preview {
            summary: summary.to_owned(),
            changes: vec![kiln_ops::Change {
                target: "Brought over from Herd".to_owned(),
                before: Some(lines.join("\n")),
                after: None,
            }],
        });
    } else {
        say!("{summary}");
        for line in &lines {
            say!("  {line}");
        }
    }
    if !yes && !crate::apply::confirm("Take these out of Kiln?") {
        say!("Nothing was changed.");
        return Ok(());
    }
    let mut failed = Vec::new();
    // The list stays until all of it is done: what is gone already is passed over if this is cut
    // off and run again.
    for one in &back {
        if let Err(e) = one.take_back(&mut store) {
            failed.insert(0, one.clone());
            crate::out::warning(&format!("{}: {e}", one.back().0));
        }
    }
    crate::out::data(json!({"items": [], "can_undo": !failed.is_empty()}));
    // An app that was started in one of them since goes with its site (ADR 0102).
    let left = crate::site_app::leave(&mut store, |project| {
        back.iter().any(|one| match one {
            Made::Parked(folder) => project.parent() == Some(folder),
            Made::Linked(_, folder, ..) => project == folder,
            _ => false,
        })
    });
    crate::queries::forget_gone(&mut store)?;
    // Whatever failed: the server goes on with what there is.
    crate::web::apply_site_change(&store)?;
    keep(&mut store, &failed)?;
    if !failed.is_empty() {
        return Err(format!("{} of them are still in Kiln", failed.len()));
    }
    left?;
    say!(
        "Done. `kiln hosts sync` takes the names out of the hosts file. PHP versions stay installed, and the default one stays."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_made_is_kept_and_only_that_is_taken_back() {
        let mut store = StateStore::open_in_memory().unwrap();
        let (code, shop) = (PathBuf::from("/code"), PathBuf::from("/far/shop"));
        let all = [
            Made::Parked(code.clone()),
            Made::Linked("shop.test".into(), shop.clone(), false, Vec::new()),
            Made::Secured("old.test".into(), shop.clone()),
            Made::Named("shop.test".into(), "api.shop.test".into()),
            Made::Pinned("shop.test".into(), "8.2".into()),
            Made::Proxied("vite.test".into(), "http://localhost:5173".into(), true),
            Made::ProxySecured("app.test".into(), "http://localhost:3000".into()),
        ];
        keep(&mut store, &all).unwrap();
        assert_eq!(made(&store).unwrap(), all);
        assert!(all.iter().all(|m| !m.still(&store, &all).unwrap()));

        store.park(&code).unwrap();
        store.isolate("shop.test", "8.3").unwrap();
        let put = |store: &mut StateStore, root: &Path, secure: bool| {
            store
                .put_site(&kiln_state::SiteRecord {
                    host: "shop.test".into(),
                    root: root.to_owned(),
                    secure,
                })
                .unwrap();
        };
        put(&mut store, &shop, false);
        let still: Vec<bool> = all.iter().map(|m| m.still(&store, &all).unwrap()).collect();
        assert_eq!(still, [true, true, false, false, false, false, false]);
        // Another folder under that name, HTTPS or a name the user gave it: no longer the import's.
        let is_ours = |store: &StateStore, all: &[Made]| all[1].still(store, all).unwrap();
        put(&mut store, &code, false);
        assert!(!is_ours(&store, &all));
        put(&mut store, &shop, true);
        assert!(!is_ours(&store, &all));
        let later = [&all[..], &[Made::Secured("shop.test".into(), shop.clone())]].concat();
        assert!(is_ours(&store, &later), "a later import gave it HTTPS");
        let names = |names: &str| format!("{{\"shop.test\": [{names}]}}");
        let domains = kiln_runtime::DOMAINS_KEY;
        store
            .set_setting(domains, &names("\"api.shop.test\""))
            .unwrap();
        assert!(is_ours(&store, &later));
        store.set_setting(domains, &names("\"mine.test\"")).unwrap();
        assert!(!is_ours(&store, &later));
        // One it had before is no change; HTTPS that was about to come isn't one either.
        let had = vec!["mine.test".to_owned()];
        let knew = Made::Linked("shop.test".into(), shop.clone(), false, had);
        assert_eq!(Made::from_json(&knew.to_json()), Some(knew.clone()));
        assert!(knew.still(&store, &later).unwrap());
        put(&mut store, &shop, false);
        assert!(knew.still(&store, &later).unwrap());

        keep(&mut store, &[]).unwrap();
        assert_eq!(made(&store).unwrap(), []);
        // A list Kiln can't read isn't an empty one.
        for unknown in ["{", "[[\"later\", \"a\", \"b\"]]"] {
            store.set_setting(MADE_KEY, unknown).unwrap();
            assert!(made(&store).is_err());
            assert!(take(&mut store, &Step::Park(shop.clone())).is_err());
            assert_eq!(store.setting(MADE_KEY).unwrap().unwrap(), unknown);
        }
    }
}
