//! Database servers Kiln doesn't run ([ADR 0091]): Herd's MySQL, XAMPP's MariaDB, a Windows
//! service. Attached by port and login, they get Kiln's wiring, dumps and snapshots on
//! request; Kiln never starts, stops, configures or updates them.
//!
//! [ADR 0091]: ../../../docs/adr/0091-database-servers-kiln-doesnt-run.md

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use kiln_services::{Auth, InstanceDirs};
use kiln_state::{ServiceRecord, StateStore};
use serde_json::{Value, json};

/// The setting holding them, as JSON by name.
pub const KEY: &str = kiln_services::ATTACHED_KEY;
/// The version an attached server's record carries.
pub const VERSION: &str = "external";
const KINDS: &[&str] = &["mysql", "mariadb", "postgres", "redis", "mongodb"];

/// One attached server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct External {
    pub kind: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    /// The server's own install folder (with `bin\`), for its tools.
    pub bin: Option<PathBuf>,
}

impl External {
    fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            kind: v["kind"].as_str()?.to_owned(),
            port: u16::try_from(v["port"].as_u64()?).ok()?,
            user: v["user"].as_str()?.to_owned(),
            password: v["password"].as_str().unwrap_or_default().to_owned(),
            bin: v["bin"].as_str().map(PathBuf::from),
        })
    }

    fn to_json(&self) -> Value {
        json!({"kind": self.kind, "port": self.port, "user": self.user, "password": self.password, "bin": self.bin})
    }
}

/// Every attached server, by name.
#[must_use]
pub fn all(store: &StateStore) -> BTreeMap<String, External> {
    store
        .setting(KEY)
        .ok()
        .flatten()
        .and_then(|t| serde_json::from_str::<BTreeMap<String, Value>>(&t).ok())
        .map(|m| {
            m.into_iter()
                .filter_map(|(k, v)| External::from_json(&v).map(|e| (k, e)))
                .collect()
        })
        .unwrap_or_default()
}

fn save(store: &mut StateStore, all: &BTreeMap<String, External>) -> Result<(), String> {
    let map: BTreeMap<&String, Value> = all.iter().map(|(k, v)| (k, v.to_json())).collect();
    store
        .set_setting(
            KEY,
            &serde_json::to_string(&map).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())
}

/// An attached server as a service record: always "on", its one port under the kind's role.
#[must_use]
pub fn record(name: &str, e: &External) -> ServiceRecord {
    let role = kiln_services::provider(&e.kind)
        .and_then(|p| p.ports().first())
        .map_or("mysql", |r| r.role);
    ServiceRecord {
        name: name.to_owned(),
        kind: e.kind.clone(),
        version: VERSION.to_owned(),
        ports: [(role.to_owned(), e.port)].into(),
        enabled: true,
        project: None,
        data_root: None,
    }
}

/// Kiln's own installs of `kind`, the newest first, for their client and dump tools.
fn kilns_bins(kind: &str) -> Vec<PathBuf> {
    let Some(provider) = kiln_services::provider(kind) else {
        return Vec::new();
    };
    let Ok(services) = crate::service::services_dir() else {
        return Vec::new();
    };
    let mut versions: Vec<PathBuf> = std::fs::read_dir(services.join("bin").join(kind))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| provider.installed(p))
        .collect();
    versions.sort_by_key(|p| std::cmp::Reverse(version_in(p)));
    versions
}

/// The numbers of the version an install's folder is called after: `8.4.13` is newer than `8.4.9`.
fn version_in(bin: &Path) -> Vec<u32> {
    bin.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
        .split('.')
        .map_while(|n| n.parse().ok())
        .collect()
}

