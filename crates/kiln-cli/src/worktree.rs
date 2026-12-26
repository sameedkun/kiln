//! `kiln git worktree add|remove` ([ADR 0098]): a second checkout of a project that works when
//! it is made, with its own address, `.env`, packages and, if asked for, database; and taken
//! away again without losing a database.
//!
//! Neither holds Kiln's change lock while it runs: a checkout, a copied database or Composer
//! takes minutes, and another change must not wait for them. The lock is taken for the moments
//! Kiln's own state changes, and a lock of its own keeps two of them off the same worktree.
//!
//! [ADR 0098]: ../../../docs/adr/0098-worktrees-ready-to-use.md

use std::fs::File;
use std::path::{Path, PathBuf};

use kiln_platform::env_file;
use kiln_state::SiteRecord;
use serde_json::json;

use crate::git::{git, same_folder, slug, worktree_folder, worktrees};
use crate::worktree_db::{self as db, Choice, Database};

/// What `kiln git worktree add` was asked for.
#[derive(Debug)]
pub struct Add<'a> {
    pub site: &'a str,
    pub branch: &'a str,
    pub new: bool,
    pub database: Choice,
    /// Composer, the front end, and the migrations of an empty database.
    pub install: bool,
}

/// Kiln's folder for worktrees: their locks, a dump on its way, snapshots of SQLite files.
fn folder() -> Result<PathBuf, String> {
    let dir = kiln_state::default_local_dir()
        .ok_or("cannot determine Kiln's data folder")?
        .join("worktrees");
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    Ok(dir)
}

/// The SQLite snapshots kept when a worktree's database is deleted: the user's data, so
/// `kiln uninstall` counts them as that.
pub(crate) fn snapshots_folder() -> Option<PathBuf> {
    Some(
        kiln_state::default_local_dir()?
            .join("worktrees")
            .join("snapshots"),
    )
}

/// One worktree being made or removed. The file is locked for as long as that `kiln` runs; one
/// left unlocked means it was cut off.
struct Busy {
    path: PathBuf,
    /// Held for its lock.
    file: File,
    /// An earlier `kiln` was stopped half way.
    cut_off: bool,
}

impl Busy {
    /// By the worktree's folder: a project can have several names, and each would be another
    /// lock for the one folder.
    fn take(dir: &Path, tree: &Path) -> Result<Self, String> {
        let path = dir.join(format!("{}.lock", file_name_for(tree)));
        let cut_off = path.exists();
        let file = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        file.try_lock().map_err(|_| {
            format!(
                "another kiln is making or removing {} now: wait for it to finish",
                tree.display()
            )
        })?;
        Ok(Self {
            path,
            file,
            cut_off,
        })
    }

    fn done(self) {
        let _ = self.file.unlock();
        drop(self.file);
        let _ = std::fs::remove_file(&self.path);
    }
}

/// A file name that stands for a folder: its own, and what tells it from its namesakes.
fn file_name_for(tree: &Path) -> String {
    let key = db::folder_key(tree).to_lowercase();
    // FNV-1a: short, and the same in every version of Kiln.
    let hash = key.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    let name = tree
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    format!("{name}-{hash:016x}")
}

/// What a worktree gets from its project, all found out before anything is made.
#[allow(clippy::struct_excessive_bools)] // one per fact
struct Plan {
    /// The project's site.
    main: String,
    project: PathBuf,
    branch: String,
    /// The branch is made with it.
    makes_branch: bool,
    slug: String,
    host: String,
    folder: PathBuf,
    secure: bool,
    /// The project's `kiln isolate` pin.
    php: Option<String>,
    env: Option<String>,
    choice: Choice,
    /// The database the project uses, or why there can't be another beside it.
    database: Result<Database, String>,
    install: bool,
    /// `--db empty` for a site of plain files: there is no database to make.
    needs_none: bool,
}

/// What this run has made so far, for [`undo`].
#[derive(Default)]
struct Made {
    /// The new branch and the commit it was made at.
    branch: Option<(String, String)>,
    tree: bool,
    linked: bool,
    database: Option<Database>,
    /// The `.env` as Kiln wrote it.
    env: Option<String>,
}

/// The name a worktree of `main` is served as: `feature-checkout.shop.test`.
fn host_for(main: &str, slug: &str) -> String {
    format!("{slug}.{main}")
}

fn branch_tip(project: &Path, branch: &str) -> Option<String> {
    let name = format!("refs/heads/{branch}");
    git(project, &["rev-parse", "--verify", "--quiet", &name])
        .ok()
        .map(|t| t.trim().to_owned())
}

/// Refuses a name that is a site or a proxy already.
fn free_host(store: &kiln_state::StateStore, host: &str) -> Result<(), String> {
    let sites = crate::web::resolved(store)?.sites;
    if let Some(taken) = sites.iter().find(|s| s.host.as_str() == host) {
        return Err(format!(
            "{host} is already a site, for {}",
            taken.project.display()
        ));
    }
    if store.proxy(host).map_err(|e| e.to_string())?.is_some() {
        return Err(format!("{host} is already a proxy of Kiln's"));
    }
    Ok(())
}

/// The project's `.env`, if it has one.
fn read_env(project: &Path) -> Result<Option<String>, String> {
    let file = project.join(".env");
    if !file.is_file() {
        return Ok(None);
    }
    std::fs::read_to_string(&file)
        .map(Some)
        .map_err(|e| format!("cannot read {}: {e}", file.display()))
}

