//! A worktree's database ([ADR 0098]): the one its project uses, an empty one of its own, or a
//! copy. Kiln keeps a record of each one it makes, as only those may be offered for deletion
//! when the worktree goes.
//!
//! [ADR 0098]: ../../../docs/adr/0098-worktrees-ready-to-use.md

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use kiln_platform::env_file::value_of;
use kiln_services::copy::Endpoint;
use kiln_state::{ServiceRecord, StateStore};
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

    pub fn from_json(v: &Value) -> Option<Self> {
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

/// What Kiln knows of a database it made for a worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub database: Database,
    /// The worktree's own id ([`worktree_id`]): the folder may hold another one by now.
    worktree: String,
    /// What the database was marked with ([`mark`]), where that is known: its name may be
    /// another one's by now.
    mark: Option<String>,
}

impl Record {
    /// Whether the database is still the one Kiln made.
    ///
    /// # Errors
    /// It isn't, or nobody can tell, as for `MySQL` on a server Kiln doesn't run.
    pub fn is_still_there(&self) -> Result<(), String> {
        match (&self.mark, mark(&self.database)) {
            (Some(then), Some(now)) if *then == now => Ok(()),
            (Some(_), Some(_)) => Err(format!(
                "{} isn't the one Kiln made any more: it was made again since",
                self.database
            )),
            _ => Err(format!(
                "Kiln can't tell whether {} is still the one it made",
                self.database
            )),
        }
    }
}

fn all(store: &StateStore) -> BTreeMap<String, Record> {
    let read = |v: &Value| {
        Some(Record {
            database: Database::from_json(v)?,
            worktree: v["worktree"].as_str()?.to_owned(),
            mark: v["mark"].as_str().map(str::to_owned),
        })
    };
    store
        .setting(KEY)
        .ok()
        .flatten()
        .and_then(|t| serde_json::from_str::<BTreeMap<String, Value>>(&t).ok())
        .map(|m| {
            m.into_iter()
                .filter_map(|(k, v)| read(&v).map(|r| (k, r)))
                .collect()
        })
        .unwrap_or_default()
}

fn save(store: &mut StateStore, all: &BTreeMap<String, Record>) -> Result<(), String> {
    let map: BTreeMap<&String, Value> = all
        .iter()
        .map(|(k, r)| {
            let mut v = r.database.to_json();
            v["worktree"] = r.worktree.as_str().into();
            v["mark"] = json!(r.mark);
            (k, v)
        })
        .collect();
    store
        .set_setting(
            KEY,
            &serde_json::to_string(&map).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())
}

/// What tells a database from one made later under its name; None when nothing does.
pub fn mark(database: &Database) -> Option<String> {
    if let Some(file) = database.file() {
        return kiln_sys::file_id(file).ok();
    }
    let (record, provider, dirs) = crate::dump::running(&database.on).ok()?;
    let data = (record.version != crate::external::VERSION).then_some(dirs.data.as_path());
    Endpoint {
        provider,
        dirs: &dirs,
        ports: &record.ports,
    }
    .mark(&database.name, data)
}

/// The name of the file in a worktree's Git folder that says which one it is.
const ID_FILE: &str = "kiln-id";

/// Git's own folder for the worktree in `tree`, from the `.git` file there. It goes with the
/// worktree, however that is removed.
fn git_folder(tree: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(tree.join(".git")).ok()?;
    let path = PathBuf::from(text.strip_prefix("gitdir:")?.trim());
    Some(if path.is_absolute() {
        path
    } else {
        tree.join(path)
    })
}

/// The id Kiln gave the worktree in `tree` when it made it. One made there since, by Git or
/// anyone, has none.
#[must_use]
pub fn worktree_id(tree: &Path) -> Option<String> {
    std::fs::read_to_string(git_folder(tree)?.join(ID_FILE))
        .ok()
        .filter(|id| !id.is_empty())
}

/// Gives the worktree Kiln has just made its id.
pub fn give_id(tree: &Path) -> Result<String, String> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| format!("cannot make an id: {e}"))?;
    let id = format!("{:032x}", u128::from_be_bytes(bytes));
    let file = git_folder(tree)
        .ok_or_else(|| format!("{} isn't a worktree of Git's", tree.display()))?
        .join(ID_FILE);
    std::fs::write(&file, &id).map_err(|e| format!("cannot write {}: {e}", file.display()))?;
    Ok(id)
}