/// The tools for a server attached with those in `kept`: these, or once an update of Kiln's own
/// service has replaced them, the ones of the same series, which logged in to it.
fn bin_for(kept: Option<&Path>, installed: &[PathBuf]) -> Option<PathBuf> {
    let series = |p: &Path| version_in(p).into_iter().take(2).collect::<Vec<_>>();
    match kept {
        Some(kept) if kept.is_dir() => Some(kept.to_owned()),
        Some(kept) => installed
            .iter()
            .find(|p| series(p) == series(kept))
            .or(installed.first())
            .cloned(),
        None => installed.first().cloned(),
    }
}

/// The install folder of the server on `port`, from its running program, if it has the client and
/// dump tools Kiln needs. They are the best ones to read it with: a newer client may not know an
/// older server's way to log in (MySQL 9's has no `mysql_native_password`).
fn its_own_bin(kind: &str, port: u16) -> Option<PathBuf> {
    let provider = kiln_services::provider(kind)?;
    let image = crate::coexist::Listeners::now().holder(port)?.image?;
    let bin = image.parent()?.parent()?.to_owned();
    let mut dirs = InstanceDirs::new(&bin, kind, VERSION, "own");
    dirs.bin.clone_from(&bin);
    let ports = BTreeMap::new();
    let has = |launch: Option<kiln_services::Launch>| launch.is_some_and(|l| l.program.is_file());
    (has(provider.client(&dirs, &ports, None)) && has(provider.dump(&dirs, &ports, None)))
        .then_some(bin)
}

/// The folders and login Kiln's tools use for an attached server.
///
/// # Errors
/// No tools for it: neither `--bin` nor one of Kiln's own installs of that kind.
pub fn dirs(name: &str, e: &External) -> Result<InstanceDirs, String> {
    let services = crate::service::services_dir()?;
    let mut dirs = InstanceDirs::new(&services, &e.kind, VERSION, name);
    dirs.auth = Some(Auth {
        user: e.user.clone(),
        password: e.password.clone(),
    });
    let found = bin_for(e.bin.as_deref(), &kilns_bins(&e.kind));
    // Kiln speaks to Redis itself: only `kiln db` needs its client.
    if e.kind == "redis" && found.is_none() {
        return Ok(dirs);
    }
    dirs.bin = found.ok_or_else(|| {
        format!(
            "Kiln has no {} tools for {name}: give its install folder with `kiln service attach … --bin <folder>`, or add one of Kiln's (`kiln service add {}`)",
            e.kind, e.kind
        )
    })?;
    Ok(dirs)
}

/// The attached server called `name`, if it is one.
#[must_use]
pub fn get(name: &str) -> Option<External> {
    crate::web::open_store()
        .ok()
        .and_then(|s| all(&s).remove(name))
}

/// Refuses what Kiln never does to a server it doesn't run (ADR 0091 §3).
///
/// # Errors
/// `name` is an attached server.
pub fn refuse(name: &str, what: &str) -> Result<(), String> {
    if get(name).is_some() {
        return Err(format!(
            "{name} isn't run by Kiln, so Kiln doesn't {what} it (it uses it only as you ask: wiring, dumps, snapshots)"
        ));
    }
    Ok(())
}

