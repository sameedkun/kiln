//! A worktree's database ([ADR 0098]): the one its project uses, an empty one of its own, or a
//! copy. Kiln keeps a record of each one it makes, as only those may be offered for deletion
//! when the worktree goes.
//!
//! [ADR 0098]: ../../../docs/adr/0098-worktrees-ready-to-use.md

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use kiln_platform::env_file::value_of;
use kiln_services::copy::Endpoint;
use kiln_state::{PhpRecord, ServiceRecord, StateStore};
use serde_json::{Value, json};

/// The setting with the databases Kiln made for worktrees, as JSON by the worktree's folder.
const KEY: &str = "git.worktrees.databases";
/// Where an SQLite database is, in place of a server's name.
pub const SQLITE: &str = "sqlite";

/// What `--db` asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// The one the project uses.
    Shared,
    Empty,
    Copy,
}

impl Choice {
    /// `--db`'s words; clap has checked them.
    pub fn parse(word: &str) -> Self {
        match word {
            "empty" => Self::Empty,
            "copy" => Self::Copy,
            _ => Self::Shared,
        }
    }

    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Shared => "shared",
            Self::Empty => "empty",
            Self::Copy => "copy",
        }
    }
}

/// A database: on a server Kiln knows, or an SQLite file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Database {
    /// The service's name, or [`SQLITE`].
    pub on: String,
    /// Its name, or the file.
    pub name: String,
}

impl Database {
    pub fn sqlite(file: &Path) -> Self {
        Self {
            on: SQLITE.to_owned(),
            name: file.to_string_lossy().into_owned(),
        }
    }

    /// The file, if it is an SQLite database.
    #[must_use]
    pub fn file(&self) -> Option<&Path> {
        (self.on == SQLITE).then(|| Path::new(&self.name))
    }

    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({"on": self.on, "name": self.name})
    }

    fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            on: v["on"].as_str()?.to_owned(),
            name: v["name"].as_str()?.to_owned(),
        })
    }
}

impl std::fmt::Display for Database {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.on == SQLITE {
            write!(f, "{}", self.name)
        } else {
            write!(f, "{} on {}", self.name, self.on)
        }
    }
}

/// A folder as the record names it: the same however Git or the user spells it, and also when
/// it is gone.
pub fn folder_key(tree: &Path) -> String {
    std::fs::canonicalize(tree)
        .map_or_else(|_| tree.components().collect(), crate::web::strip_verbatim)
        .to_string_lossy()
        .into_owned()
}

fn all(store: &StateStore) -> BTreeMap<String, Database> {
    store
        .setting(KEY)
        .ok()
        .flatten()
        .and_then(|t| serde_json::from_str::<BTreeMap<String, Value>>(&t).ok())
        .map(|m| {
            m.into_iter()
                .filter_map(|(k, v)| Database::from_json(&v).map(|d| (k, d)))
                .collect()
        })
        .unwrap_or_default()
}

fn save(store: &mut StateStore, all: &BTreeMap<String, Database>) -> Result<(), String> {
    let map: BTreeMap<&String, Value> = all.iter().map(|(k, d)| (k, d.to_json())).collect();
    store
        .set_setting(
            KEY,
            &serde_json::to_string(&map).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())
}

/// The database Kiln made for the worktree in `tree`, if it made one.
#[must_use]
pub fn made_for(store: &StateStore, tree: &Path) -> Option<Database> {
    all(store).remove(&folder_key(tree))
}

/// Records that Kiln made `database` for `tree`. The caller holds the change lock.
fn remember(store: &mut StateStore, tree: &Path, database: &Database) -> Result<(), String> {
    let mut every = all(store);
    every.insert(folder_key(tree), database.clone());
    save(store, &every)
}

/// Forgets what Kiln made for `tree`: what is left is the user's. The caller holds the change
/// lock.
pub fn forget_tree(store: &mut StateStore, tree: &str) -> Result<(), String> {
    let mut every = all(store);
    if every.remove(tree).is_some() {
        save(store, &every)?;
    }
    Ok(())
}