/// What Kiln made for the worktree that is in `tree` now, if it made one.
#[must_use]
pub fn record_for(store: &StateStore, tree: &Path) -> Option<Record> {
    let record = recorded(store, tree)?;
    (worktree_id(tree)? == record.worktree).then_some(record)
}

/// What Kiln made for a worktree in the folder `tree`, whichever is there now, if any.
#[must_use]
pub fn recorded(store: &StateStore, tree: &Path) -> Option<Record> {
    all(store).remove(&folder_key(tree))
}

/// Records that Kiln made `database` for `tree`. The caller holds the change lock.
fn remember(store: &mut StateStore, tree: &Path, database: &Database) -> Result<(), String> {
    let worktree =
        worktree_id(tree).ok_or_else(|| format!("{} has lost its id", tree.display()))?;
    let mut every = all(store);
    every.insert(
        folder_key(tree),
        Record {
            database: database.clone(),
            worktree,
            mark: mark(database),
        },
    );
    save(store, &every)?;
    // An SQLite file is in the folder, and an assistant's with it.
    match database.file() {
        Some(_) => Ok(()),
        None => crate::mcp_made::note(store, None, Some(database)),
    }
}

/// Forgets what Kiln made for `tree`: what is left is the user's. The caller holds the change
/// lock.
pub fn forget_tree(store: &mut StateStore, tree: &str) -> Result<(), String> {
    crate::mcp_made::forget_worktree(store, tree)?;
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
    every.retain(|_, r| {
        r.database.on != on || name.is_some_and(|n| !r.database.name.eq_ignore_ascii_case(n))
    });
    if every.len() != before {
        save(&mut store, &every)?;
    }
    crate::mcp_made::forget_databases(&mut store, on, name)
}

/// Whether a project is a site of plain files, which can't use a database: nothing in it is
/// code that runs on a server, nor settings for any. Of any other project without a database in
/// its `.env` nobody knows: its own code may name one.
#[must_use]
pub fn is_static(project: &Path) -> bool {
    fn plain(dir: &Path) -> bool {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return false;
        };
        for entry in entries {
            let (Ok(kind), path) = (match entry {
                Ok(e) => (e.file_type(), e.path()),
                Err(_) => return false,
            }) else {
                return false;
            };
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            let ok = if name == ".git" {
                true
            } else if kind.is_dir() {
                plain(&path)
            } else {
                !(kind.is_symlink()
                    || name.starts_with(".env")
                    || path
                        .extension()
                        .is_some_and(|x| x.eq_ignore_ascii_case("php"))
                    || matches!(name.as_str(), "package.json" | "composer.json" | "artisan"))
            };
            if !ok {
                return false;
            }
        }
        true
    }
    plain(project)
}

/// Kiln has replaced a database itself (a rollback drops it and makes it again): what was marked
/// `old` is the one there now. The caller holds the change lock.
pub fn replaced(on: &str, name: &str, old: Option<&str>) -> Result<(), String> {
    let Some(old) = old else {
        return Ok(());
    };
    let new = mark(&Database {
        on: on.to_owned(),
        name: name.to_owned(),
    });
    let mut store = crate::web::open_store()?;
    let mut every = all(&store);
    let mut any = false;
    for r in every.values_mut() {
        if r.database.on == on && r.mark.as_deref() == Some(old) {
            r.mark.clone_from(&new);
            any = true;
        }
    }
    if any {
        save(&mut store, &every)?;
    }
    crate::mcp_made::replaced(&mut store, on, old, new.as_deref())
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
            let from = crate::loading::to_read(&main.on, Some(&main.name))?;
            crate::loading::whole(&main.on, &main.name)?;
            let turn = crate::loading::to_fill_with_a_copy(&owned.on, &owned.name)?;
            let filling = crate::loading::begin_with(
                turn,
                &owned.on,
                Some(&owned.name),
                &format!("the copy of {}", main.name),
                None,
            )?;
            crate::dump::copy_within(&server, &main.name, &owned.name, scratch)
                .map_err(|e| format!("cannot copy {}: {e}", main.name))?;
            filling.done();
            drop(from);
            if let Some(rounds) = crate::dump::rounds(&server, &main.name) {
                say!("Note: {}. The copy is made of one.", rounds.text);
            }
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
    crate::loading::forget(&database.on, Some(&database.name));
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

/// The sites outside `tree` whose files name `database`, which is on a server.
///
/// # Errors
/// The sites can't be read, so nobody knows.
pub fn others_using(database: &Database, tree: &Path) -> Result<Vec<String>, String> {
    let tree = folder_key(tree);
    Ok(projects_using(database)?
        .into_iter()
        .filter(|(_, project)| folder_key(project) != tree)
        .map(|(host, _)| host)
        .collect())
}

/// Every site, with its folder, whose `.env` names `database`, which is on a server. Of the
/// server only the port counts: `localhost` and `127.0.0.1` are the same one.
///
/// # Errors
/// The sites can't be read, so nobody knows.
pub fn projects_using(database: &Database) -> Result<Vec<(String, PathBuf)>, String> {
    let store = crate::web::open_store()?;
    let record = crate::service::record_of(&store, &database.on)?;
    Ok(crate::web::resolved(&store)?
        .sites
        .into_iter()
        .filter(|s| s.alias_of.is_none())
        .filter(|s| {
            named_in(&s.project)
                .iter()
                .any(|n| is_on(n, &record, &database.name))
        })
        .map(|s| (s.host.to_string(), s.project))
        .collect())
}

/// A database as a project's settings name it, as far as they can be read here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named {
    /// None: one nobody can tell, such as `${APP_NAME}`. It may be any.
    pub name: Option<String>,
    port: Port,
    /// Whether it is an SQLite file, where that is known.
    file: Option<bool>,
}