/// `kiln service attach <kind> --port <port> [--name] [--user] [--password] [--bin]`. Without
/// `--bin`, the server's own tools, found from its running program, else Kiln's.
pub fn attach(
    kind: &str,
    port: u16,
    name: Option<&str>,
    user: Option<&str>,
    password: Option<&str>,
    bin: Option<PathBuf>,
) -> Result<(), String> {
    if !KINDS.contains(&kind) {
        return Err(format!(
            "Kiln attaches MySQL, MariaDB, PostgreSQL, Redis and MongoDB servers, not {kind}"
        ));
    }
    let name = name.map_or_else(|| format!("{kind}-{port}"), str::to_owned);
    let valid = !name.is_empty()
        && !name.starts_with(['.', '-'])
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'));
    if !valid {
        return Err(format!(
            "{name:?} can't be a service name: letters, digits, '.', '-' and '_'"
        ));
    }
    let mut store = crate::web::open_store()?;
    if store.service(&name).map_err(|e| e.to_string())?.is_some() || all(&store).contains_key(&name)
    {
        return Err(format!(
            "a service called {name} already exists; pass --name"
        ));
    }
    if store
        .services()
        .map_err(|e| e.to_string())?
        .iter()
        .any(|r| r.ports.values().any(|p| *p == port))
    {
        return Err(format!("port {port} is one of Kiln's own services"));
    }
    if std::net::TcpStream::connect_timeout(
        &(std::net::Ipv4Addr::LOCALHOST, port).into(),
        std::time::Duration::from_secs(2),
    )
    .is_err()
    {
        return Err(format!(
            "nothing answers on 127.0.0.1:{port}; start that server first"
        ));
    }
    let default_user = match kind {
        "postgres" => "postgres",
        // Redis's own unnamed one; MongoDB has none unless it was set up with one.
        "redis" | "mongodb" => "",
        _ => "root",
    };
    let mut external = External {
        kind: kind.to_owned(),
        port,
        user: user.unwrap_or(default_user).to_owned(),
        password: password.unwrap_or_default().to_owned(),
        bin: bin.or_else(|| its_own_bin(kind, port)),
    };
    // Kiln's tools reach it with that login before it's kept.
    let provider = crate::service::provider_of(kind)?;
    let databases = log_in(provider, &name, &mut external)?;
    let mut every = all(&store);
    every.insert(name.clone(), external);
    save(&mut store, &every)?;
    say!(
        "Attached {name}: {} on 127.0.0.1:{port}, not run by Kiln ({} database(s)). `kiln env use {name}` wires a site to it; Kiln never starts, stops or changes it.",
        provider.display_name(),
        databases.len()
    );
    Ok(())
}

/// The databases of a server Kiln's tools can log in to. Without tools of its own, each version Kiln
/// has is tried, and the one that could is kept: `MySQL` 9's can't log in to 5.7.
fn log_in(
    provider: &dyn kiln_services::ServiceProvider,
    name: &str,
    external: &mut External,
) -> Result<Vec<(String, u64)>, String> {
    let refused = |e: String| {
        let user = if external.user.is_empty() {
            String::new()
        } else {
            format!(" as {}", external.user)
        };
        format!(
            "Kiln couldn't log in to 127.0.0.1:{}{user}: {e}",
            external.port
        )
    };
    if external.kind == "redis" {
        let server = kiln_services::redis_copy::Server::open(
            external.port,
            &external.user,
            &external.password,
        );
        let mut server = server.map_err(refused)?;
        let all = server.databases()?;
        return Ok(all
            .into_iter()
            .map(|(n, keys)| (n.to_string(), keys))
            .collect());
    }
    if external.kind == "mongodb" {
        let dirs = dirs(name, external)?;
        let has = crate::migrate_mongo::look(external.port, &dirs).map_err(refused)?;
        return Ok(has
            .databases
            .into_iter()
            .map(|d| (d.name, d.bytes))
            .collect());
    }
    let ports = record(name, external).ports;
    let given = external.bin.is_some();
    let mut tries: Vec<Option<PathBuf>> = if given {
        vec![external.bin.clone()]
    } else {
        kilns_bins(&external.kind).into_iter().map(Some).collect()
    };
    if tries.is_empty() {
        // Says that there are none.
        tries.push(None);
    }
    let mut why = String::new();
    for bin in tries {
        external.bin = bin;
        match provider
            .list_databases(&dirs(name, external)?, &ports)
            .ok_or("that kind has no databases to list")?
        {
            // Kept, the newest too: a newer one added later may not know this server's way to check
            // a password (I-183). An update within its series is found all the same.
            Ok(databases) => return Ok(databases),
            // That one of Kiln's versions can't speak to it says less than what another found out.
            Err(e) if why.is_empty() || !lacks_its_login(&e) => why = e,
            Err(_) => {}
        }
    }
    let hint = login_hint(&why);
    Err(format!(
        "Kiln couldn't log in to 127.0.0.1:{} as {}: {why}{hint}",
        external.port, external.user
    ))
}