/// A database (or, without a name, every one) is gone from the service `on`: one made there
/// later under its name isn't Kiln's. The caller holds the change lock.
pub fn forget(on: &str, name: Option<&str>) -> Result<(), String> {
    let mut store = crate::web::open_store()?;
    let mut every = all(&store);
    let before = every.len();
    every.retain(|_, d| d.on != on || name.is_some_and(|n| d.name != n));
    if every.len() != before {
        save(&mut store, &every)?;
    }
    Ok(())
}

/// The database a project uses, from its `.env`'s text, if Kiln can make another beside it.
///
/// # Errors
/// Why not, as the end of a sentence. Each is a way for a worktree to go on using the project's
/// database while its `.env` says otherwise, or for the new one not to work.
pub fn of_project(store: &StateStore, project: &Path, env: &str) -> Result<Database, String> {
    let value = |k: &str| value_of(env, k).filter(|v| !v.is_empty());
    if let Some(key) = ["DB_URL", "DATABASE_URL"]
        .into_iter()
        .find(|k| value(k).is_some())
    {
        return Err(format!(
            "its .env sets {key}, which counts before DB_DATABASE"
        ));
    }
    let config = project.join("config").join("database.php");
    if std::fs::read_to_string(&config).is_ok_and(|text| !text.contains("DB_DATABASE")) {
        return Err("its config/database.php doesn't read DB_DATABASE".into());
    }
    let connection = value("DB_CONNECTION").ok_or("its .env names no DB_CONNECTION")?;
    let (kinds, port): (&[&str], u16) = match connection.as_str() {
        "mysql" | "mariadb" => (&["mysql", "mariadb"], 3306),
        "pgsql" => (&["postgres"], 5432),
        "sqlite" => {
            return crate::init::sqlite_file(project, env)
                .map(|f| Database::sqlite(&f))
                .ok_or_else(|| {
                    "its SQLite file is given by a path that isn't absolute".to_owned()
                });
        }
        other => return Err(format!("Kiln doesn't know its DB_CONNECTION, {other}")),
    };
    let host = value("DB_HOST").unwrap_or_else(|| "127.0.0.1".into());
    if !matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1") {
        return Err(format!("its database is on {host}, not on this PC"));
    }
    let port = value("DB_PORT").map_or(Some(port), |p| p.parse().ok());
    let name = value("DB_DATABASE").ok_or("its .env names no DB_DATABASE")?;
    let record = server_on(store, kinds, port).ok_or_else(|| {
        format!(
            "its database is on {}, which Kiln neither runs nor has attached (`kiln service attach`)",
            port.map_or_else(|| "a port Kiln can't read".to_owned(), |p| format!("port {p}"))
        )
    })?;
    if !record.enabled {
        return Err(format!(
            "{0} is stopped: `kiln service start {0}` first",
            record.name
        ));
    }
    let provider = crate::service::provider_of(&record.kind)?;
    let login = crate::env::with_external_login(
        &record.name,
        provider
            .env_keys(&record.ports)
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
    )
    .into_iter()
    .find(|(k, _)| k == "DB_USERNAME")
    .map(|(_, v)| v)
    .unwrap_or_default();
    let user = value("DB_USERNAME").unwrap_or_else(|| "root".into());
    if user != login {
        return Err(format!(
            "it logs in to {} as {user}, who may have no rights to a new database (Kiln's is {login})",
            record.name
        ));
    }
    Ok(Database {
        on: record.name,
        name,
    })
}

/// The server of one of `kinds` on `port`, Kiln's or attached (ADR 0091).
fn server_on(store: &StateStore, kinds: &[&str], port: Option<u16>) -> Option<ServiceRecord> {
    let attached = crate::external::all(store);
    store
        .services()
        .unwrap_or_default()
        .into_iter()
        .chain(attached.iter().map(|(n, e)| crate::external::record(n, e)))
        .find(|r| kinds.contains(&r.kind.as_str()) && r.ports.values().any(|p| Some(*p) == port))
}