fn plan(o: &Add<'_>, main: String, project: PathBuf, cut_off: bool) -> Result<Plan, String> {
    let slug = slug(o.branch);
    let host = host_for(&main, &slug);
    let folder = worktree_folder(&project, o.branch);
    let inside = git(&project, &["rev-parse", "--show-prefix"])
        .map_err(|e| crate::git::ownership(e, &project))?;
    if !inside.trim().is_empty() {
        return Err(format!(
            "{main} is a folder inside its repository ({}), and a worktree is always the whole repository: Kiln can't serve one for it",
            inside.trim().trim_end_matches('/')
        ));
    }
    if folder.exists() {
        return Err(if cut_off {
            format!(
                "{} is left from an earlier try that was cut off: `kiln git worktree remove {main} {}` takes it away",
                folder.display(),
                o.branch
            )
        } else {
            format!("{} already exists{}", folder.display(), set_aside(&folder))
        });
    }
    if aside_of(&folder).exists() {
        return Err(format!(
            "removing an earlier worktree of {} was cut off, and what was in it is in {}: `kiln git worktree remove {main} {}` finishes what is left, then look there and delete that folder",
            o.branch,
            aside_of(&folder).display(),
            o.branch
        ));
    }
    let there = branch_tip(&project, o.branch).is_some();
    if o.new && there {
        return Err(format!(
            "there already is a branch called {}: leave out --new to check it out",
            o.branch
        ));
    }
    if !o.new && !there {
        // `git worktree add` makes a local branch for one a remote has.
        let remotes = git(
            &project,
            &[
                "for-each-ref",
                "--format=%(refname:lstrip=3)",
                "refs/remotes",
            ],
        )?;
        if !remotes.lines().any(|b| b == o.branch) {
            return Err(format!(
                "{main} has no branch called {}: --new makes it, from the one the site is on",
                o.branch
            ));
        }
    }

    let store = crate::web::open_store()?;
    let tld = kiln_runtime::tld(&store).map_err(|e| e.to_string())?;
    crate::web::host_name_under(&host, &tld)?;
    free_host(&store, &host)?;
    let sites = crate::web::resolved(&store)?.sites;
    let secure = sites
        .iter()
        .any(|s| s.host.as_str() == main && s.alias_of.is_none() && s.secure);
    let env = read_env(&project)?;
    let database = match &env {
        Some(text) => db::of_project(&store, &project, text),
        None => Err("it has no .env".to_owned()),
    };
    let needs_none = o.database == Choice::Empty && db::is_static(&project);
    if o.database != Choice::Shared
        && !needs_none
        && let Err(why) = &database
    {
        return Err(format!(
            "a worktree of {main} can't get a database of its own: {why}. Without --db it uses the same one as {main}"
        ));
    }
    Ok(Plan {
        php: store.isolations().map_err(|e| e.to_string())?.remove(&main),
        main,
        project,
        branch: o.branch.to_owned(),
        makes_branch: !there,
        slug,
        host,
        folder,
        secure,
        env,
        choice: if needs_none {
            Choice::Shared
        } else {
            o.database
        },
        needs_none,
        database,
        install: o.install,
    })
}

/// `kiln git worktree add <site> <branch> [--new] [--db shared|empty|copy] [--no-install]`.
pub fn add(o: &Add<'_>) -> Result<(), String> {
    let (main, project) = crate::git::site(o.site)?;
    crate::git::check_branch(&project, o.branch)?;
    if slug(o.branch).is_empty() {
        return Err(format!("{:?} gives no name for a site", o.branch));
    }
    let dir = folder()?;
    let tree = worktree_folder(&project, o.branch);
    let busy = Busy::take(&dir, &tree)?;
    let cut_off = busy.cut_off;
    let plan = match plan(o, main, project, cut_off) {
        Ok(plan) => plan,
        Err(e) => {
            // Left as it was found: a cut-off one still says so.
            if !cut_off {
                busy.done();
            }
            return Err(e);
        }
    };
    let mut made = Made::default();
    let result = build(&plan, &dir, &mut made);
    let result = result.map_err(|e| {
        let left = undo(&plan, &made);
        if left.is_empty() {
            format!("{e}\nThe worktree wasn't made, and nothing of it was kept.")
        } else {
            format!("{e}\nThe worktree isn't ready. {}", left.join(" "))
        }
    });
    busy.done();
    let notes = result?;
    report(&plan, made.database.as_ref(), &notes);
    Ok(())
}

/// Makes everything; what is left to the user.
fn build(plan: &Plan, dir: &Path, made: &mut Made) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    // What nobody can ask isn't an assistant's to risk (ADR 0100): an app that isn't Laravel's, or
    // one without its packages, may have another database in its settings.
    let can_ask = plan.install && plan.project.join("artisan").is_file();
    if plan.choice != Choice::Shared
        && !can_ask
        && crate::mcp_made::for_assistant()
        && crate::mcp::Allowed::now().access < crate::mcp::Access::Change
    {
        return Err(format!(
            "Kiln can only ask a Laravel app with its packages installed which databases it uses, and can't tell whether this worktree would share another of {}'s: that needs `change`, which the user hasn't allowed (`kiln mcp access change`)",
            plan.main
        ));
    }
    check_out(plan, made)?;
    db::give_id(&plan.folder)?;
    let own_env = plan.folder.join(".env").exists();
    if own_env && plan.choice != Choice::Shared {
        return Err(format!(
            "{} has its .env in Git, so naming another database there would be a change to commit: it can only share {}'s",
            plan.branch, plan.main
        ));
    }

    let url = {
        let _lock = crate::change_lock()?;
        let mut store = crate::web::open_store()?;
        // Asked again under the lock: one linked since isn't this run's to change or unlink.
        free_host(&store, &plan.host)?;
        made.linked = true;
        // An earlier one in this folder that was deleted by hand.
        let key = db::folder_key(&plan.folder);
        db::forget_tree(&mut store, &key)?;
        crate::mcp_made::note(&mut store, Some(&plan.folder), None)?;
        if let Some(php) = &plan.php {
            store.isolate(&plan.host, php).map_err(|e| e.to_string())?;
        }
        drop(store);
        // As the project's own site is served, which was the user's choice.
        crate::web::link_files(
            Some(plan.host.clone()),
            Some(plan.folder.clone()),
            plan.secure,
        )?;
        crate::web::site_urls(&crate::web::open_store()?)
            .remove(&plan.host)
            .unwrap_or_else(|| format!("http://{}/", plan.host))
    };

    let env_database = database(plan, dir, made)?;
    if own_env {
        notes.push(
            "The branch has its .env in Git, so Kiln left it as it is: APP_URL there may name another site.".to_owned(),
        );
    } else if let Some(text) = &plan.env {
        let laravel = plan.folder.join("artisan").is_file();
        let text = env_for(text, &plan.main, &url, laravel, env_database.as_deref());
        std::fs::write(plan.folder.join(".env"), &text)
            .map_err(|e| format!("cannot write {}: {e}", plan.folder.join(".env").display()))?;
        made.env = Some(text.clone());
        say!("Wrote its .env: {}'s, with its own address.", plan.main);
        notes.extend(still_naming(&text, &plan.main, &plan.host));
        if plan.choice != Choice::Shared {
            notes.extend(shares_redis(&text, &plan.main));
        }
    } else if plan.folder.join(".env.example").is_file() {
        notes.push(format!(
            "{} has no .env to copy: `kiln init {}` makes one from .env.example.",
            plan.main,
            plan.folder.display()
        ));
    }

    if plan.install {
        notes.extend(set_up(plan, made.database.as_ref())?);
    } else {
        if plan.choice != Choice::Shared {
            notes.push(format!(
                "Without its packages Kiln couldn't ask the app whether it uses another database besides. One that {} has under another connection, it shares.",
                plan.main
            ));
        }
        notes.push(match plan.choice {
            Choice::Empty => "Its packages aren't installed and its database has no tables: `composer install`, then `php artisan migrate`.".to_owned(),
            _ => "Its packages aren't installed: `composer install`, and npm if it has a front end.".to_owned(),
        });
    }
    if plan.needs_none {
        notes.push(format!(
            "{} is a site of plain files, so no database was made.",
            plan.main
        ));
    }
    if plan.choice == Choice::Copy {
        notes.push(
            "The branch's own new migrations, if any, haven't been run on the copy: `php artisan migrate`.".to_owned(),
        );
    }
    Ok(notes)
}