/// The port a project's settings give for a database.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Port {
    Given(u16),
    /// None given: the engine's usual one.
    Usual,
    /// One nobody can tell: it may be any.
    Unknown,
}

impl Port {
    /// Whether it may be `port`, on a server whose engine usually has `usual`.
    fn may_be(self, port: u16, usual: u16) -> bool {
        match self {
            Self::Given(p) => p == port,
            Self::Usual => port == usual,
            Self::Unknown => true,
        }
    }
}

/// One of a project's settings.
enum Setting {
    Missing,
    /// There, and taken from somewhere else: a variable, or code.
    Elsewhere,
    Is(String),
}

impl Setting {
    /// From a value as a dotenv file has it: `${NAME}` is another setting's.
    fn in_env(value: Option<String>) -> Self {
        match value {
            None => Self::Missing,
            Some(v) if v.is_empty() => Self::Missing,
            Some(v) if v.contains('$') => Self::Elsewhere,
            Some(v) => Self::Is(v),
        }
    }

    fn port(&self) -> Option<Port> {
        match self {
            Self::Missing => None,
            Self::Elsewhere => Some(Port::Unknown),
            Self::Is(p) => Some(p.parse().map_or(Port::Unknown, Port::Given)),
        }
    }
}

/// What a file of settings says of databases, gathered: a URL's parts and the single keys fill
/// each other's gaps, so every name counts with every port.
#[derive(Default)]
struct Said {
    names: Vec<Option<String>>,
    ports: Vec<Port>,
    file: Option<bool>,
    /// It uses a server, whether or not it names a database there.
    server: bool,
}

impl Said {
    /// `mysql://user:password@host:3306/shop?options`; an SQLite file's URL gives its path.
    fn url(&mut self, url: &str) {
        let Some((scheme, rest)) = url.split_once("://") else {
            self.names.push(None);
            self.ports.push(Port::Unknown);
            return;
        };
        let file = scheme.starts_with("sqlite");
        self.file = Some(file);
        self.server |= !file;
        let rest = rest.split(['?', '#']).next().unwrap_or_default();
        let (authority, name) = rest.split_once('/').unwrap_or((rest, ""));
        // `%` stands for another character.
        if name.contains(['$', '%']) {
            self.names.push(None);
        } else if !name.is_empty() {
            self.names.push(Some(name.to_owned()));
        }
        let host = authority.rsplit('@').next().unwrap_or_default();
        self.host(host);
    }

    /// The port in `host:3306` or `[::1]:3306`, or a host nobody can tell. An IPv6 address by
    /// itself is all colons and has none.
    fn host(&mut self, host: &str) {
        let port = match host.rsplit_once(']') {
            Some((_, after)) => after.strip_prefix(':'),
            None => host
                .split_once(':')
                .map(|(_, port)| port)
                .filter(|_| host.parse::<std::net::Ipv6Addr>().is_err()),
        };
        if let Some(port) = port {
            self.ports
                .push(port.parse().map_or(Port::Unknown, Port::Given));
        } else if host.contains('$') {
            self.ports.push(Port::Unknown);
        }
    }

