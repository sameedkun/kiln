//! `kiln footprint` and `kiln cache clear` ([ADR 0063]): what Kiln uses on this PC, and the
//! one part of it that is safe to throw away.
//!
//! [ADR 0063]: ../../../docs/adr/0063-footprint.md

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::json;

/// How long CPU use is measured over.
#[cfg_attr(not(windows), allow(dead_code))] // processes are read on Windows only
const SAMPLE: Duration = Duration::from_millis(500);

const SUPERVISOR: &str = "Kiln's supervisor";
const APP: &str = "Kiln's app";
/// The processes that draw the app's window. They are Microsoft's program, outside Kiln's
/// folders, but run for Kiln's window only.
#[cfg_attr(not(windows), allow(dead_code))]
const APP_WEBVIEW: &str = "Kiln's app (WebView2)";
#[cfg_attr(not(windows), allow(dead_code))]
const WEBVIEW_EXE: &str = "msedgewebview2.exe";

/// The processes of one kind, added up.
#[derive(Debug, Clone, PartialEq)]
struct Group {
    label: String,
    count: usize,
    /// Working sets: what several processes share is in here once for each.
    memory: u64,
    /// Their own memory only, unless Windows didn't tell for one of them.
    private: Option<u64>,
    committed: u64,
    cpu: f64,
}

/// The `WebView2` processes that belong to the apps `apps`: what they started, and what those
/// started. Other programs' are left out. A process number is used again, so a parent counts
/// only if it is older than its child (`started`).
#[must_use]
#[cfg_attr(not(windows), allow(dead_code))]
pub fn webviews_of<S: std::hash::BuildHasher>(
    apps: &[u32],
    all: &[(u32, String)],
    parents: &std::collections::HashMap<u32, u32, S>,
    started: &dyn Fn(u32) -> Option<u64>,
) -> Vec<u32> {
    let mut found: Vec<u32> = Vec::new();
    loop {
        let more: Vec<u32> = all
            .iter()
            .filter(|(pid, exe)| exe.eq_ignore_ascii_case(WEBVIEW_EXE) && !found.contains(pid))
            .filter(|(pid, _)| {
                parents.get(pid).is_some_and(|parent| {
                    (apps.contains(parent) || found.contains(parent))
                        && matches!((started(*parent), started(*pid)), (Some(p), Some(c)) if p <= c)
                })
            })
            .map(|(pid, _)| *pid)
            .collect();
        if more.is_empty() {
            return found;
        }
        found.extend(more);
    }
}

/// What a Kiln process is, from where its program is.
#[must_use]
#[cfg_attr(not(windows), allow(dead_code))] // processes are read on Windows only
pub fn label_of(image: &Path, local: &Path, kiln_dir: &Path) -> Option<String> {
    let lower = |p: &Path| p.to_string_lossy().to_lowercase().replace('/', "\\");
    let (image_l, local_l, kiln_l) = (lower(image), lower(local), lower(kiln_dir));
    // From the text, not `Path::file_stem`: Windows paths are read on any system in tests.
    let file = image_l.rsplit('\\').next().unwrap_or_default();
    let stem = file
        .rsplit_once('.')
        .map_or(file, |(stem, _)| stem)
        .to_owned();
    if image_l.starts_with(&format!("{kiln_l}\\")) {
        return Some(
            match stem.as_str() {
                "kilnd" => "Kiln's daemon",
                "kiln-desktop" => APP,
                "kiln-supervisor" => SUPERVISOR,
                "kiln" => "kiln (a command)",
                _ => return Some(stem),
            }
            .to_owned(),
        );
    }
    let rest = image_l.strip_prefix(&format!("{local_l}\\"))?;
    let parts: Vec<&str> = rest.split('\\').collect();
    Some(match parts.as_slice() {
        ["bin", ..] if stem.contains("caddy") => "Web server".to_owned(),
        ["php", version, ..] if stem == "php-cgi" => format!("PHP {version} workers"),
        ["php", version, ..] => format!("PHP {version} (project processes)"),
        ["node", ..] => "Node (project processes)".to_owned(),
        ["services", "bin", kind, version, ..] => format!("{kind} {version}"),
        _ => stem,
    })
}