fn check_out(plan: &Plan, made: &mut Made) -> Result<(), String> {
    let path = plan.folder.to_string_lossy().into_owned();
    crate::out::step(&format!("Checking out {}", plan.branch));
    let named = plan.branch.as_str();
    // One that isn't here but on a remote is made by Git, tracking it.
    let from_here = plan.makes_branch && !remote_has(&plan.project, named);
    let result = if from_here {
        git(&plan.project, &["worktree", "add", "-b", named, &path])
    } else {
        git(&plan.project, &["worktree", "add", &path, named])
    };
    // Also after a failure: Git keeps a new branch whose checkout failed, and a whole worktree
    // whose post-checkout hook did.
    made.tree = result.is_ok()
        || worktrees(&plan.project)
            .is_ok_and(|all| all.iter().any(|(p, _)| same_folder(p, &plan.folder)));
    if plan.makes_branch {
        made.branch = branch_tip(&plan.project, named).map(|tip| (named.to_owned(), tip));
    }
    result?;
    say!("Made a worktree of {named} in {}.", plan.folder.display());
    Ok(())
}

fn remote_has(project: &Path, branch: &str) -> bool {
    git(
        project,
        &[
            "for-each-ref",
            "--format=%(refname:lstrip=3)",
            "refs/remotes",
        ],
    )
    .is_ok_and(|all| all.lines().any(|b| b == branch))
}

/// Makes the worktree's database, if it gets one of its own; the `DB_DATABASE` its `.env` needs.
fn database(plan: &Plan, dir: &Path, made: &mut Made) -> Result<Option<String>, String> {
    let Ok(main) = &plan.database else {
        // Checked before for one of its own; shared, whatever its .env says goes on.
        return Ok(None);
    };
    let env = plan.env.as_deref().unwrap_or_default();
    let named = env_file::value_of(env, "DB_DATABASE").is_some_and(|v| !v.is_empty());
    match (main.file(), plan.choice) {
        // Laravel's own place for it is in each folder: named, so that both use the project's.
        (Some(file), Choice::Shared) => Ok(Some(slashes(file))),
        (None, Choice::Shared) => Ok(None),
        (Some(file), choice) => {
            let to = plan.folder.join("database").join("database.sqlite");
            db::make_sqlite(
                file,
                &to,
                &plan.folder,
                choice == Choice::Copy,
                &mut made.database,
            )?;
            Ok(named.then(|| slashes(&to)))
        }
        (None, choice) => {
            let scratch = dir.join(format!("{}.sql", file_name_for(&plan.folder)));
            // Left by a run that was cut off.
            let _ = std::fs::remove_file(&scratch);
            let own = db::make_on_server(
                main,
                &plan.slug,
                &plan.folder,
                choice == Choice::Copy,
                &scratch,
                &mut made.database,
            )?;
            Ok(Some(own.name))
        }
    }
}

/// A path as a `.env` takes it without quoting backslashes.
fn slashes(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.into_owned()
    }
}

/// Packages, the check that the app uses the database it was given, migrations, front end.
fn set_up(plan: &Plan, own: Option<&Database>) -> Result<Vec<String>, String> {
    let without = "(`--no-install` makes the worktree without its packages, to look into it)";
    let tree = &plan.folder;
    crate::init::install_packages(tree).map_err(|e| format!("{e} {without}"))?;
    let laravel =
        tree.join("artisan").is_file() && tree.join("vendor").join("autoload.php").is_file();
    let migrate = laravel && plan.choice == Choice::Empty;
    let mut notes = Vec::new();
    if let Some(own) = own.filter(|_| laravel) {
        // Asked before anything is migrated: a project can choose its database in its own code,
        // and migrations can be for another connection, whose settings came with the .env.
        let all = crate::app_databases::of(tree, &crate::init::php_for(tree)?, &[])
            .map_err(|e| format!("Kiln can't tell which databases it would use: {e} {without}"))?;
        crate::app_databases::only(own, &all).map_err(|why| {
            format!(
                "a worktree of {} can't be kept to a database of its own: {why}. It can only share {}'s",
                plan.main, plan.main
            )
        })?;
    }
    notes
        .extend(crate::init::finish_worktree(tree, migrate).map_err(|e| format!("{e} {without}"))?);
    Ok(notes)
}

/// The project's `.env` for a worktree: its own address, and the database if it needs another
/// name. Every other line stays.
fn env_for(text: &str, main: &str, url: &str, laravel: bool, database: Option<&str>) -> String {
    let url = url.trim_end_matches('/');
    let mut out = text.to_owned();
    let old = env_file::value_of(text, "APP_URL");
    if old.is_some() || laravel {
        let path = old.as_deref().and_then(|old| path_on(old, main));
        out = env_file::set(
            &out,
            "APP_URL",
            &format!("{url}{}", path.unwrap_or_default()),
        );
    }
    if let Some(name) = database {
        out = env_file::set(&out, "DB_DATABASE", name);
    }
    out
}

/// The path of `url`, if it is on `host`: `/app` of `http://shop.test:8080/app`.
fn path_on<'a>(url: &'a str, host: &str) -> Option<&'a str> {
    let (_, rest) = url.split_once("://")?;
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let named = authority.split(':').next()?;
    named
        .eq_ignore_ascii_case(host)
        .then(|| path.trim_end_matches('/'))
}

/// The other keys that name the project's address, by name only: a value may be a secret.
fn still_naming(env: &str, main: &str, host: &str) -> Option<String> {
    let keys: Vec<String> = env_file::settings(env)
        .into_iter()
        .filter(|(_, v)| v.to_ascii_lowercase().replace(host, "").contains(main))
        .map(|(k, _)| k)
        .collect();
    (!keys.is_empty()).then(|| {
        format!(
            "Its .env still names {main} in {}: change that there if this branch needs its own.",
            keys.join(", ")
        )
    })
}