    fn all(mut self) -> Vec<Named> {
        // Laravel's config has a name of its own for a server without one.
        if self.names.is_empty() && self.server {
            self.names.push(None);
        }
        if self.ports.is_empty() {
            self.ports.push(Port::Usual);
        }
        let (ports, file) = (self.ports, self.file);
        self.names
            .into_iter()
            .flat_map(|name| {
                ports.iter().map(move |port| Named {
                    name: name.clone(),
                    port: *port,
                    file,
                })
            })
            .collect()
    }
}

/// Every database the settings `read` gives name, by any of the names Laravel, Bedrock, Symfony
/// and `WordPress` have for it.
fn named_by(read: impl Fn(&str) -> Setting) -> Vec<Named> {
    let mut said = Said::default();
    match read("DB_CONNECTION") {
        Setting::Is(c) if c == "sqlite" => said.file = Some(true),
        Setting::Is(c) if matches!(c.as_str(), "mysql" | "mariadb" | "pgsql" | "sqlsrv") => {
            said.file = Some(false);
            // A URL names it, where there is one.
            let url = |k| !matches!(read(k), Setting::Missing);
            said.server = !url("DB_URL") && !url("DATABASE_URL");
        }
        _ => {}
    }
    said.ports.extend(read("DB_PORT").port());
    for key in ["DB_DATABASE", "DB_NAME"] {
        match read(key) {
            Setting::Missing => {}
            Setting::Elsewhere => said.names.push(None),
            Setting::Is(name) => said.names.push(Some(name)),
        }
    }
    // `WordPress` has the port in the host.
    match read("DB_HOST") {
        Setting::Missing => {}
        Setting::Elsewhere => said.host("$"),
        Setting::Is(host) => said.host(&host),
    }
    said.all()
}

/// The same for `DB_URL` and `DATABASE_URL`, of which only the parts that matter have to be
/// readable, with the single keys filling their gaps.
fn named_by_urls(value: impl Fn(&str) -> Option<String>) -> Vec<Named> {
    let urls: Vec<String> = ["DB_URL", "DATABASE_URL"]
        .iter()
        .filter_map(|k| value(k).filter(|v| !v.is_empty()))
        .collect();
    if urls.is_empty() {
        return Vec::new();
    }
    let mut said = Said::default();
    for url in urls {
        said.url(&url);
    }
    match Setting::in_env(value("DB_DATABASE")) {
        Setting::Missing => {}
        Setting::Elsewhere => said.names.push(None),
        Setting::Is(name) => said.names.push(Some(name)),
    }
    said.ports.extend(Setting::in_env(value("DB_PORT")).port());
    said.all()
}