/// Kiln's processes, grouped by what they are.
#[cfg(windows)]
fn processes(local: &Path, kiln_dir: &Path) -> Vec<Group> {
    use kiln_sys::win::{Process, processes};
    let all = processes().unwrap_or_default();
    let open = |pid: u32| Process::open_for_query(pid).ok().flatten();
    let mut mine = all
        .iter()
        .map(|(pid, _)| *pid)
        // Not this command itself.
        .filter(|pid| *pid != std::process::id())
        .filter_map(|pid| {
            let process = open(pid)?;
            let label = label_of(&process.image_path().ok()?, local, kiln_dir)?;
            Some((pid, label, process))
        })
        .collect::<Vec<_>>();
    let parents = kiln_sys::win::process_parents().unwrap_or_default();
    let apps: Vec<u32> = mine
        .iter()
        .filter(|(_, label, _)| label == APP)
        .map(|(pid, ..)| *pid)
        .collect();
    let started = |pid: u32| open(pid)?.started().ok();
    for pid in webviews_of(&apps, &all, &parents, &started) {
        if let Some(process) = open(pid) {
            mine.push((pid, APP_WEBVIEW.to_owned(), process));
        }
    }
    // A supervisor's own child is no second one, but the companion of an app (ADR 0102 §7).
    let supervisors: Vec<u32> = mine
        .iter()
        .filter(|(_, label, _)| label == SUPERVISOR)
        .map(|(pid, ..)| *pid)
        .collect();
    let mine: Vec<(String, Process)> = mine
        .into_iter()
        .map(|(pid, label, process)| {
            let parent = parents.get(&pid);
            let companion = label == SUPERVISOR && parent.is_some_and(|p| supervisors.contains(p));
            let label = if companion {
                "Consoles of projects' apps".to_owned()
            } else {
                label
            };
            (label, process)
        })
        .collect();
    let before: Vec<_> = mine.iter().map(|(_, p)| p.usage().ok()).collect();
    std::thread::sleep(SAMPLE);
    let cpus = std::thread::available_parallelism()
        .map_or(1.0, |n| f64::from(u32::try_from(n.get()).unwrap_or(1)));
    let mut groups: Vec<Group> = Vec::new();
    for ((label, process), before) in mine.iter().zip(before) {
        let Ok(now) = process.usage() else {
            continue;
        };
        let used = before.map_or(Duration::ZERO, |b| now.cpu.saturating_sub(b.cpu));
        let percent = used.as_secs_f64() / SAMPLE.as_secs_f64() / cpus * 100.0;
        match groups.iter_mut().find(|g| g.label == *label) {
            Some(g) => {
                g.count += 1;
                g.memory += now.memory;
                g.private = g.private.zip(now.private).map(|(a, b)| a + b);
                g.committed += now.committed;
                g.cpu += percent;
            }
            None => groups.push(Group {
                label: label.clone(),
                count: 1,
                memory: now.memory,
                private: now.private,
                committed: now.committed,
                cpu: percent,
            }),
        }
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.private.unwrap_or(g.memory)));
    groups
}

#[cfg(not(windows))]
fn processes(_local: &Path, _kiln_dir: &Path) -> Vec<Group> {
    Vec::new()
}

/// All groups' own memory together, if it is known for each.
fn private_together(groups: &[Group]) -> Option<u64> {
    groups.iter().map(|g| g.private).sum()
}

/// The size of everything under `path`, not following links.
#[must_use]
pub fn size_of(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if !meta.is_dir() {
        return meta.len();
    }
    std::fs::read_dir(path).map_or(0, |entries| {
        entries
            .filter_map(Result::ok)
            .map(|e| size_of(&e.path()))
            .sum()
    })
}