/// What a worktree with its own database still shares through Redis.
fn shares_redis(env: &str, main: &str) -> Option<String> {
    let on_redis = |keys: &[&str]| {
        keys.iter()
            .any(|k| env_file::value_of(env, k).as_deref() == Some("redis"))
    };
    let shared: Vec<&str> = [
        ("cache", &["CACHE_STORE", "CACHE_DRIVER"][..]),
        ("sessions", &["SESSION_DRIVER"]),
        ("queue", &["QUEUE_CONNECTION"]),
    ]
    .into_iter()
    .filter(|(_, keys)| on_redis(keys))
    .map(|(what, _)| what)
    .collect();
    (!shared.is_empty()).then(|| {
        format!(
            "Its {} still go through the same Redis as {main}'s: another REDIS_PREFIX in its .env keeps them apart.",
            shared.join(" and ")
        )
    })
}

fn report(plan: &Plan, own: Option<&Database>, notes: &[String]) {
    let url = crate::web::open_store()
        .ok()
        .and_then(|s| crate::web::site_urls(&s).remove(&plan.host))
        .unwrap_or_default();
    let resolves = crate::web::resolves(&plan.host);
    for note in notes {
        say!("Note: {note}");
    }
    say!(
        "Ready: {url} is {} in {}.",
        plan.branch,
        plan.folder.display()
    );
    match (own, &plan.database) {
        (Some(own), _) => say!("Its database: {own}. {}'s is left alone.", plan.main),
        (None, Ok(main)) => say!(
            "It shares {}'s database, {main}: what it changes there, {} sees too.",
            plan.main,
            plan.main
        ),
        (None, Err(_)) => {}
    }
    if !resolves {
        say!(
            "Browsers don't find its name yet: `kiln hosts sync` adds it, with administrator approval each time; `kiln dns on` asks once, and later names work at once."
        );
    }
    crate::out::data(json!({
        "host": plan.host,
        "url": url,
        "path": plan.folder,
        "branch": plan.branch,
        "resolves": resolves,
        "database": {
            "choice": plan.choice.word(),
            "own": own.map(Database::to_json),
        },
        "installed": plan.install,
        "notes": notes,
    }));
}

/// What a new worktree gets in the folders Git ignores, from Kiln, Composer, npm and the app's
/// first start. The `.env` and an SQLite file are looked at by themselves.
const KNOWN: &[&str] = &[
    "vendor/",
    "node_modules/",
    "public/storage",
    "public/build/",
    "bootstrap/cache/",
    "storage/framework/",
    "storage/logs/",
    // Composer and npm write these in a project without them.
    "composer.lock",
    "package-lock.json",
];

/// Whether two `.env` texts are the same but for the `APP_KEY` Laravel may have made.
fn same_env(a: &str, b: &str) -> bool {
    let rest = |text: &str| -> Vec<String> {
        text.lines()
            .filter(|l| !l.trim_start().starts_with("APP_KEY="))
            .map(|l| l.trim_end().to_owned())
            .collect()
    };
    rest(a) == rest(b)
}

/// What is in a failed worktree in `at` that this run didn't put there.
///
/// # Errors
/// Nobody can tell.
fn theirs(at: &Path, made: &Made) -> Result<Vec<String>, String> {
    let own_file = made
        .database
        .as_ref()
        .and_then(Database::file)
        .and_then(|f| f.file_name())
        .map(|f| format!("database/{}", f.to_string_lossy()));
    let mut found = Vec::new();
    for (state, path) in changes(at, true)? {
        let new = state == "??" || state == "!!";
        let ours = if path == ".env" {
            made.env.as_ref().is_some_and(|env| {
                std::fs::read_to_string(at.join(".env")).is_ok_and(|now| same_env(env, &now))
            })
        } else {
            KNOWN.iter().any(|k| path.starts_with(k)) || own_file.as_deref() == Some(&path)
        };
        if !(new && ours) {
            found.push(path);
        }
    }
    Ok(found)
}

/// What Git sees changed in the worktree in `at`, each with its state; with `ignored`, also what
/// it ignores: a folder as one where a rule names the folder, else file by file.
///
/// # Errors
/// Git can't say, or `at` has lost its `.git`: Git would answer for a repository around it.
fn changes(at: &Path, ignored: bool) -> Result<Vec<(String, String)>, String> {
    if !at.join(".git").is_file() {
        return Err(format!(
            "{} isn't a worktree any more: its .git file is gone{}",
            at.display(),
            set_aside(at)
        ));
    }
    let mut args = vec!["status", "--porcelain", "-z"];
    args.extend(ignored.then_some("--ignored=matching"));
    Ok(git(at, &args)?
        .split('\0')
        .filter(|e| !e.is_empty())
        // A renamed file's old name comes alone; it counts like any other.
        .map(|e| match (e.get(..2), e.get(3..)) {
            (Some(state), Some(path)) => (state.to_owned(), path.to_owned()),
            _ => (String::new(), e.to_owned()),
        })
        .collect())
}

/// Takes away what a failed `add` made; what couldn't be, for the user. If something in the
/// folder isn't this run's, or that can't be told, everything stays.
fn undo(plan: &Plan, made: &Made) -> Vec<String> {
    let tree = &plan.folder;
    let kept = |why: String| {
        vec![format!(
            "It was kept, as {why}: look at {}, then `kiln git worktree remove {} {}` takes it away.",
            tree.display(),
            plan.main,
            plan.branch
        )]
    };
    let mut left = Vec::new();
    let key = db::folder_key(tree);
    if made.tree {
        let whose = |at: &Path| match theirs(at, made) {
            Ok(files) if files.is_empty() => Ok(()),
            Ok(files) => Err(format!(
                "files in it aren't Kiln's ({})",
                files[..files.len().min(5)].join(", ")
            )),
            Err(e) => Err(format!("Kiln can't tell whose the files in it are: {e}")),
        };
        if let Err(why) = whose(tree) {
            return kept(why);
        }
        // Out of the way first: a program that has a file there open stops it here, with
        // everything still in place; then looked at again, as nobody can write there now.
        let aside = match move_aside(tree) {
            Ok(aside) => aside,
            Err(e) => return kept(e),
        };
        if let Err(why) = whose(&aside).and_then(|()| forget_in_git(&plan.project, tree)) {
            return kept(match put_back(&aside, tree) {
                Ok(()) => why,
                Err(e) => format!("{why}; {e}"),
            });
        }
        if let Err(e) = delete(&aside) {
            left.push(e);
        }
    }
    if made.linked
        && let Err(e) = unlink(std::slice::from_ref(&plan.host))
    {
        left.push(format!("{} couldn't be unlinked: {e}.", plan.host));
    }
    if let Some((branch, tip)) = &made.branch
        && branch_tip(&plan.project, branch).as_ref() == Some(tip)
        && let Err(e) = git(&plan.project, &["branch", "-D", "--", branch])
    {
        left.push(format!("The new branch {branch} is still there: {e}."));
    }
    if let Some(own) = &made.database {
        let gone = crate::change_lock().and_then(|_lock| match own.file() {
            Some(_) => Ok(()),
            None => db::drop_on_server(own),
        });
        if let Err(e) = gone {
            left.push(format!("The database {own} is still there: {e}."));
        }
    }
    if !tree.exists() {
        let forgotten = crate::change_lock()
            .and_then(|_lock| db::forget_tree(&mut crate::web::open_store()?, &key));
        if let Err(e) = forgotten {
            left.push(format!("Kiln still lists it: {e}."));
        }
    }
    left
}