/// A name for the database of the worktree `slug` beside `main`, not one of `taken` (in
/// lowercase): `shop_feature_checkout`, then `shop_feature_checkout_2`.
fn free_name(main: &str, slug: &str, taken: &BTreeSet<String>) -> String {
    // PostgreSQL cuts a name off at 63 bytes; three are left for `_99`.
    const LONGEST: usize = 60;
    let clean = |text: &str| -> String {
        text.to_ascii_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect()
    };
    let slug: String = clean(slug).chars().take(LONGEST - 10).collect();
    let main: String = clean(main).chars().take(LONGEST - 1 - slug.len()).collect();
    let name = format!("{main}_{slug}");
    if !taken.contains(&name) {
        return name;
    }
    (2..1000)
        .map(|n| format!("{name}_{n}"))
        .find(|n| !taken.contains(n))
        .unwrap_or(name)
}

/// Makes a database for the worktree `slug` in `tree`, on the server its project's `main` is
/// on: empty, or a copy. It is recorded, and `made` told, as soon as it is there, so that a
/// later failure can take it away. `scratch` is where a copy's dump goes meanwhile.
pub fn make_on_server(
    main: &Database,
    slug: &str,
    tree: &Path,
    copy: bool,
    scratch: &Path,
    made: &mut Option<Database>,
) -> Result<Database, String> {
    let (record, provider, dirs) = crate::dump::running(&main.on)?;
    let server = Endpoint {
        provider,
        dirs: &dirs,
        ports: &record.ports,
    };
    let none = || format!("{} has no databases", provider.display_name());
    let there = provider
        .list_databases(&dirs, &record.ports)
        .ok_or_else(none)??;
    let mut taken: BTreeSet<String> = there.iter().map(|(n, _)| n.to_lowercase()).collect();
    let has_main = there.iter().any(|(n, _)| *n == main.name)
        || record.kind != "postgres" && taken.contains(&main.name.to_lowercase());
    if copy && !has_main {
        return Err(format!(
            "{} has no database called {} to copy; `--db empty` makes a new one",
            main.on, main.name
        ));
    }
    // New tables get the character set they get in the project's own.
    let facts = has_main.then(|| server.database(&main.name)).transpose()?;

    let wanted = free_name(&main.name, slug, &BTreeSet::new());
    let owned = {
        let _lock = crate::change_lock()?;
        let name = loop {
            let name = free_name(&main.name, slug, &taken);
            match provider
                .create_database(&dirs, &record.ports, &name)
                .ok_or_else(none)?
            {
                Ok(true) => break name,
                // Someone else's, made since the list was read: never taken over.
                Ok(false) => taken.insert(name),
                Err(e) => return Err(format!("cannot make the database {name}: {e}")),
            };
        };
        let owned = Database {
            on: main.on.clone(),
            name,
        };
        *made = Some(owned.clone());
        remember(&mut crate::web::open_store()?, tree, &owned)?;
        owned
    };
    if owned.name != wanted {
        say!(
            "{} already has a database called {wanted}, which Kiln left alone: this worktree's is {}.",
            main.on,
            owned.name
        );
    }
    if let Some((facts, defaults)) = &facts {
        server.set_defaults(&owned.name, defaults)?;
        if copy {
            crate::out::step(&format!(
                "Copying {} ({}) to {}",
                main.name,
                crate::uninstall::mb(facts.bytes),
                owned.name
            ));
            crate::dump::copy_within(&server, &main.name, &owned.name, scratch)
                .map_err(|e| format!("cannot copy {}: {e}", main.name))?;
        }
    }
    say!(
        "Made the database {owned}{}.",
        if copy {
            format!(", a copy of {}", main.name)
        } else {
            String::new()
        }
    );
    Ok(owned)
}