/// What to do when a client of `MySQL` 9 couldn't log in to an older server; empty for another error.
pub(crate) fn login_hint(error: &str) -> &'static str {
    if lacks_its_login(error) {
        "\nMySQL 9's programs no longer know the way older servers check a password, and MySQL 8.4's do: `kiln service add mysql --version 8.4`, then attach it again."
    } else {
        ""
    }
}

/// Whether a client of `MySQL` 9 said it has no `mysql_native_password`, which `MySQL` 5.7 asks for.
fn lacks_its_login(error: &str) -> bool {
    error.contains("mysql_native_password") && error.contains("cannot be loaded")
}

/// `kiln service attach` with the password given, or staged by the app (read, then removed).
pub fn attach_with(
    kind: &str,
    port: u16,
    name: Option<&str>,
    user: Option<&str>,
    password: Option<String>,
    staged: Option<&str>,
    bin: Option<PathBuf>,
) -> Result<(), String> {
    let password = match staged {
        Some(token) => {
            let path = crate::config::staged_path(token)?;
            let text = std::fs::read_to_string(&path)
                .map_err(|e| format!("cannot read the staged password: {e}"))?;
            let _ = std::fs::remove_file(&path);
            Some(text)
        }
        None => password,
    };
    attach(kind, port, name, user, password.as_deref(), bin)
}

/// `kiln service detach <name>`: forgotten; nothing on the server changes.
pub fn detach(name: &str) -> Result<(), String> {
    let mut store = crate::web::open_store()?;
    let mut every = all(&store);
    if every.remove(name).is_none() {
        return Err(format!(
            "{name} isn't an attached server (see `kiln service list`)"
        ));
    }
    save(&mut store, &every)?;
    drop(store);
    // Another server may get this name: what Kiln made for worktrees on this one isn't there.
    crate::worktree_db::forget(name, None)?;
    crate::loading::forget_service(name);
    say!("Detached {name}: Kiln forgot it; the server and its data are as they were.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_that_an_update_replaced_are_those_of_the_same_series() {
        let there = tempfile::tempdir().unwrap();
        let bin = |version: &str| Path::new("bin").join("mysql").join(version);
        let installed = [bin("9.7.4"), bin("8.4.13")];
        assert_eq!(bin_for(None, &installed), Some(bin("9.7.4")));
        assert_eq!(
            bin_for(Some(&bin("8.4.9")), &installed),
            Some(bin("8.4.13"))
        );
        assert_eq!(
            bin_for(Some(&bin("5.7.44")), &installed),
            Some(bin("9.7.4"))
        );
        assert_eq!(
            bin_for(Some(there.path()), &installed),
            Some(there.path().to_owned())
        );
        assert_eq!(bin_for(None, &[]), None);
        assert!(version_in(&bin("8.4.13")) > version_in(&bin("8.4.9")));
        assert!(version_in(&bin("10.11.2")) > version_in(&bin("9.7.4")));
    }

    #[test]
    fn an_attached_server_round_trips_and_is_a_record_with_one_port() {
        let e = External {
            kind: "mysql".into(),
            port: 3306,
            user: "root".into(),
            password: "secret".into(),
            bin: Some(PathBuf::from(r"C:\xampp\mysql")),
        };
        assert_eq!(External::from_json(&e.to_json()), Some(e.clone()));
        let r = record("mysql-3306", &e);
        assert_eq!(r.version, VERSION);
        assert_eq!(r.ports.get("mysql"), Some(&3306));
        assert!(r.enabled && r.project.is_none());
        let pg = External {
            kind: "postgres".into(),
            port: 5432,
            ..e
        };
        assert_eq!(record("pg", &pg).ports.get("postgres"), Some(&5432));
    }
}