/// Where a worktree waits while it is taken away: beside its place, under a name no parked
/// folder serves.
fn aside_of(tree: &Path) -> PathBuf {
    let name = tree
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    tree.with_file_name(format!(".{name}.kiln-removing"))
}

/// For an error about `tree`: where an earlier removal that was cut off left what was in it.
fn set_aside(tree: &Path) -> String {
    let aside = aside_of(tree);
    if aside.exists() {
        format!(
            ". An earlier removal of it was cut off, and what was in it then is in {}",
            aside.display()
        )
    } else {
        String::new()
    }
}

/// Moves a worktree out of its place, whole. Windows does that only when no program has
/// anything in it open, and deleting then can't stop half way.
///
/// # Errors
/// It is in use; everything is where it was.
fn move_aside(tree: &Path) -> Result<PathBuf, String> {
    let aside = aside_of(tree);
    if aside.exists() {
        return Err(format!(
            "{} is in the way, left from an earlier removal: look at it and delete it",
            aside.display()
        ));
    }
    kiln_sys::rename_replace(tree, &aside).map_err(|e| {
        format!(
            "{} is in use: a program has a file or folder in it open (an editor, a terminal, a running command). Close it and try again ({e})",
            tree.display()
        )
    })?;
    Ok(aside)
}

fn put_back(aside: &Path, tree: &Path) -> Result<(), String> {
    kiln_sys::rename_replace(aside, tree).map_err(|e| {
        format!(
            "it is in {} now, as it couldn't be moved back: {e}",
            aside.display()
        )
    })
}

/// Has Git forget the worktree whose folder has been moved out of `tree`. Git still refuses one
/// that is locked.
fn forget_in_git(project: &Path, tree: &Path) -> Result<(), String> {
    git(project, &["worktree", "remove", &tree.to_string_lossy()]).map(|_| ())
}

/// Deletes a worktree that was moved aside and looked at. Links go themselves, never what they
/// lead to: Git left them, and with them the folder, behind ([I-124]).
///
/// [I-124]: ../../../docs/issues.md#i-124
fn delete(aside: &Path) -> Result<(), String> {
    std::fs::remove_dir_all(aside).map_err(|e| {
        format!(
            "Not all of it could be deleted ({e}): what is left is in {}, and can go.",
            aside.display()
        )
    })
}

/// Stops serving `hosts` and forgets their PHP pins and extra names.
fn unlink(hosts: &[String]) -> Result<(), String> {
    let _lock = crate::change_lock()?;
    let mut store = crate::web::open_store()?;
    let mut any = false;
    let mut roots = Vec::new();
    for host in hosts {
        roots.extend(store.site(host).map_err(|e| e.to_string())?.map(|s| s.root));
        any |= store.remove_site(host).map_err(|e| e.to_string())?;
        store.unisolate(host).map_err(|e| e.to_string())?;
        crate::domain::forget(&mut store, host)?;
    }
    // One whose folder was deleted by hand may still have its app (ADR 0102).
    let left = crate::site_app::leave(&mut store, |project| roots.iter().any(|r| r == project));
    crate::queries::forget_gone(&mut store)?;
    if any {
        crate::web::apply_site_change(&store)?;
    }
    left
}

/// What happens to the database Kiln made for a worktree, on a server, when the worktree goes.
enum Fate {
    /// There is none.
    None,
    /// The server keeps it.
    Kept(Database),
    /// To be deleted once the worktree is gone; its snapshot.
    Deleted(Database, PathBuf),
    /// It isn't on its server any more.
    Gone(Database),
}

/// `kiln git worktree remove <site> <branch> [--delete-database]`: no longer served, then
/// removed by Git, which refuses when it has uncommitted changes (Kiln never forces). A
/// database Kiln made for it stays, unless its deletion is asked for.
pub fn remove(site: &str, branch: &str, delete: bool) -> Result<(), String> {
    let (main, project) = crate::git::site(site)?;
    crate::git::check_branch(&project, branch)?;
    let trees = worktrees(&project)?;
    if !trees.iter().any(|(_, b)| b.as_deref() == Some(branch)) {
        return finish_cut_off(&main, &worktree_folder(&project, branch), branch);
    }
    let (at, tree) = trees
        .iter()
        .enumerate()
        .find(|(_, (_, b))| b.as_deref() == Some(branch))
        // Git writes `/` on Windows too.
        .map(|(i, (p, _))| (i, p.components().collect::<PathBuf>()))
        .ok_or_else(|| format!("{main} has no worktree on {branch}"))?;
    if at == 0 || same_folder(&tree, &project) {
        return Err(format!(
            "{} is the project itself on {branch}, not a worktree of it",
            tree.display()
        ));
    }
    let dir = folder()?;
    let busy = Busy::take(&dir, &tree)?;
    let cut_off = busy.cut_off;
    // Another one may have taken it away while this one read the list.
    let still = worktrees(&project)?
        .iter()
        .any(|(p, b)| b.as_deref() == Some(branch) && p.components().eq(tree.components()));
    let result = if still {
        take_away(&main, &project, &tree, branch, delete)
    } else {
        Err(format!("{main} has no worktree on {branch}"))
    };
    if result.is_ok() || !cut_off {
        let _ = std::fs::remove_file(dir.join(format!("{}.sql", file_name_for(&tree))));
        busy.done();
    }
    result
}