/// Makes the worktree's own SQLite file at `to`: empty, or a copy of `main`.
pub fn make_sqlite(
    main: &Path,
    to: &Path,
    tree: &Path,
    copy: bool,
    made: &mut Option<Database>,
) -> Result<Database, String> {
    if to.exists() {
        return Err(format!(
            "the branch already has {}: Kiln won't replace it",
            to.display()
        ));
    }
    if copy {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
        copy_sqlite(main, to)?;
        say!("Made {}, a copy of {}.", to.display(), main.display());
    } else {
        crate::init::make_sqlite(to)?;
    }
    let owned = Database::sqlite(to);
    *made = Some(owned.clone());
    let _lock = crate::change_lock()?;
    remember(&mut crate::web::open_store()?, tree, &owned)?;
    Ok(owned)
}

/// An SQLite database copied whole while others may be using it, with what is still in its
/// write-ahead log: `VACUUM INTO` reads it in one transaction.
pub fn copy_sqlite(from: &Path, to: &Path) -> Result<(), String> {
    use rusqlite::{Connection, OpenFlags};
    if to.exists() {
        return Err(format!("{} already exists", to.display()));
    }
    let copied = Connection::open_with_flags(
        from,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .and_then(|db| {
        db.busy_timeout(Duration::from_secs(15))?;
        db.execute("VACUUM INTO ?1", [to.to_string_lossy()])
    });
    copied.map(|_| ()).map_err(|e| {
        let _ = std::fs::remove_file(to);
        format!("cannot copy {}: {e}", from.display())
    })
}

/// Deletes a database Kiln made, and its record. The caller holds the change lock, and has
/// asked and kept a snapshot where that is due.
pub fn drop_on_server(database: &Database) -> Result<(), String> {
    let (record, provider, dirs) = crate::dump::running(&database.on)?;
    provider
        .drop_database(&dirs, &record.ports, &database.name)
        .ok_or_else(|| format!("{} has no databases", provider.display_name()))?
        .map_err(|e| format!("cannot delete {database}: {e}"))?;
    crate::migrate::forget(&database.on, &database.name);
    forget(&database.on, Some(&database.name))
}

/// Whether the server still has it.
pub fn is_there(database: &Database) -> Result<bool, String> {
    let (record, provider, dirs) = crate::dump::running(&database.on)?;
    Ok(provider
        .list_databases(&dirs, &record.ports)
        .ok_or_else(|| format!("{} has no databases", provider.display_name()))??
        .iter()
        .any(|(n, _)| *n == database.name))
}

/// The sites outside `tree` whose `.env` names `database`, which is on a server. Of the server
/// only the port counts: `localhost` and `127.0.0.1` are the same one.
///
/// # Errors
/// The sites can't be read, so nobody knows.
pub fn others_using(database: &Database, tree: &Path) -> Result<Vec<String>, String> {
    let store = crate::web::open_store()?;
    let record = crate::service::record_of(&store, &database.on)?;
    let tree = folder_key(tree);
    Ok(crate::web::resolved(&store)?
        .sites
        .iter()
        .filter(|s| s.alias_of.is_none() && folder_key(&s.project) != tree)
        .filter(|s| {
            std::fs::read_to_string(s.project.join(".env"))
                .is_ok_and(|env| names(&env, &record, &database.name))
        })
        .map(|s| s.host.to_string())
        .collect())
}

/// Whether a `.env` names `database` on the server `record`.
fn names(env: &str, record: &ServiceRecord, database: &str) -> bool {
    let usual = if record.kind == "postgres" {
        5432
    } else {
        3306
    };
    let port = value_of(env, "DB_PORT").filter(|p| !p.is_empty());
    let port = port.map_or(Some(usual), |p| p.parse::<u16>().ok());
    value_of(env, "DB_DATABASE").is_some_and(|n| n.eq_ignore_ascii_case(database))
        && record.ports.values().any(|p| Some(*p) == port)
}

/// Asks a Laravel app itself which database it uses. Nothing connects to it.
const WHICH: &str = "require 'vendor/autoload.php'; \
    $app = require 'bootstrap/app.php'; \
    $app->make('Illuminate\\Contracts\\Console\\Kernel')->bootstrap(); \
    echo PHP_EOL, 'KILN-DATABASE:', $app->make('db')->connection()->getDatabaseName(), PHP_EOL;";

/// The database the Laravel app in `tree` uses, whatever decides it.
///
/// # Errors
/// The app doesn't start, with the last it said.
pub fn used_by_app(tree: &Path, php: &PhpRecord) -> Result<String, String> {
    let mut command = std::process::Command::new(php.dir.join(kiln_php::PHP_EXE));
    command
        .args(["-r", WHICH])
        .current_dir(tree)
        .env("PATH", crate::new::path_with(&php.dir)?)
        .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command
        .output()
        .map_err(|e| format!("cannot run PHP: {e}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .find_map(|l| l.strip_prefix("KILN-DATABASE:"))
        .map(|name| name.trim().to_owned())
        .ok_or_else(|| {
            let errors = String::from_utf8_lossy(&output.stderr);
            let said: Vec<&str> = text
                .lines()
                .chain(errors.lines())
                .filter(|l| !l.trim().is_empty())
                .collect();
            format!(
                "the app doesn't start: {}",
                said[said.len().saturating_sub(4)..].join(" ")
            )
        })
}

/// Whether `named`, as an app names its database, is `owned`.
#[must_use]
pub fn is_it(owned: &Database, named: &str) -> bool {
    match owned.file() {
        Some(file) => {
            named != ":memory:"
                && !named.is_empty()
                && folder_key(file) == folder_key(Path::new(named))
        }
        None => owned.name == named,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> StateStore {
        let mut store = StateStore::open_in_memory().unwrap();
        for (name, kind, role, port, enabled) in [
            ("mysql-9.7", "mysql", "mysql", 3307, true),
            ("postgres-18", "postgres", "postgres", 5432, false),
        ] {
            store
                .put_service(&ServiceRecord {
                    name: name.into(),
                    kind: kind.into(),
                    version: "1".into(),
                    ports: [(role.to_owned(), port)].into(),
                    enabled,
                    project: None,
                    data_root: None,
                })
                .unwrap();
        }
        store
    }

    const MYSQL: &str = "DB_CONNECTION=mysql\nDB_HOST=127.0.0.1\nDB_PORT=3307\nDB_DATABASE=shop\nDB_USERNAME=root\nDB_PASSWORD=\n";

    #[test]
    fn a_projects_database_is_found_or_the_reason_it_cant_have_another_said() {
        let store = store();
        let dir = tempfile::tempdir().unwrap();
        let of = |env: &str| of_project(&store, dir.path(), env);
        assert_eq!(
            of(MYSQL),
            Ok(Database {
                on: "mysql-9.7".into(),
                name: "shop".into()
            })
        );
        for (env, why) in [
            (MYSQL.replace("3307", "3306"), "port 3306"),
            (MYSQL.replace("=root", "=shop"), "logs in"),
            (
                MYSQL.replace("127.0.0.1", "db.example.com"),
                "not on this PC",
            ),
            (MYSQL.replace("=shop\n", "=\n"), "no DB_DATABASE"),
            (MYSQL.replace("=mysql\n", "=tenant\n"), "tenant"),
            (format!("{MYSQL}DB_URL=mysql://a@b/c\n"), "DB_URL"),
            ("APP_NAME=x\n".to_owned(), "no DB_CONNECTION"),
            (
                "DB_CONNECTION=pgsql\nDB_DATABASE=shop\n".to_owned(),
                "kiln service start postgres-18",
            ),
            (
                "DB_CONNECTION=sqlite\nDB_DATABASE=here.sqlite\n".to_owned(),
                "isn't absolute",
            ),
        ] {
            let said = of(&env).unwrap_err();
            assert!(said.contains(why), "{why}: {said}");
        }
        assert_eq!(
            of("DB_CONNECTION=sqlite\n").unwrap().file(),
            Some(&*dir.path().join("database").join("database.sqlite"))
        );
        // A config that names its database itself would go on using the project's.
        std::fs::create_dir(dir.path().join("config")).unwrap();
        std::fs::write(
            dir.path().join("config").join("database.php"),
            "'database' => 'shop'",
        )
        .unwrap();
        assert!(of(MYSQL).unwrap_err().contains("config/database.php"));
    }

    #[test]
    fn a_site_uses_a_database_by_its_name_and_port_however_the_host_is_written() {
        let mysql = store().service("mysql-9.7").unwrap().unwrap();
        assert!(names(MYSQL, &mysql, "shop"));
        assert!(names(
            &MYSQL.replace("127.0.0.1", "localhost"),
            &mysql,
            "Shop"
        ));
        assert!(!names(MYSQL, &mysql, "shop_x"));
        assert!(!names(&MYSQL.replace("3307", "3306"), &mysql, "shop"));
        assert!(!names("DB_DATABASE=shop\n", &mysql, "shop"));
    }

    #[test]
    fn a_worktrees_database_is_named_after_both_and_never_one_that_is_there() {
        let taken = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect();
        assert_eq!(
            free_name("Shop", "feature-checkout", &taken(&[])),
            "shop_feature_checkout"
        );
        assert_eq!(
            free_name("shop", "x", &taken(&["shop_x", "shop_x_2"])),
            "shop_x_3"
        );
        let long = free_name(&"a".repeat(64), &"b".repeat(40), &taken(&[]));
        assert!(
            long.len() <= 60 && long.ends_with(&"b".repeat(40)),
            "{long}"
        );
        assert!(crate::dump::strict_name(&free_name("my.shop$", "ü", &taken(&[]))).is_ok());
    }

    #[test]
    fn what_kiln_made_is_kept_by_folder_and_forgotten_with_the_database() {
        let mut store = store();
        let dir = tempfile::tempdir().unwrap();
        let tree = dir.path().join("shop-x");
        std::fs::create_dir(&tree).unwrap();
        let made = Database {
            on: "mysql-9.7".into(),
            name: "shop_x".into(),
        };
        remember(&mut store, &tree, &made).unwrap();
        assert_eq!(made_for(&store, &tree), Some(made));
        assert_eq!(made_for(&store, dir.path()), None);
        // Found again by its key once the folder is gone.
        let key = folder_key(&tree);
        forget_tree(&mut store, &key).unwrap();
        assert_eq!(made_for(&store, &tree), None);
    }

    #[test]
    fn an_sqlite_copy_has_what_is_still_in_the_log_and_replaces_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (from, to) = (dir.path().join("a.sqlite"), dir.path().join("b.sqlite"));
        let db = rusqlite::Connection::open(&from).unwrap();
        db.execute_batch(
            "PRAGMA journal_mode = WAL; CREATE TABLE t (v TEXT); INSERT INTO t VALUES ('kept');",
        )
        .unwrap();
        copy_sqlite(&from, &to).unwrap();
        let copy = rusqlite::Connection::open(&to).unwrap();
        let v: String = copy.query_row("SELECT v FROM t", [], |r| r.get(0)).unwrap();
        assert_eq!(v, "kept");
        copy.execute("DELETE FROM t", []).unwrap();
        let left: i64 = db
            .query_row("SELECT COUNT(*) FROM t", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 1);
        assert!(
            copy_sqlite(&from, &to)
                .unwrap_err()
                .contains("already exists")
        );
        // One that isn't a database leaves nothing behind.
        let bad = dir.path().join("bad.sqlite");
        std::fs::write(&bad, "x".repeat(5000)).unwrap();
        let none = dir.path().join("none.sqlite");
        assert!(copy_sqlite(&bad, &none).is_err());
        assert!(!none.exists());
    }

    #[test]
    fn an_apps_own_answer_is_compared_as_a_name_or_a_file() {
        let shop = Database {
            on: "mysql-9.7".into(),
            name: "shop_x".into(),
        };
        assert!(is_it(&shop, "shop_x"));
        assert!(!is_it(&shop, "shop"));
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("database.sqlite");
        std::fs::write(&file, "").unwrap();
        let own = Database::sqlite(&file);
        assert!(is_it(&own, &file.to_string_lossy().replace('\\', "/")));
        assert!(!is_it(&own, ":memory:"));
    }
}