/// Kiln's folders, by what they hold: (label, path, bytes).
fn folders(local: &Path, state: Option<&Path>) -> Vec<(&'static str, PathBuf, u64)> {
    let services = local.join("services");
    let services_programs = size_of(&services.join("bin"));
    let mut all = vec![
        ("PHP", local.join("php"), size_of(&local.join("php"))),
        ("Node", local.join("node"), size_of(&local.join("node"))),
        (
            "Kiln's programs (web server, Composer)",
            local.join("bin"),
            size_of(&local.join("bin")),
        ),
        (
            "Services' programs",
            services.join("bin"),
            services_programs,
        ),
        (
            "Services' data",
            services.clone(),
            size_of(&services).saturating_sub(services_programs),
        ),
        (
            "Download cache",
            local.join("downloads"),
            size_of(&local.join("downloads")),
        ),
        (
            "Web server's files (certificates)",
            local.join("caddy"),
            size_of(&local.join("caddy")),
        ),
        ("Logs", local.join("logs"), size_of(&local.join("logs"))),
        (
            "Dev processes' logs",
            local.join("processes"),
            size_of(&local.join("processes")),
        ),
        (
            "Xdebug",
            local.join("xdebug"),
            size_of(&local.join("xdebug")),
        ),
    ];
    if let Some(state) = state {
        all.push((
            "Kiln's settings and history",
            state.to_path_buf(),
            size_of(state),
        ));
    }
    all.retain(|(_, _, bytes)| *bytes > 0);
    all
}

fn megabytes(bytes: u64) -> String {
    let tenths = bytes.saturating_mul(10) / 1_048_576;
    format!("{}.{} MB", tenths / 10, tenths % 10)
}

/// The processes' part of `kiln footprint`, as text.
fn say_running(running: &[Group]) {
    let own = |bytes: Option<u64>| bytes.map_or_else(|| "?".to_owned(), megabytes);
    say!(
        "{:<42} {:>10}  {:>11}",
        "Running:",
        "Own memory",
        "With shared"
    );
    for g in running {
        let many = if g.count > 1 {
            format!(" ×{}", g.count)
        } else {
            String::new()
        };
        say!(
            "  {:<40} {:>10}  {:>11}  {:>5.1}% CPU",
            format!("{}{many}", g.label),
            own(g.private),
            megabytes(g.memory),
            g.cpu
        );
    }
    say!(
        "  {:<40} {:>10}  {:>11}",
        "Together",
        own(private_together(running)),
        megabytes(running.iter().map(|g| g.memory).sum())
    );
    say!("Memory that processes share is in \"With shared\" once for each of them.");
}

fn local_dir() -> Result<PathBuf, String> {
    kiln_state::default_local_dir()
        .ok_or_else(|| "cannot determine Kiln's local data directory".to_owned())
}

/// `kiln footprint`: memory and CPU per kind of Kiln process, and disk use per folder.
pub fn footprint() -> Result<(), String> {
    let local = local_dir()?;
    let kiln_dir = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
        .unwrap_or_default();
    let state = kiln_state::default_state_dir();
    let running = processes(&local, &kiln_dir);
    let disk = folders(&local, state.as_deref());
    if crate::out::json() {
        crate::out::data(json!({
            "processes": running.iter().map(|g| json!({
                "label": g.label,
                "count": g.count,
                "memory_bytes": g.memory,
                "private_bytes": g.private,
                "committed_bytes": g.committed,
                "cpu_percent": (g.cpu * 10.0).round() / 10.0,
            })).collect::<Vec<_>>(),
            "memory_bytes": running.iter().map(|g| g.memory).sum::<u64>(),
            "private_bytes": private_together(&running),
            "committed_bytes": running.iter().map(|g| g.committed).sum::<u64>(),
            "folders": disk.iter().map(|(label, path, bytes)| json!({
                "label": label,
                "path": path,
                "bytes": bytes,
            })).collect::<Vec<_>>(),
            "disk_bytes": disk.iter().map(|f| f.2).sum::<u64>(),
            "cache_bytes": size_of(&local.join("downloads")),
        }));
        return Ok(());
    }
    if running.is_empty() {
        say!("No Kiln process is running.");
    } else {
        say_running(&running);
    }
    say!("On disk:");
    for (label, path, bytes) in &disk {
        say!(
            "  {:<40} {:>10}  {}",
            label,
            megabytes(*bytes),
            path.display()
        );
    }
    say!(
        "  {:<40} {:>10}",
        "Together",
        megabytes(disk.iter().map(|f| f.2).sum())
    );
    say!("`kiln cache clear` removes the download cache; Kiln downloads again what it needs.");
    Ok(())
}