/// Git has no worktree on the branch. If that is because an earlier removal was cut off after
/// Git had forgotten it, the rest is done here, all but deleting the folder: it may have been
/// used since, so it is only named.
fn finish_cut_off(main: &str, tree: &Path, branch: &str) -> Result<(), String> {
    let none = || format!("{main} has no worktree on {branch}{}", set_aside(tree));
    let aside = aside_of(tree);
    if tree.exists() || !aside.exists() {
        return Err(none());
    }
    let busy = Busy::take(&folder()?, tree)?;
    let key = db::folder_key(tree);
    let store = crate::web::open_store()?;
    let hosts: Vec<String> = store
        .sites()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|s| db::folder_key(&s.root) == key)
        .map(|s| s.host)
        .collect();
    let record = db::recorded(&store, tree);
    drop(store);
    unlink(&hosts)?;
    let own = record.map(|r| r.database).filter(|d| d.file().is_none());
    if let Some(own) = &own {
        settle(&Fate::Kept(own.clone()))?;
    }
    {
        let _lock = crate::change_lock()?;
        db::forget_tree(&mut crate::web::open_store()?, &key)?;
    }
    busy.done();
    say!(
        "An earlier removal of the worktree of {branch} was cut off, and is finished now but for its folder: what was in it is in {}. Look at it, then delete it.",
        aside.display()
    );
    crate::out::data(json!({
        "path": tree,
        "branch": branch,
        "site": main,
        "left_in": aside,
        "files": [],
        "database": own.map(|d| json!({"state": "kept", "on": d.on, "name": d.name})),
    }));
    Ok(())
}

fn take_away(
    main: &str,
    project: &Path,
    tree: &Path,
    branch: &str,
    delete_database: bool,
) -> Result<(), String> {
    // An earlier removal was cut off with the worktree out of its place.
    let aside = aside_of(tree);
    if !tree.exists() && aside.join(".git").is_file() {
        put_back(&aside, tree)?;
    }
    let key = db::folder_key(tree);
    // Deleted by hand, it only has to be forgotten.
    let there = tree.exists();
    if there {
        refuse_if_working(tree)?;
    }
    let store = crate::web::open_store()?;
    let links: Vec<SiteRecord> = store
        .sites()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|s| db::folder_key(&s.root) == key)
        .collect();
    let hosts: Vec<String> = links.iter().map(|s| s.host.clone()).collect();
    // Of a folder that is gone nobody can tell whether its worktree was the one recorded.
    let record = if there {
        db::record_for(&store, tree)
    } else {
        db::recorded(&store, tree)
    };
    let parked = store.parked().map_err(|e| e.to_string())?;
    drop(store);

    let ours = record.as_ref().map(|r| r.database.clone());
    let delete_file = delete_database && ours.as_ref().is_some_and(|d| d.file().is_some());
    let fate = decide(tree, there, record, delete_database)?;

    let mut kept = Vec::new();
    if there {
        let aside = move_aside(tree)?;
        let out = (|| {
            // Again, now that nobody can write there.
            refuse_if_working(&aside)?;
            let own = ours.as_ref().and_then(Database::file);
            let own = own
                .and_then(|f| f.strip_prefix(tree).ok())
                .map(|f| aside.join(f));
            kept = copy_out(&aside, tree, own.as_deref(), delete_file)?;
            forget_in_git(project, tree)
        })();
        if let Err(e) = out {
            for k in &kept {
                let _ = std::fs::remove_file(&k.to);
            }
            put_back(&aside, tree).map_err(|again| format!("{e}; {again}"))?;
            return Err(format!("{e}. Nothing was removed"));
        }
        // From here on it is gone: what follows is said, and stops nothing.
        if let Err(e) = unlink(&hosts) {
            say!("Note: {} still served: {e}.", hosts.join(", "));
        }
        if let Err(e) = delete(&aside) {
            say!("Note: {e}");
        }
    } else {
        forget_in_git(project, tree)?;
        unlink(&hosts)?;
    }
    // Its folder may be in a parked one, which served it under its own name.
    if hosts.is_empty() && parked.iter().any(|p| tree.parent() == Some(p)) {
        let _lock = crate::change_lock()?;
        crate::web::apply_site_change(&crate::web::open_store()?)?;
    }
    say!(
        "Removed the worktree in {}; the branch {branch} stays.",
        tree.display()
    );
    for k in &kept {
        if k.snapshot {
            say!(
                "Deleted its database; a snapshot is kept: {}.",
                k.to.display()
            );
        } else {
            say!("Its database {} is kept as {}.", k.name, k.to.display());
        }
    }
    let said = settle(&fate);
    {
        let _lock = crate::change_lock()?;
        db::forget_tree(&mut crate::web::open_store()?, &key)?;
    }
    crate::out::data(json!({
        "path": tree,
        "branch": branch,
        "site": main,
        "files": kept.iter().map(|k| json!({
            "name": k.name, "state": if k.snapshot { "deleted" } else { "kept" }, "to": k.to,
        })).collect::<Vec<_>>(),
        "database": match &fate {
            Fate::None => serde_json::Value::Null,
            Fate::Kept(d) => json!({"state": "kept", "on": d.on, "name": d.name}),
            Fate::Gone(d) => json!({"state": "gone", "on": d.on, "name": d.name}),
            Fate::Deleted(d, snapshot) => json!({
                "state": if said.is_ok() { "deleted" } else { "kept" },
                "on": d.on, "name": d.name, "snapshot": snapshot,
            }),
        },
    }));
    said
}

/// Refuses to take a worktree away while it has something to lose, or something runs in it.
fn refuse_if_working(tree: &Path) -> Result<(), String> {
    let changed: Vec<String> = changes(tree, false)?.into_iter().map(|(_, p)| p).collect();
    if !changed.is_empty() {
        return Err(format!(
            "{} has uncommitted changes ({}): commit or stash them first; Kiln doesn't remove them",
            tree.display(),
            changed[..changed.len().min(5)].join(", ")
        ));
    }
    // A database among them is copied out instead.
    let hidden: Vec<String> = hidden_changes(tree)?
        .into_iter()
        .filter(|f| !is_sqlite(&tree.join(f)))
        .collect();
    if !hidden.is_empty() {
        return Err(format!(
            "{} has changes Git was told not to look at ({}), which would go with it: copy them, or `git update-index --no-skip-worktree --no-assume-unchanged` and commit them",
            tree.display(),
            hidden[..hidden.len().min(5)].join(", ")
        ));
    }
    // Git keeps a submodule's own commits in the worktree's folder of its own, and would delete
    // them with it.
    let git_folder = git(tree, &["rev-parse", "--absolute-git-dir"])?;
    if Path::new(git_folder.trim()).join("modules").is_dir() {
        return Err(format!(
            "{} has submodules of its own, whose commits would go with it: remove it with Git once they are pushed",
            tree.display()
        ));
    }
    let running: Vec<String> = crate::web::open_store()?
        .services()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|s| s.project.as_deref().is_some_and(|p| same_folder(p, tree)))
        .map(|s| s.name)
        .collect();
    match running.first() {
        None => Ok(()),
        Some(first) => Err(format!(
            "{} run in it: `kiln service remove {first}` first",
            running.join(", ")
        )),
    }
}

