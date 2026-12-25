//! `kiln record` and `kiln queries` ([ADR 0105]): the database queries of each request to a
//! Laravel site, where in the project they came from, and which of them repeat.
//!
//! Recording is off until asked for, site by site. A site being recorded is served by workers of
//! its own, whose `php.ini` loads Kiln's recorder; the project isn't changed, and other sites are
//! served as before.
//!
//! [ADR 0105]: ../../../docs/adr/0105-queries-per-request.md

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kiln_state::{PhpRecord, StateStore};
use kiln_supervisor::PoolSpec;
use serde_json::{Value, json};

/// The setting: the main names of the sites being recorded, comma-separated.
pub const KEY: &str = "record.sites";
/// A query this slow is worth a look.
const SLOW_MS: f64 = 100.0;
/// The same query from the same line, this often in one request, is most likely in a loop.
const LOOP: usize = 5;
/// How many requests `kiln queries <site>` lists.
const LISTED: usize = 100;

/// The sites being recorded.
#[must_use]
pub fn sites(store: &StateStore) -> Vec<String> {
    store
        .setting(KEY)
        .ok()
        .flatten()
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Whether `site`, or the site it is another name of, is recorded.
#[must_use]
pub fn is_recorded(recorded: &[String], site: &kiln_sites::Site) -> bool {
    cfg!(windows)
        && site.driver == kiln_sites::Driver::Laravel
        && recorded.iter().any(|h| h == site.main_host().as_str())
}

fn folder() -> Result<PathBuf, String> {
    Ok(kiln_state::default_local_dir()
        .ok_or("cannot determine Kiln's local data directory")?
        .join("record"))
}

/// Where the recorder writes: a file per name of Kiln's for a site.
fn requests_folder() -> Result<PathBuf, String> {
    Ok(folder()?.join("requests"))
}

/// The recording workers of `php`, on `ports`: its own `php.ini` with the recorder, written again
/// each time pools are planned, so extension switches reach them.
pub fn pool(php: &PhpRecord, ports: &[u16], max_requests: u32) -> Result<PoolSpec, String> {
    let write = |path: &Path, text: &str| {
        // Left alone when it is the same: a worker may be reading it.
        if std::fs::read_to_string(path).is_ok_and(|old| old == text) {
            return Ok(());
        }
        std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
    };
    let requests = requests_folder()?;
    std::fs::create_dir_all(&requests)
        .map_err(|e| format!("cannot create {}: {e}", requests.display()))?;
    let recorder = folder()?.join("record.php");
    write(&recorder, kiln_php::record::RECORDER)?;
    let base = php.dir.join("php.ini");
    let base = std::fs::read_to_string(&base)
        .map_err(|e| format!("cannot read {}: {e}", base.display()))?;
    let ini = folder()?.join(format!("{}.ini", php.version));
    write(
        &ini,
        &kiln_php::record::record_ini(&base, &recorder, &requests),
    )?;
    Ok(PoolSpec::new(
        format!("{}{}", php.version, kiln_web::RECORD_POOL_SUFFIX),
        php.dir.join(kiln_php::PHP_CGI_EXE),
        ini,
        ports,
        max_requests,
    ))
}

/// The site `name` means, by any of its names, and all of them.
fn site(store: &StateStore, name: &str) -> Result<(kiln_sites::Site, Vec<String>), String> {
    let all = crate::web::resolved(store)?.sites;
    let tld = kiln_runtime::tld(store).map_err(|e| e.to_string())?;
    let host = kiln_sites::full_name(name, &tld)?;
    let asked = all
        .iter()
        .find(|s| s.host == host)
        .ok_or_else(|| format!("Kiln serves no site called {host} (see `kiln sites`)"))?;
    let main = asked.main_host().clone();
    let site = all.iter().find(|s| s.host == main).unwrap_or(asked).clone();
    let names = all
        .iter()
        .filter(|s| *s.main_host() == main)
        .map(|s| s.host.to_string())
        .collect();
    Ok((site, names))
}

/// The names `site` answers for `name`; for a site that isn't served any more, `name` itself.
fn names(store: &StateStore, name: &str) -> Result<(String, Vec<String>), String> {
    match site(store, name) {
        Ok((site, names)) => Ok((site.host.to_string(), names)),
        Err(why) => {
            let tld = kiln_runtime::tld(store).map_err(|e| e.to_string())?;
            let host = kiln_sites::full_name(name, &tld)?.to_string();
            let left =
                sites(store).contains(&host) || !files(std::slice::from_ref(&host))?.is_empty();
            left.then(|| (host.clone(), vec![host])).ok_or(why)
        }
    }
}

/// After a site or a name is gone: nothing of it is recorded any more, and what was is deleted. A
/// later site of that name starts with nothing, and unrecorded.
pub fn forget_gone(store: &mut StateStore) -> Result<(), String> {
    let served: Vec<String> = crate::web::resolved(store)?
        .sites
        .iter()
        .map(|s| s.host.to_string())
        .collect();
    let mut recorded = sites(store);
    let before = recorded.len();
    recorded.retain(|h| served.contains(h));
    if recorded.len() < before {
        store
            .set_setting(KEY, &recorded.join(","))
            .map_err(|e| e.to_string())?;
    }
    delete_gone(&requests_folder()?, &served);
    Ok(())
}

/// Deletes the recordings in `folder` of names that aren't `served`.
fn delete_gone(folder: &Path, served: &[String]) {
    for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        let host = name
            .strip_suffix(".jsonl.1")
            .or_else(|| name.strip_suffix(".jsonl"));
        if host.is_some_and(|h| !served.iter().any(|s| s == h)) {
            // One in use now goes the next time.
            let _ = std::fs::remove_file(file.path());
        }
    }
}