/// `kiln cache clear`: deletes Kiln's download cache, which only holds verified copies of
/// archives Kiln has already installed.
pub fn clear_cache() -> Result<(), String> {
    let cache = local_dir()?.join("downloads");
    let before = size_of(&cache);
    let mut left = 0u64;
    if let Ok(entries) = std::fs::read_dir(&cache) {
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            let removed = if path.is_dir() {
                std::fs::remove_dir_all(&path)
            } else {
                std::fs::remove_file(&path)
            };
            if removed.is_err() {
                left += size_of(&path);
            }
        }
    }
    let freed = before.saturating_sub(left);
    if crate::out::json() {
        crate::out::data(json!({ "freed_bytes": freed, "left_bytes": left }));
        return Ok(());
    }
    say!(
        "Freed {} from the download cache ({}).",
        megabytes(freed),
        cache.display()
    );
    if left > 0 {
        say!("{} is in use and stays.", megabytes(left));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processes_are_named_by_where_their_program_is() {
        let local = Path::new("C:\\Users\\a\\AppData\\Local\\Kiln");
        let kiln = Path::new("C:\\Program Files\\Kiln");
        let label = |image: &str| label_of(Path::new(image), local, kiln);
        assert_eq!(
            label("C:\\Program Files\\Kiln\\kilnd.exe").as_deref(),
            Some("Kiln's daemon")
        );
        assert_eq!(
            label("C:\\Users\\a\\AppData\\Local\\Kiln\\php\\8.4.27\\php-cgi.exe").as_deref(),
            Some("PHP 8.4.27 workers")
        );
        assert_eq!(
            label("C:\\Users\\a\\AppData\\Local\\Kiln\\php\\8.4.27\\php.exe").as_deref(),
            Some("PHP 8.4.27 (project processes)")
        );
        assert_eq!(
            label("c:\\users\\a\\appdata\\local\\kiln\\services\\bin\\mysql\\8.4.7\\bin\\kiln-mysqld.exe")
                .as_deref(),
            Some("mysql 8.4.7")
        );
        assert_eq!(
            label("C:\\Users\\a\\AppData\\Local\\Kiln\\bin\\kiln-caddy.exe").as_deref(),
            Some("Web server")
        );
        assert_eq!(label("C:\\Windows\\System32\\svchost.exe"), None);
        // Another folder whose name only starts like Kiln's.
        assert_eq!(
            label("C:\\Users\\a\\AppData\\Local\\KilnOther\\x.exe"),
            None
        );
    }

    #[test]
    fn the_apps_webviews_are_counted_and_nobody_elses() {
        let all: Vec<(u32, String)> = [
            (10, "kiln-desktop.exe"),
            (11, "msedgewebview2.exe"), // the app's
            (12, "MSEdgeWebView2.exe"), // its renderer
            (13, "crashpad.exe"),       // started by it, but no WebView2
            (20, "teams.exe"),
            (21, "msedgewebview2.exe"), // another program's
            (22, "msedgewebview2.exe"),
            (30, "msedgewebview2.exe"), // its parent ended; the app got that number later
        ]
        .map(|(pid, exe)| (pid, exe.to_owned()))
        .into();
        let parents = std::collections::HashMap::from([
            (10, 1),
            (11, 10),
            (12, 11),
            (13, 11),
            (21, 20),
            (22, 21),
            (30, 10),
        ]);
        let started = |pid: u32| Some(if pid == 30 { 5 } else { u64::from(pid) });
        assert_eq!(webviews_of(&[10], &all, &parents, &started), [11, 12]);
        assert_eq!(
            webviews_of(&[], &all, &parents, &started),
            Vec::<u32>::new()
        );
        assert_eq!(
            webviews_of(&[10], &all, &parents, &|_| None),
            Vec::<u32>::new()
        );
    }

    #[test]
    fn own_memory_is_only_added_up_when_it_is_known_for_all() {
        let group = |private| Group {
            label: "x".into(),
            count: 1,
            memory: 10,
            private,
            committed: 12,
            cpu: 0.0,
        };
        assert_eq!(private_together(&[group(Some(3)), group(Some(4))]), Some(7));
        assert_eq!(private_together(&[group(Some(3)), group(None)]), None);
    }

    #[test]
    fn sizes_add_up_without_following_links() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
        std::fs::write(dir.path().join("a/one"), [0u8; 10]).unwrap();
        std::fs::write(dir.path().join("a/b/two"), [0u8; 5]).unwrap();
        assert_eq!(size_of(dir.path()), 15);
        assert_eq!(size_of(&dir.path().join("missing")), 0);
    }
}