/// Works out what happens to the database Kiln made for the worktree on a server, and keeps a
/// snapshot, before anything is taken away. Only one Kiln made for this worktree, and that is
/// still the one it made, is ever deleted.
fn decide(
    tree: &Path,
    there: bool,
    record: Option<db::Record>,
    delete: bool,
) -> Result<Fate, String> {
    let Some(record) = record else {
        if delete {
            return Err(
                "Kiln made no database for this worktree, so it won't delete one: leave out --delete-database".into(),
            );
        }
        return Ok(Fate::None);
    };
    let own = record.database.clone();
    if own.file().is_some() {
        return Ok(Fate::None);
    }
    let sure = || {
        if !there {
            return Err(format!(
                "the worktree's folder is gone, so Kiln can't tell whether {own} was made for it"
            ));
        }
        record.is_still_there()?;
        let others = db::others_using(&own, tree)?;
        if !others.is_empty() {
            return Err(format!("{own} is used by {} too", others.join(", ")));
        }
        Ok(())
    };
    if delete {
        if !db::is_there(&own)? {
            return Ok(Fate::Gone(own));
        }
        sure().map_err(|why| {
            format!("{why}, so Kiln won't delete it: leave out --delete-database, and `kiln db drop {} {}` if you want it gone", own.on, own.name)
        })?;
    } else if sure().is_err() || !asked(&own.to_string()) {
        return Ok(Fate::Kept(own));
    }
    let snapshot = crate::snapshot::before_replacing(&own.on, &own.name).map_err(|e| {
        format!(
            "couldn't keep a snapshot of {} first, so nothing was removed: {e}",
            own.name
        )
    })?;
    Ok(Fate::Deleted(own, snapshot))
}

/// An SQLite database copied out of a worktree before it goes.
struct CopiedOut {
    /// Its path in the worktree.
    name: String,
    to: PathBuf,
    /// Kept as a snapshot, as its deletion was asked for.
    snapshot: bool,
}

/// Copies every SQLite database out of a worktree waiting in `aside`, whoever made it and
/// whatever any setting says: Git ignores them, and they would go without a word. Beside `tree`,
/// its place; Kiln's `own` to the snapshots, if it is to be deleted.
fn copy_out(
    aside: &Path,
    tree: &Path,
    own: Option<&Path>,
    delete_own: bool,
) -> Result<Vec<CopiedOut>, String> {
    let mut files = Vec::new();
    databases_in(aside, true, &mut files)?;
    let hidden = hidden_changes(aside)?;
    let mut lost = Vec::new();
    for file in files {
        let name = file.strip_prefix(aside).unwrap_or(&file);
        let name = name.to_string_lossy().replace('\\', "/");
        // One Git has is on the branch, but for what Git was told not to look at, and what is
        // still in its write-ahead log.
        let mut log = file.clone().into_os_string();
        log.push("-wal");
        let logged = std::fs::metadata(&log).is_ok_and(|m| m.len() > 0);
        if logged
            || hidden.contains(&name)
            || git(aside, &["ls-files", "--error-unmatch", "--", &name]).is_err()
        {
            lost.push((file, name));
        }
    }
    let alone = lost.len() == 1;
    let mut out: Vec<CopiedOut> = Vec::new();
    for (file, name) in lost {
        let snapshot = delete_own && own.is_some_and(|o| same_folder(o, &file));
        let to = if snapshot {
            snapshot_of(tree)
        } else {
            beside(tree, (!alone).then_some(file.as_path()))
        };
        if let Err(e) = to
            .and_then(|to| db::copy_sqlite(&file, &to).map(|()| to))
            .map(|to| {
                out.push(CopiedOut {
                    name: name.clone(),
                    to,
                    snapshot,
                });
            })
        {
            for done in &out {
                let _ = std::fs::remove_file(&done.to);
            }
            return Err(format!(
                "its database {name} would go with it, and couldn't be copied out first ({e}): move it yourself"
            ));
        }
    }
    Ok(out)
}

/// The files Git has and was told not to look at (`--skip-worktree`, `--assume-unchanged`) that
/// aren't as it has them: changes no `git status` shows, which would go with the worktree.
fn hidden_changes(tree: &Path) -> Result<Vec<String>, String> {
    let listed = git(tree, &["ls-files", "-v", "-z"])?;
    let mut changed = Vec::new();
    for entry in listed.split('\0') {
        // `H` is a file like any other.
        let Some((_, name)) = entry.split_once(' ').filter(|(flag, _)| *flag != "H") else {
            continue;
        };
        // Not checked out at all, as in a sparse checkout: nothing to lose.
        if std::fs::symlink_metadata(tree.join(name)).is_err() {
            continue;
        }
        let has = git(tree, &["ls-files", "-s", "-z", "--", name])?;
        let is = git(tree, &["hash-object", "--", name]).unwrap_or_default();
        let same = has.split(' ').nth(1) == Some(is.trim());
        if !same {
            changed.push(name.to_owned());
        }
    }
    Ok(changed)
}

/// Whether a file starts as an SQLite database does.
fn is_sqlite(file: &Path) -> bool {
    use std::io::Read;
    let mut head = Vec::new();
    std::fs::File::open(file)
        .and_then(|f| f.take(16).read_to_end(&mut head))
        .is_ok_and(|_| head == b"SQLite format 3\0")
}

/// Every SQLite database under `dir`, by what is in the file. Not in the packages, and links
/// aren't followed.
fn databases_in(dir: &Path, top: bool, found: &mut Vec<PathBuf>) -> Result<(), String> {
    use std::io::Read;
    let cannot = |e: std::io::Error| format!("cannot read {}: {e}", dir.display());
    for entry in std::fs::read_dir(dir).map_err(cannot)? {
        let entry = entry.map_err(cannot)?;
        let (path, name) = (entry.path(), entry.file_name());
        let kind = entry.file_type().map_err(cannot)?;
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            if name != "node_modules" && !(top && (name == "vendor" || name == ".git")) {
                databases_in(&path, false, found)?;
            }
            continue;
        }
        let mut head = Vec::new();
        std::fs::File::open(&path)
            .and_then(|f| f.take(16).read_to_end(&mut head))
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let named = path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("sqlite") || x.eq_ignore_ascii_case("sqlite3"));
        // One that says it is a database and doesn't look like one, encrypted for example, is
        // found too: it can't be copied, and stops the removal.
        if head == b"SQLite format 3\0" || (named && !head.is_empty()) {
            found.push(path);
        }
    }
    Ok(())
}

/// On a terminal, whether to delete the worktree's database as well; no otherwise.
fn asked(database: &str) -> bool {
    use std::io::IsTerminal;
    !crate::out::json()
        && std::io::stdin().is_terminal()
        && crate::apply::confirm(&format!(
            "Delete its database too ({database})? A snapshot is kept"
        ))
}