/// Why the recorder can't be loaded into this project without changing how it runs, if so.
fn why_not(site: &kiln_sites::Site) -> Option<&'static str> {
    let read =
        |file: &str| std::fs::read_to_string(site.document_root.join(file)).unwrap_or_default();
    let limits = read(".user.ini").lines().any(|l| {
        l.split_once('=')
            .is_some_and(|(key, _)| key.trim() == "open_basedir")
    });
    if limits {
        return Some(
            "its .user.ini limits the folders PHP may read (open_basedir), and the recorder is outside them",
        );
    }
    // Loaded before, `require_once` gives true instead of Composer's loader.
    let index: String = read("index.php").split_whitespace().collect();
    // Laravel's own `$app = require_once …/bootstrap/app.php` is another file.
    index
        .split("=require_once")
        .skip(1)
        .any(|after| {
            let file = after.split(';').next().unwrap_or_default();
            file.contains("autoload.php")
        })
        .then_some(
            "its index.php uses what `require_once` gives back, which recording would change",
        )
}

/// `kiln record on|off <site>`.
pub fn record(name: &str, on: bool) -> Result<(), String> {
    let mut store = crate::web::open_store()?;
    if !on {
        let (host, _) = names(&store, name)?;
        return stop(&mut store, &host);
    }
    let (site, _) = site(&store, name)?;
    let host = site.host.to_string();
    let mut all = sites(&store);
    if !cfg!(windows) {
        return Err("recording is for Kiln's PHP on Windows for now".into());
    }
    if site.driver != kiln_sites::Driver::Laravel {
        return Err(format!(
            "{host} isn't a Laravel site: Kiln can record the queries of Laravel apps only, for now"
        ));
    }
    if all.contains(&host) {
        say!("{host} is being recorded already.");
        return Ok(());
    }
    if let Some(why) = why_not(&site) {
        return Err(format!("{host} can't be recorded: {why}"));
    }
    all.push(host.clone());
    store
        .set_setting(KEY, &all.join(","))
        .map_err(|e| e.to_string())?;
    say!(
        "{host} is being recorded: open a page, then `kiln queries {}`. The values given to queries aren't kept. It costs each request a little; `kiln record off {}` ends it.",
        short(&host),
        short(&host)
    );
    crate::web::apply_site_change(&store)
}