/// A project's file as text: None when there is none.
///
/// # Errors
/// There is one, and it can't be read as text.
fn text_of(file: &Path) -> Result<Option<String>, ()> {
    match std::fs::read(file) {
        Ok(bytes) => String::from_utf8(bytes).map(Some).map_err(|_| ()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(()),
    }
}

/// Every database the files of `project` name: `.env`, `.env.local` and `wp-config.php`. A file
/// that is there and can't be read may name any.
#[must_use]
pub fn named_in(project: &Path) -> Vec<Named> {
    let any = || {
        vec![Named {
            name: None,
            port: Port::Unknown,
            file: None,
        }]
    };
    let mut all = Vec::new();
    for file in [".env", ".env.local"] {
        match text_of(&project.join(file)) {
            Ok(None) => {}
            Ok(Some(env)) => {
                all.extend(named_by(|k| Setting::in_env(value_of(&env, k))));
                all.extend(named_by_urls(|k| value_of(&env, k)));
            }
            Err(()) => all.extend(any()),
        }
    }
    match text_of(&project.join("wp-config.php")) {
        Ok(None) => {}
        Ok(Some(config)) => all.extend(named_by(|k| {
            match kiln_platform::php_defines::value_of(&config, k) {
                Some(v) if v.is_empty() => Setting::Missing,
                Some(v) => Setting::Is(v),
                // Defined by code, such as `getenv()`.
                None if config.contains(&format!("'{k}'"))
                    || config.contains(&format!("\"{k}\"")) =>
                {
                    Setting::Elsewhere
                }
                None => Setting::Missing,
            }
        })),
        Err(()) => all.extend(any()),
    }
    all
}

impl Named {
    /// Whether it may be `database` on a server at `port`, whose engine usually has `usual`.
    fn may_be_on(&self, database: &str, port: u16, usual: u16) -> bool {
        self.port.may_be(port, usual)
            && match &self.name {
                Some(name) => name.eq_ignore_ascii_case(database),
                None => self.file != Some(true),
            }
    }
}

/// Whether `named` is `database` on the server `record`, or may be.
fn is_on(named: &Named, record: &ServiceRecord, database: &str) -> bool {
    let usual = if record.kind == "postgres" {
        5432
    } else {
        3306
    };
    record
        .ports
        .values()
        .any(|port| named.may_be_on(database, *port, usual))
}

/// Whether a project's files name the database that `to`, a connection of another app's, leads
/// to, or may: what can't be told counts.
#[must_use]
pub fn names(project: &Path, to: &crate::app_databases::Connection) -> bool {
    let named = named_in(project);
    if to.driver != "sqlite" {
        let usual = if to.driver == "pgsql" { 5432 } else { 3306 };
        return named
            .iter()
            .any(|n| n.may_be_on(&to.database, to.port, usual));
    }
    let key = folder_key(Path::new(&to.database));
    let used = [".env", ".env.local"].map(|f| {
        let env = text_of(&project.join(f)).ok().flatten()?;
        crate::init::sqlite_file(project, &env)
    });
    let is_it = |file: &Path| folder_key(file) == key;
    // Laravel's own place for it, with nothing said.
    is_it(&project.join("database").join("database.sqlite"))
        || used.iter().flatten().any(|f| is_it(f))
        || named.iter().any(|n| match &n.name {
            Some(name) => is_it(&project.join(name)) || is_it(Path::new(name)),
            None => n.file != Some(false),
        })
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
        let dir = tempfile::tempdir().unwrap();
        let names = |env: &str, database: &str| {
            std::fs::write(dir.path().join(".env"), env).unwrap();
            named_in(dir.path())
                .iter()
                .any(|n| is_on(n, &mysql, database))
        };
        for env in [
            MYSQL.to_owned(),
            MYSQL.replace("127.0.0.1", "localhost"),
            MYSQL.replace("3307", "${PORT}"),
            "DB_URL=mysql://root:p@ss@127.0.0.1:3307/shop?charset=utf8\n".to_owned(),
            "DATABASE_URL=\"mysql://root@localhost:3307/shop\"\n".to_owned(),
            "DB_NAME=shop\nDB_HOST=127.0.0.1:3307\n".to_owned(),
        ] {
            assert!(names(&env, "Shop"), "{env}");
            assert!(!names(&env, "shop_x"), "{env}");
        }
        for env in [
            MYSQL.replace("3307", "3306"),
            "DB_DATABASE=shop\n".to_owned(),
            "DB_URL=mysql://root@localhost/shop\n".to_owned(),
            "DB_NAME=shop\n".to_owned(),
        ] {
            assert!(!names(&env, "shop"), "{env}");
        }
    }

    /// What can't be read may name any database: it counts as naming the one asked about.
    /// `::1` has no port in it: read as port 1, a site there wasn't seen to use its database, and
    /// `kiln test` could have run on it.
    #[test]
    fn an_ipv6_host_isnt_taken_for_a_port() {
        let dir = tempfile::tempdir().unwrap();
        let on = |env: &str, port: u16| {
            std::fs::write(dir.path().join(".env"), env).unwrap();
            named_in(dir.path())
                .iter()
                .any(|n| n.may_be_on("shop", port, 3306))
        };
        for host in ["::1", "[::1]", "0:0:0:0:0:0:0:1"] {
            let env = format!("DB_CONNECTION=mysql\nDB_HOST={host}\nDB_DATABASE=shop\n");
            assert!(on(&env, 3306), "{host}");
            assert!(!on(&env, 3307), "{host}");
            assert!(on(&format!("{env}DB_PORT=3307\n"), 3307), "{host}");
        }
        assert!(on("DB_HOST=[::1]:3307\nDB_NAME=shop\n", 3307));
        assert!(!on("DB_HOST=[::1]:3307\nDB_NAME=shop\n", 3306));
        assert!(on("DB_URL=mysql://root@[::1]/shop\n", 3306));
        assert!(on("DB_URL=mysql://root@[::1]:3307/shop\n", 3307));
        // A socket, and what nobody can read, may still be any.
        assert!(on("DB_HOST=localhost:/tmp/x.sock\nDB_NAME=shop\n", 3307));
        assert!(on("DB_HOST=${H}\nDB_NAME=shop\n", 3307));
    }

    #[test]
    fn settings_nobody_can_read_count_as_using_the_database() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("shop");
        std::fs::create_dir(&project).unwrap();
        let shop = crate::app_databases::Connection {
            name: "mysql".into(),
            default: true,
            driver: "mysql".into(),
            host: "127.0.0.1".into(),
            port: 3307,
            database: "shop".into(),
            state: crate::app_databases::State::There,
        };
        let uses = |env: &[u8]| {
            std::fs::write(project.join(".env"), env).unwrap();
            names(&project, &shop)
        };
        for env in [
            // Laravel takes what a URL leaves out from the other keys.
            &b"DB_URL=mysql://root@127.0.0.1/shop\nDB_PORT=3307\n"[..],
            b"DB_URL=mysql://root@127.0.0.1:3307\nDB_DATABASE=shop\n",
            b"DB_CONNECTION=mysql\nDB_PORT=3307\nDB_DATABASE=${APP_NAME}\n",
            b"DB_URL=${MYSQL_URL}\n",
            // Named in its config, or by nothing: Laravel's own default.
            b"DB_CONNECTION=mysql\nDB_PORT=3307\n",
            b"# caf\xe9\nDB_PORT=3307\nDB_DATABASE=blog\n",
        ] {
            assert!(uses(env), "{}", String::from_utf8_lossy(env));
        }
        for env in [
            &b"DB_PORT=3307\nDB_DATABASE=blog\n"[..],
            b"DB_PORT=3306\nDB_DATABASE=${APP_NAME}\n",
            b"DB_URL=mysql://root@127.0.0.1:3306/shop\n",
            b"DB_CONNECTION=mysql\nDB_URL=mysql://root:${PW}@127.0.0.1:3307/blog\n",
            b"APP_NAME=x\n",
        ] {
            assert!(!uses(env), "{}", String::from_utf8_lossy(env));
        }
        // There, and not readable at all.
        std::fs::remove_file(project.join(".env")).unwrap();
        assert!(!names(&project, &shop));
        std::fs::create_dir(project.join(".env")).unwrap();
        assert!(names(&project, &shop));
        // WordPress's, taken from somewhere else.
        std::fs::remove_dir(project.join(".env")).unwrap();
        let config =
            "<?php define('DB_NAME', getenv('WP_DB')); define('DB_HOST', 'localhost:3307');";
        std::fs::write(project.join("wp-config.php"), config).unwrap();
        assert!(names(&project, &shop));
    }

    #[test]
    fn a_projects_databases_are_read_from_each_of_its_files() {
        let dir = tempfile::tempdir().unwrap();
        let write = |file: &str, text: &str| std::fs::write(dir.path().join(file), text).unwrap();
        write(".env", "DB_DATABASE=one\n");
        write(".env.local", "DATABASE_URL=mysql://a@b/two\n");
        write(
            "wp-config.php",
            "<?php define( 'DB_NAME', 'three' ); define('DB_HOST', 'x:1');",
        );
        let mut names: Vec<_> = named_in(dir.path())
            .into_iter()
            .map(|n| n.name.unwrap())
            .collect();
        names.dedup();
        assert_eq!(names, ["one", "two", "three"]);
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
        let git = dir.path().join("git");
        std::fs::create_dir(&git).unwrap();
        std::fs::write(tree.join(".git"), format!("gitdir: {}\n", git.display())).unwrap();
        assert!(remember(&mut store, &tree, &made).is_err(), "it has no id");
        give_id(&tree).unwrap();
        // Marked by the server, which isn't there in this test.
        let record = |store: &mut StateStore| {
            let worktree = worktree_id(&tree).unwrap();
            let mark = Some("1".to_owned());
            let database = made.clone();
            let one = Record {
                database,
                worktree,
                mark,
            };
            save(store, &[(folder_key(&tree), one)].into()).unwrap();
        };
        record(&mut store);
        let found = |store: &StateStore| record_for(store, &tree).map(|r| r.database);
        assert_eq!(found(&store), Some(made.clone()));
        assert_eq!(record_for(&store, dir.path()), None);
        // Another worktree in the same folder, made by Git or by Kiln.
        std::fs::remove_file(git.join(ID_FILE)).unwrap();
        assert_eq!(found(&store), None);
        give_id(&tree).unwrap();
        assert_eq!(found(&store), None);
        record(&mut store);
        assert!(found(&store).is_some());
        // Found again by its key once the folder is gone.
        let key = folder_key(&tree);
        forget_tree(&mut store, &key).unwrap();
        assert_eq!(recorded(&store, &tree), None);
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
}