/// Does what [`decide`] decided, once the worktree is gone.
fn settle(fate: &Fate) -> Result<(), String> {
    match fate {
        Fate::None => {}
        Fate::Gone(own) => say!("Its database, {own}, was already gone."),
        Fate::Kept(own) => say!(
            "Its database {own} is kept: `kiln db drop {} {}` deletes it.",
            own.on,
            own.name
        ),
        Fate::Deleted(own, snapshot) => {
            let _lock = crate::change_lock()?;
            db::drop_on_server(own)
                .map_err(|e| format!("the worktree is gone, but its database isn't: {e}"))?;
            say!(
                "Deleted its database {own}; a snapshot is kept: {}.",
                snapshot.display()
            );
        }
    }
    Ok(())
}

/// Where a worktree's SQLite database is kept: beside its folder, under its name; with the
/// file's own as well when there are several. Never over another.
fn beside(tree: &Path, file: Option<&Path>) -> Result<PathBuf, String> {
    let name = |p: Option<&std::ffi::OsStr>| {
        p.map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let mut name_of = name(tree.file_name());
    if let Some(file) = file {
        name_of = format!("{name_of}-{}", name(file.file_stem()));
    }
    free(|n| tree.with_file_name(format!("{name_of}{n}.sqlite")))
}

/// The first of `path`'s names, without a number and then with `-2` and on, that is free.
fn free(path: impl Fn(&str) -> PathBuf) -> Result<PathBuf, String> {
    std::iter::once(String::new())
        .chain((2..1000).map(|n| format!("-{n}")))
        .map(|n| path(&n))
        .find(|p| !p.exists())
        .ok_or_else(|| "there is no free name for it".to_owned())
}

/// Where the snapshot of a worktree's own SQLite database goes.
fn snapshot_of(tree: &Path) -> Result<PathBuf, String> {
    let dir = snapshots_folder().ok_or("cannot determine Kiln's data folder")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let name = tree
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stamp = crate::snapshot::stamp_of(time::OffsetDateTime::now_utc());
    free(|n| dir.join(format!("{name}--{stamp}{n}.sqlite")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENV: &str = "APP_NAME=Shop\r\nAPP_URL=http://shop.test:8080/app\r\n# DB_HOST=x\r\nDB_CONNECTION=mysql\r\nDB_DATABASE=shop\r\nSESSION_DOMAIN=.shop.test\r\nAPI=https://api.example.com\r\n";

    #[test]
    fn a_worktrees_env_is_its_projects_with_its_own_address_and_database() {
        let text = env_for(
            ENV,
            "shop.test",
            "https://x.shop.test/",
            true,
            Some("shop_x"),
        );
        assert_eq!(
            text,
            ENV.replace("http://shop.test:8080/app", "https://x.shop.test/app")
                .replace("DB_DATABASE=shop", "DB_DATABASE=shop_x")
        );
        // Another address (Laravel's default, a tunnel) is replaced whole.
        let text = env_for(
            "APP_URL=http://localhost/x\n",
            "shop.test",
            "http://x.shop.test/",
            true,
            None,
        );
        assert_eq!(text, "APP_URL=http://x.shop.test\n");
        // Not Laravel's, and without the key: not given one.
        assert_eq!(
            env_for("A=b\n", "shop.test", "http://x/", false, None),
            "A=b\n"
        );
        assert!(
            env_for("A=b\n", "shop.test", "http://x/", true, None).contains("APP_URL=http://x")
        );
    }

    #[test]
    fn what_still_leads_to_the_project_is_named_without_its_value() {
        let env = env_for(ENV, "shop.test", "https://x.shop.test/", true, None);
        let said = still_naming(&env, "shop.test", "x.shop.test").unwrap();
        assert!(said.contains("SESSION_DOMAIN"), "{said}");
        assert!(!said.contains("APP_URL") && !said.contains("API"), "{said}");
        assert_eq!(still_naming("A=b\n", "shop.test", "x.shop.test"), None);
        let redis = shares_redis("CACHE_STORE=redis\nQUEUE_CONNECTION=redis\n", "shop.test");
        assert!(redis.unwrap().contains("cache and queue"));
        assert_eq!(shares_redis("CACHE_STORE=database\n", "shop.test"), None);
    }

    #[test]
    fn an_env_is_as_kiln_wrote_it_whatever_key_laravel_made() {
        let env = "A=1\nAPP_KEY=\nB=2\n";
        assert!(same_env(env, "A=1\r\nAPP_KEY=base64:x=\r\nB=2\r\n"));
        assert!(!same_env(env, "A=1\nAPP_KEY=\nB=3\n"));
        assert!(!same_env(env, "A=1\nAPP_KEY=\nB=2\nC=mine\n"));
    }

    #[test]
    fn links_go_and_what_they_lead_to_stays() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside");
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("data.txt"), "precious").unwrap();
        let tree = dir.path().join("tree");
        std::fs::create_dir_all(tree.join("public")).unwrap();
        let link = tree.join("public").join("storage");
        #[cfg(windows)]
        {
            // As `php artisan storage:link` makes it.
            let made = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&link)
                .arg(&outside)
                .output()
                .unwrap();
            assert!(made.status.success());
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        delete(&tree).unwrap();
        assert!(!tree.exists());
        assert!(outside.join("data.txt").is_file());
    }

    #[test]
    fn one_kiln_at_a_time_works_on_a_worktree() {
        let dir = tempfile::tempdir().unwrap();
        let first = Busy::take(dir.path(), &dir.path().join("shop-x")).unwrap();
        assert!(!first.cut_off);
        assert!(Busy::take(dir.path(), &dir.path().join("shop-x")).is_err());
        Busy::take(dir.path(), &dir.path().join("shop-y"))
            .unwrap()
            .done();
        // Its kiln was killed: the lock goes with it, the file stays and says so.
        drop(first);
        let next = Busy::take(dir.path(), &dir.path().join("shop-x")).unwrap();
        assert!(next.cut_off);
        next.done();
        assert!(
            !Busy::take(dir.path(), &dir.path().join("shop-x"))
                .unwrap()
                .cut_off
        );
    }

    #[test]
    fn a_kept_sqlite_file_goes_beside_the_folder_and_over_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let tree = dir.path().join("shop-x");
        let to = |file: Option<&Path>| beside(&tree, file).unwrap();
        assert_eq!(to(None), dir.path().join("shop-x.sqlite"));
        std::fs::write(dir.path().join("shop-x.sqlite"), "").unwrap();
        assert_eq!(to(None), dir.path().join("shop-x-2.sqlite"));
        let file = Path::new("database").join("tenant.sqlite");
        assert_eq!(to(Some(&file)), dir.path().join("shop-x-tenant.sqlite"));
    }
}