fn stop(store: &mut StateStore, host: &str) -> Result<(), String> {
    let mut all = sites(store);
    if !all.iter().any(|h| h == host) {
        say!("{host} isn't being recorded.");
        return Ok(());
    }
    all.retain(|h| h != host);
    store
        .set_setting(KEY, &all.join(","))
        .map_err(|e| e.to_string())?;
    say!("{host} isn't recorded any more. What was recorded stays until `kiln record clear`.");
    crate::web::apply_site_change(store)
}

fn short(host: &str) -> &str {
    host.rsplit_once('.').map_or(host, |(name, _)| name)
}

fn files(names: &[String]) -> Result<Vec<PathBuf>, String> {
    let dir = requests_folder()?;
    Ok(names
        .iter()
        // Older first.
        .flat_map(|n| [format!("{n}.jsonl.1"), format!("{n}.jsonl")])
        .map(|f| dir.join(f))
        .filter(|f| f.is_file())
        .collect())
}

/// `kiln record clear <site>`: what was recorded of it is deleted.
pub fn clear(name: &str) -> Result<(), String> {
    let (host, names) = names(&crate::web::open_store()?, name)?;
    for file in files(&names)? {
        std::fs::remove_file(&file)
            .map_err(|e| format!("cannot delete {}: {e}", file.display()))?;
    }
    say!("What was recorded of {host} is deleted.");
    Ok(())
}

/// The queries of one request that are the same, from the same line.
#[derive(Debug, Clone, PartialEq)]
struct Group {
    sql: String,
    from: Option<(String, u64)>,
    on: String,
    count: usize,
    ms: f64,
    slowest: f64,
}

/// The file and line the recorder wrote, `[file, line]`; line 0 when it isn't known.
fn from_of(entry: &Value) -> Option<(String, u64)> {
    let file = entry["from"][0].as_str()?;
    Some((file.to_owned(), entry["from"][1].as_u64().unwrap_or(0)))
}

fn place(from: Option<&(String, u64)>) -> Value {
    from.map_or(
        Value::Null,
        |(file, line)| json!({"file": file, "line": (*line > 0).then_some(line)}),
    )
}

/// A request's queries, the same ones together, in the order they first ran.
fn groups(request: &Value) -> Vec<Group> {
    let mut all: Vec<Group> = Vec::new();
    let mut at: BTreeMap<(String, Option<(String, u64)>), usize> = BTreeMap::new();
    for q in request["queries"].as_array().into_iter().flatten() {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let from = from_of(q);
        let ms = q["ms"].as_f64().unwrap_or(0.0);
        let sql = same(&text(&q["sql"]));
        let n = *at.entry((sql.clone(), from.clone())).or_insert_with(|| {
            all.push(Group {
                sql,
                from,
                on: text(&q["on"]),
                count: 0,
                ms: 0.0,
                slowest: 0.0,
            });
            all.len() - 1
        });
        let group = &mut all[n];
        group.count += 1;
        group.ms += ms;
        group.slowest = group.slowest.max(ms);
    }
    all
}

/// `sql` as it is the same for lists of any length: `in (?, ?, ?)` is `in (?…)`.
fn same(sql: &str) -> String {
    let mut out = String::with_capacity(sql.len());
    let mut rest = sql;
    while let Some(at) = rest.find("(?") {
        let (before, list) = rest.split_at(at);
        out.push_str(before);
        let end = list.find(|c: char| !matches!(c, '(' | '?' | ',' | ' '));
        match end {
            Some(end) if list[end..].starts_with(')') && list[..end].matches('?').count() > 1 => {
                out.push_str("(?…)");
                rest = &list[end + 1..];
            }
            _ => {
                out.push_str("(?");
                rest = &list[2..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn round(ms: f64) -> f64 {
    (ms * 10.0).round() / 10.0
}

/// What to look at in a request, the worst first, in words.
fn advice(groups: &[Group]) -> Vec<String> {
    let place = |g: &Group| match &g.from {
        Some((file, 0)) => format!("from {file}"),
        Some((file, line)) => format!("from {file}:{line}"),
        None => "from the framework or a package".to_owned(),
    };
    let mut found: Vec<(f64, String)> = groups
        .iter()
        .filter(|g| g.count >= LOOP)
        .map(|g| {
            (
                g.ms,
                format!(
                    "The same query ran {} times ({} ms) {}: load it all before the loop, as with() does for a relation",
                    g.count,
                    round(g.ms),
                    place(g)
                ),
            )
        })
        .chain(groups.iter().filter(|g| g.slowest >= SLOW_MS).map(|g| {
            (
                g.slowest,
                format!("A query took {} ms, {}", round(g.slowest), place(g)),
            )
        }))
        .collect();
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found.into_iter().map(|(_, text)| text).collect()
}

/// A request as the list shows it.
fn summary(request: &Value) -> Value {
    let groups = groups(request);
    json!({
        "id": request["id"],
        "at": request["at"],
        "method": request["method"],
        "uri": request["uri"],
        "route": request["route"],
        "action": request["action"],
        "status": request["status"],
        "ms": request["ms"],
        "queries": request["count"],
        "sql_ms": request["sql_ms"],
        "repeated": groups.iter().filter(|g| g.count >= LOOP).map(|g| g.count).sum::<usize>(),
        "slow": groups.iter().filter(|g| g.slowest >= SLOW_MS).count(),
        "http": request["http"].as_array().map_or(0, Vec::len),
        "error": request["error"],
    })
}

/// A request in full: its summary, its queries grouped, and the rest of what it did.
fn detail(request: &Value) -> Value {
    let groups = groups(request);
    let mut out = summary(request);
    out["advice"] = json!(advice(&groups));
    out["memory"] = request["memory"].clone();
    // Counted but not kept: past the recorder's limit.
    out["more"] = request["more"].clone();
    out["groups"] = groups
        .iter()
        .map(|g| {
            json!({
                "sql": g.sql,
                "from": place(g.from.as_ref()),
                "on": g.on,
                "count": g.count,
                "ms": round(g.ms),
                "slowest_ms": round(g.slowest),
            })
        })
        .collect();
    out["calls"] = request["http"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|call| {
            let mut call = call.clone();
            call["from"] = place(from_of(&call).as_ref());
            call
        })
        .collect();
    out["cache"] = request["cache"].clone();
    out["jobs"] = request["jobs"].clone();
    out
}

/// Every request in `text`; a line that is being written, or isn't one, is left out.
fn read(text: &str) -> Vec<Value> {
    text.lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .filter(|v| v["id"].is_string() && v["at"].is_number())
        .collect()
}

/// `kiln queries <site> [request]`.
pub fn queries(name: &str, id: Option<&str>) -> Result<(), String> {
    let store = crate::web::open_store()?;
    let (site, names) = site(&store, name)?;
    let host = site.host.to_string();
    let recording = is_recorded(&sites(&store), &site);
    let mut all = Vec::new();
    for file in files(&names)? {
        let bytes =
            std::fs::read(&file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        all.extend(read(&String::from_utf8_lossy(&bytes)));
    }
    let at = |r: &Value| r["at"].as_f64().unwrap_or(0.0);
    all.sort_by(|a, b| at(b).total_cmp(&at(a)));
    if let Some(id) = id {
        let request = all.iter().find(|r| r["id"] == id).ok_or_else(|| {
            format!(
                "nothing is recorded of a request {id} to {host} (see `kiln queries {}`)",
                short(&host)
            )
        })?;
        show(&detail(request));
        return Ok(());
    }
    let listed: Vec<Value> = all.iter().take(LISTED).map(summary).collect();
    if crate::out::json() {
        crate::out::data(json!({
            "host": host,
            "recording": recording,
            "available": cfg!(windows) && site.driver == kiln_sites::Driver::Laravel,
            "requests": listed,
        }));
        return Ok(());
    }
    if listed.is_empty() {
        if recording {
            say!("{host} is being recorded, and nothing has asked for a page yet.");
        } else {
            say!(
                "Nothing is recorded of {host}: `kiln record on {}` starts it.",
                short(&host)
            );
        }
        return Ok(());
    }
    for r in &listed {
        let mut marks = Vec::new();
        if r["repeated"].as_u64().unwrap_or(0) > 0 {
            marks.push(format!("{} repeated", r["repeated"]));
        }
        if r["slow"].as_u64().unwrap_or(0) > 0 {
            marks.push(format!("{} slow", r["slow"]));
        }
        if let Some(error) = r["error"].as_str() {
            marks.push(error.to_owned());
        }
        say!(
            "{}  {} {} {}  {} ms, {} queries in {} ms{}",
            r["id"].as_str().unwrap_or_default(),
            r["status"],
            r["method"].as_str().unwrap_or_default(),
            r["uri"].as_str().unwrap_or_default(),
            r["ms"],
            r["queries"],
            r["sql_ms"],
            if marks.is_empty() {
                String::new()
            } else {
                format!("  ({})", marks.join(", "))
            }
        );
    }
    say!("`kiln queries {} <id>` shows one of them.", short(&host));
    Ok(())
}

fn show(r: &Value) {
    if crate::out::json() {
        crate::out::data(r.clone());
        return;
    }
    say!(
        "{} {} answered {} in {} ms, with {} queries in {} ms.",
        r["method"].as_str().unwrap_or_default(),
        r["uri"].as_str().unwrap_or_default(),
        r["status"],
        r["ms"],
        r["queries"],
        r["sql_ms"]
    );
    if let Some(action) = r["action"].as_str() {
        say!("It is {action}.");
    }
    for line in r["advice"].as_array().into_iter().flatten() {
        say!("  ! {}", line.as_str().unwrap_or_default());
    }
    for g in r["groups"].as_array().into_iter().flatten() {
        let from = match (g["from"]["file"].as_str(), g["from"]["line"].as_u64()) {
            (Some(file), Some(line)) => format!("  {file}:{line}"),
            (Some(file), None) => format!("  {file}"),
            _ => String::new(),
        };
        say!("  {}× {} ms{from}", g["count"], g["ms"]);
        say!("      {}", g["sql"].as_str().unwrap_or_default());
    }
    if r["more"].as_u64().unwrap_or(0) > 0 {
        say!("  and {} more, which weren't kept.", r["more"]);
    }
    for call in r["calls"].as_array().into_iter().flatten() {
        say!(
            "  called {} {}: {} in {} ms",
            call["method"].as_str().unwrap_or_default(),
            call["url"].as_str().unwrap_or_default(),
            call["status"],
            call["ms"]
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_recorded_goes_with_its_site_and_nothing_else_does() {
        let dir = tempfile::tempdir().unwrap();
        let there = |n: &str| dir.path().join(n).is_file();
        for name in [
            "shop.test.jsonl",
            "gone.test.jsonl",
            "gone.test.jsonl.1",
            "note.txt",
        ] {
            std::fs::write(dir.path().join(name), "x").unwrap();
        }
        delete_gone(dir.path(), &["shop.test".to_owned()]);
        assert!(there("shop.test.jsonl") && there("note.txt"));
        assert!(!there("gone.test.jsonl") && !there("gone.test.jsonl.1"));
        delete_gone(&dir.path().join("none"), &[]);
    }

    #[test]
    fn a_project_the_recorder_would_change_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let public = dir.path().join("shop").join("public");
        std::fs::create_dir_all(&public).unwrap();
        std::fs::write(dir.path().join("shop").join("artisan"), "").unwrap();
        std::fs::write(dir.path().join("shop").join("composer.json"), "{}").unwrap();
        let index = |text: &str| std::fs::write(public.join("index.php"), text).unwrap();
        // As Laravel ships it.
        index(
            "<?php\nrequire __DIR__.'/../vendor/autoload.php';\n$app = require_once __DIR__.'/../bootstrap/app.php';\n",
        );
        let link = kiln_sites::Link {
            host: "shop.test".into(),
            project: dir.path().join("shop"),
            secure: false,
        };
        let site = kiln_sites::resolve(&[link], &[], &kiln_core::Tld::default())
            .sites
            .remove(0);
        assert_eq!(site.document_root, public);
        assert_eq!(why_not(&site), None);
        index("<?php $loader = require_once __DIR__.'/../vendor/autoload.php';");
        assert!(why_not(&site).unwrap().contains("index.php"));
        index("<?php");
        std::fs::write(
            public.join(".user.ini"),
            "memory_limit=1G\n open_basedir = C:/x\n",
        )
        .unwrap();
        assert!(why_not(&site).unwrap().contains("open_basedir"));
    }

    /// Its text, its milliseconds, and where it came from.
    type Query<'a> = (&'a str, f64, Option<(&'a str, u64)>);

    fn request(queries: &[Query<'_>]) -> Value {
        json!({
            "id": "a1", "at": 1.0, "method": "GET", "uri": "/", "status": 200, "ms": 50.0,
            "count": queries.len(), "sql_ms": 1.0, "more": 0,
            "queries": queries.iter().map(|(sql, ms, from)| json!({
                "sql": sql, "ms": ms, "on": "mysql", "from": from,
            })).collect::<Vec<_>>(),
            "http": [], "cache": {"hits": 0, "misses": 0}, "jobs": [], "error": null,
        })
    }

    #[test]
    fn the_same_query_from_one_line_is_one_group_and_a_loop_is_named() {
        let here = Some(("app/Http/Controllers/PostController.php", 31));
        let author = "select * from `users` where `users`.`id` = ? limit 1";
        let mut all = vec![("select * from `posts`", 2.0, here)];
        all.extend(std::iter::repeat_n((author, 1.5, here), 24));
        // The same words from elsewhere aren't the same query.
        all.push((author, 1.0, Some(("app/Models/User.php", 9))));
        let r = request(&all);
        let groups = groups(&r);
        assert_eq!(
            groups.iter().map(|g| g.count).collect::<Vec<_>>(),
            [1, 24, 1]
        );
        assert!((groups[1].ms - 36.0).abs() < 0.001);
        let advice = advice(&groups);
        assert_eq!(advice.len(), 1, "{advice:?}");
        assert!(
            advice[0].contains("24 times (36 ms) from app/Http/Controllers/PostController.php:31")
        );
        assert_eq!(summary(&r)["repeated"], 24);
    }

    #[test]
    fn a_slow_query_is_named_and_the_worst_comes_first() {
        let r = request(&[
            ("select 1", 120.0, None),
            (
                "select 2",
                900.0,
                Some(("resources/views/home.blade.php", 0)),
            ),
            ("select 3", 99.0, None),
        ]);
        let advice = advice(&groups(&r));
        assert_eq!(
            advice,
            [
                "A query took 900 ms, from resources/views/home.blade.php",
                "A query took 120 ms, from the framework or a package"
            ]
        );
        assert_eq!(summary(&r)["slow"], 2);
    }

    #[test]
    fn lists_of_any_length_are_the_same_query() {
        assert_eq!(
            same("select * from a where id in (?, ?, ?) and b = ?"),
            "select * from a where id in (?…) and b = ?"
        );
        assert_eq!(same("a in (?,?) or b in (?, ?)"), "a in (?…) or b in (?…)");
        for plain in ["a in (?)", "f(?, 'x')", "(? + ?)", "no lists", "(?", ""] {
            assert_eq!(same(plain), plain);
        }
        assert_eq!(
            same("insert into t values (?, ?), (?, ?)"),
            "insert into t values (?…), (?…)"
        );
    }

    #[test]
    fn a_line_being_written_is_left_out() {
        let whole = request(&[]).to_string();
        let text = format!("{whole}\n{}\n\nnull\n", &whole[..20]);
        assert_eq!(read(&text).len(), 1);
    }
}
