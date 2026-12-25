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

use crate::git::{dirty, git, same_folder, slug, worktree_folder, worktrees};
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
    fn take(dir: &Path, host: &str) -> Result<Self, String> {
        let path = dir.join(format!("{host}.lock"));
        let cut_off = path.exists();
        let file = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        file.try_lock().map_err(|_| {
            format!("another kiln is making or removing {host} now: wait for it to finish")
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

/// What a worktree gets from its project, all found out before anything is made.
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
}

/// What this run has made so far, for [`undo`].
#[derive(Default)]
struct Made {
    /// The new branch and the commit it was made at.
    branch: Option<(String, String)>,
    tree: bool,
    linked: bool,
    database: Option<Database>,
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
            format!("{} already exists", folder.display())
        });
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
    let sites = crate::web::resolved(&store)?.sites;
    if let Some(taken) = sites.iter().find(|s| s.host.as_str() == host) {
        return Err(format!(
            "{host} is already a site, for {}",
            taken.project.display()
        ));
    }
    if store.proxy(&host).map_err(|e| e.to_string())?.is_some() {
        return Err(format!("{host} is already a proxy of Kiln's"));
    }
    let secure = sites
        .iter()
        .any(|s| s.host.as_str() == main && s.alias_of.is_none() && s.secure);
    let env_file = project.join(".env");
    let env = if env_file.is_file() {
        Some(
            std::fs::read_to_string(&env_file)
                .map_err(|e| format!("cannot read {}: {e}", env_file.display()))?,
        )
    } else {
        None
    };
    let database = match &env {
        Some(text) => db::of_project(&store, &project, text),
        None => Err("it has no .env".to_owned()),
    };
    if o.database != Choice::Shared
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
        choice: o.database,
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
    let busy = Busy::take(&dir, &host_for(&main, &slug(o.branch)))?;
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
    check_out(plan, made)?;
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
        made.linked = true;
        if let Some(php) = &plan.php {
            store.isolate(&plan.host, php).map_err(|e| e.to_string())?;
        }
        drop(store);
        crate::web::link(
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
        notes.push(match plan.choice {
            Choice::Empty => "Its packages aren't installed and its database has no tables: `composer install`, then `php artisan migrate`.".to_owned(),
            _ => "Its packages aren't installed: `composer install`, and npm if it has a front end.".to_owned(),
        });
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
    made.tree = plan.folder.exists();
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
            let scratch = dir.join(format!("{}.sql", plan.host));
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
        // Asked before anything is migrated: a project can choose its database in its own code.
        match db::used_by_app(tree, &crate::init::php_for(tree)?) {
            Ok(name) if db::is_it(own, &name) => {}
            Ok(name) => {
                return Err(format!(
                    "{} chooses its database in another way than DB_DATABASE in .env: with {own} there it still uses {name:?}. It can only share {}'s",
                    plan.main, plan.main
                ));
            }
            Err(e) if migrate => return Err(format!("{e} {without}")),
            Err(e) => notes.push(format!("Kiln couldn't check that it uses {own}: {e}.")),
        }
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

/// What Kiln writes into a new worktree, as `git status` lists it in a project that doesn't
/// ignore it.
const KILNS: &[&str] = &[
    ".env",
    "vendor/",
    "node_modules/",
    "database/database.sqlite",
    "public/storage",
    "public/build/",
];

/// The changes in `status` (`git status --porcelain`) that aren't Kiln's own files.
fn not_kilns(status: &str) -> Vec<&str> {
    status
        .lines()
        .filter(|l| {
            !l.trim().is_empty()
                && !l
                    .strip_prefix("?? ")
                    .is_some_and(|f| KILNS.contains(&f.trim()))
        })
        .map(|l| l.get(3..).unwrap_or(l))
        .collect()
}

/// Takes away what a failed `add` made; what couldn't be, for the user. If something in the
/// folder isn't Kiln's, everything stays.
fn undo(plan: &Plan, made: &Made) -> Vec<String> {
    let tree = &plan.folder;
    if made.tree
        && let Ok(status) = git(tree, &["status", "--porcelain"])
    {
        let theirs = not_kilns(&status);
        if !theirs.is_empty() {
            return vec![format!(
                "It was kept, as files in it have changed since ({}): `kiln git worktree remove {} {}` takes it away once they are committed or gone.",
                theirs[..theirs.len().min(5)].join(", "),
                plan.main,
                plan.branch
            )];
        }
    }
    let mut left = Vec::new();
    let key = db::folder_key(tree);
    if made.linked
        && let Err(e) = unlink(std::slice::from_ref(&plan.host))
    {
        left.push(format!("{} couldn't be unlinked: {e}.", plan.host));
    }
    if made.tree {
        // Forced only here: what is in it was checked above, and is this run's.
        let path = tree.to_string_lossy();
        if let Err(e) = git(&plan.project, &["worktree", "remove", "--force", &path]) {
            left.push(format!("{} couldn't be removed: {e}.", tree.display()));
        } else if !clear_links(tree) {
            left.push(format!("{} couldn't be emptied.", tree.display()));
        }
    }
    if let Some((branch, tip)) = &made.branch
        && branch_tip(&plan.project, branch).as_ref() == Some(tip)
        && let Err(e) = git(&plan.project, &["branch", "-D", "--", branch])
    {
        left.push(format!("The new branch {branch} is still there: {e}."));
    }
    if let Some(own) = &made.database {
        let gone = crate::change_lock().and_then(|_lock| {
            if own.file().is_none() {
                db::drop_on_server(own)?;
            }
            db::forget_tree(&mut crate::web::open_store()?, &key)
        });
        if let Err(e) = gone {
            left.push(format!("The database {own} is still there: {e}."));
        }
    }
    left
}

/// Stops serving `hosts` and forgets their PHP pins and extra names.
fn unlink(hosts: &[String]) -> Result<(), String> {
    let _lock = crate::change_lock()?;
    let mut store = crate::web::open_store()?;
    let mut any = false;
    for host in hosts {
        any |= store.remove_site(host).map_err(|e| e.to_string())?;
        store.unisolate(host).map_err(|e| e.to_string())?;
        crate::domain::forget(&mut store, host)?;
    }
    if any {
        crate::web::apply_site_change(&store)?;
    }
    Ok(())
}

/// Git leaves a folder that holds a junction, such as Laravel's `public/storage`, and says it
/// removed it ([I-124]). Takes the links themselves away, never what they lead to, and the
/// folders that are then empty. Any other file stays, and with it its folders. True once
/// `dir` is gone.
///
/// [I-124]: ../../../docs/issues.md#i-124
fn clear_links(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return !dir.exists();
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            // A junction or a folder's link goes as a folder, a file's as a file.
            let _ = std::fs::remove_dir(&path).or_else(|_| std::fs::remove_file(&path));
        } else if kind.is_dir() {
            clear_links(&path);
        }
    }
    std::fs::remove_dir(dir).is_ok()
}

/// What happens to a worktree's database when it goes.
enum Fate {
    /// Nothing of its own.
    None,
    /// The server keeps it.
    Kept(Database),
    /// To be deleted once the worktree is gone; its snapshot.
    Deleted(Database, PathBuf),
    /// An SQLite file, copied out to where it is now.
    MovedOut { from: PathBuf, to: PathBuf },
    /// Kiln made it, and it isn't on its server any more.
    Gone(Database),
}

/// `kiln git worktree remove <site> <branch> [--delete-database]`: no longer served, then
/// removed by Git, which refuses when it has uncommitted changes (Kiln never forces). A
/// database Kiln made for it stays, unless its deletion is asked for.
pub fn remove(site: &str, branch: &str, delete: bool) -> Result<(), String> {
    let (main, project) = crate::git::site(site)?;
    crate::git::check_branch(&project, branch)?;
    let trees = worktrees(&project)?;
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
    let busy = Busy::take(&dir, &host_for(&main, &slug(branch)))?;
    let cut_off = busy.cut_off;
    let result = take_away(&main, &project, &tree, branch, delete);
    if result.is_ok() || !cut_off {
        let _ = std::fs::remove_file(dir.join(format!("{}.sql", host_for(&main, &slug(branch)))));
        busy.done();
    }
    result
}

fn take_away(
    main: &str,
    project: &Path,
    tree: &Path,
    branch: &str,
    delete: bool,
) -> Result<(), String> {
    let key = db::folder_key(tree);
    // Deleted by hand, it only has to be forgotten.
    let there = tree.is_dir();
    if there && dirty(tree)? {
        let status = git(tree, &["status", "--porcelain"])?;
        let files: Vec<&str> = status.lines().filter_map(|l| l.get(3..)).take(5).collect();
        return Err(format!(
            "{} has uncommitted changes ({}): commit or stash them first; Kiln doesn't remove them",
            tree.display(),
            files.join(", ")
        ));
    }
    let store = crate::web::open_store()?;
    let running: Vec<String> = store
        .services()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|s| s.project.as_deref().is_some_and(|p| same_folder(p, tree)))
        .map(|s| s.name)
        .collect();
    if let Some(first) = running.first() {
        return Err(format!(
            "{} run in it: `kiln service remove {first}` first",
            running.join(", ")
        ));
    }
    let links: Vec<SiteRecord> = store
        .sites()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|s| db::folder_key(&s.root) == key)
        .collect();
    let hosts: Vec<String> = links.iter().map(|s| s.host.clone()).collect();
    let pins = store.isolations().map_err(|e| e.to_string())?;
    let owned = db::made_for(&store, tree);
    drop(store);

    let fate = decide(tree, there, owned, delete)?;
    unlink(&hosts)?;
    if let Err(e) = git(project, &["worktree", "remove", &tree.to_string_lossy()]) {
        // Served again as it was, and a copy made of what is still there isn't needed.
        relink(&links, &pins)?;
        if let Fate::MovedOut { from, to } = &fate
            && from.is_file()
        {
            let _ = std::fs::remove_file(to);
        }
        return Err(format!("{e}. The worktree is still served."));
    }
    if there && !clear_links(tree) {
        say!(
            "Note: {} isn't empty yet: a program may still use something in it. Delete it when nothing does.",
            tree.display()
        );
    }
    // Its folder may be in a parked one, which served it under its own name too.
    if there && !hosts.is_empty() {
        let _lock = crate::change_lock()?;
        let store = crate::web::open_store()?;
        let parked = store.parked().map_err(|e| e.to_string())?;
        if parked.iter().any(|p| tree.parent() == Some(p)) {
            crate::web::apply_site_change(&store)?;
        }
    }
    say!(
        "Removed the worktree in {}; the branch {branch} stays.",
        tree.display()
    );
    let said = settle(&fate);
    {
        let _lock = crate::change_lock()?;
        db::forget_tree(&mut crate::web::open_store()?, &key)?;
    }
    crate::out::data(json!({
        "path": tree,
        "branch": branch,
        "site": main,
        "database": match &fate {
            Fate::None => serde_json::Value::Null,
            Fate::Kept(d) => json!({"state": "kept", "on": d.on, "name": d.name}),
            Fate::MovedOut { to, .. } => json!({"state": "kept", "on": db::SQLITE, "name": to}),
            Fate::Gone(d) => json!({"state": "gone", "on": d.on, "name": d.name}),
            Fate::Deleted(d, snapshot) => json!({
                "state": if said.is_ok() { "deleted" } else { "kept" },
                "on": d.on, "name": d.name, "snapshot": snapshot,
            }),
        },
    }));
    said
}

/// Works out what happens to the worktree's database, and keeps a snapshot or a copy, before
/// anything is taken away. Only one Kiln made for this worktree is ever deleted.
fn decide(tree: &Path, there: bool, owned: Option<Database>, delete: bool) -> Result<Fate, String> {
    if delete && owned.is_none() {
        return Err(
            "Kiln made no database for this worktree, so it won't delete one: leave out --delete-database".into(),
        );
    }
    // An SQLite file in the folder would go with it, whoever made it.
    let made = owned.as_ref().and_then(Database::file);
    if there && let Some(file) = sqlite_in(tree, made)? {
        let kilns = made.is_some_and(|f| db::folder_key(f) == db::folder_key(&file));
        if kilns && (delete || asked(&file.display().to_string())) {
            let snapshot = snapshot_sqlite(tree, &file)?;
            return Ok(Fate::Deleted(Database::sqlite(&file), snapshot));
        }
        let to = beside(tree);
        db::copy_sqlite(&file, &to).map_err(|e| {
            format!("{e}; the worktree wasn't removed, as its database would go with it")
        })?;
        return Ok(Fate::MovedOut { from: file, to });
    }
    // One of its own in the folder that holds nothing has nothing to keep.
    let Some(own) = owned.filter(|d| d.file().is_none()) else {
        return Ok(Fate::None);
    };
    let others = db::others_using(&own, tree)?;
    if !others.is_empty() {
        if delete {
            return Err(format!(
                "{own} is used by {} too, so Kiln won't delete it: leave out --delete-database",
                others.join(", ")
            ));
        }
        return Ok(Fate::Kept(own));
    }
    if !(delete || asked(&own.to_string())) {
        return Ok(Fate::Kept(own));
    }
    if !db::is_there(&own)? {
        return Ok(Fate::Gone(own));
    }
    let snapshot = crate::snapshot::before_replacing(&own.on, &own.name).map_err(|e| {
        format!(
            "couldn't keep a snapshot of {} first, so nothing was removed: {e}",
            own.name
        )
    })?;
    Ok(Fate::Deleted(own, snapshot))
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
        Fate::MovedOut { to, .. } => say!("Its database is kept as {}.", to.display()),
        Fate::Deleted(own, snapshot) => {
            if own.file().is_none() {
                let _lock = crate::change_lock()?;
                db::drop_on_server(own)
                    .map_err(|e| format!("the worktree is gone, but its database isn't: {e}"))?;
            }
            say!(
                "Deleted its database {own}; a snapshot is kept: {}.",
                snapshot.display()
            );
        }
    }
    Ok(())
}

fn relink(
    links: &[SiteRecord],
    pins: &std::collections::BTreeMap<String, String>,
) -> Result<(), String> {
    let _lock = crate::change_lock()?;
    let mut store = crate::web::open_store()?;
    for link in links {
        store.put_site(link).map_err(|e| e.to_string())?;
        if let Some(pin) = pins.get(&link.host) {
            store.isolate(&link.host, pin).map_err(|e| e.to_string())?;
        }
    }
    crate::web::apply_site_change(&store)
}

/// The SQLite database inside `tree` that would go with it: the one its `.env` uses, or the
/// one Kiln `made` there, whatever the `.env` says by now. Only one that holds anything.
fn sqlite_in(tree: &Path, made: Option<&Path>) -> Result<Option<PathBuf>, String> {
    let used = std::fs::read_to_string(tree.join(".env"))
        .ok()
        .and_then(|env| crate::init::sqlite_file(tree, &env));
    let key = db::folder_key(tree);
    let mut found: Vec<PathBuf> = used
        .into_iter()
        .chain(made.map(Path::to_path_buf))
        .filter(|f| std::fs::metadata(f).is_ok_and(|m| m.is_file() && m.len() > 0))
        .filter(|f| Path::new(&db::folder_key(f)).starts_with(&key))
        .collect();
    found.dedup_by_key(|f| db::folder_key(f));
    match found.as_slice() {
        [one, two] => Err(format!(
            "it holds two SQLite databases, {} and {}, which would go with it: move the one you want to keep, or delete the other",
            one.display(),
            two.display()
        )),
        _ => Ok(found.pop()),
    }
}

/// Where a worktree's SQLite database is kept: beside its folder, under its name.
fn beside(tree: &Path) -> PathBuf {
    let name = tree
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let first = tree.with_file_name(format!("{name}.sqlite"));
    if !first.exists() {
        return first;
    }
    let stamp = crate::snapshot::stamp_of(time::OffsetDateTime::now_utc());
    tree.with_file_name(format!("{name}-{stamp}.sqlite"))
}

fn snapshot_sqlite(tree: &Path, file: &Path) -> Result<PathBuf, String> {
    let dir = snapshots_folder().ok_or("cannot determine Kiln's data folder")?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let name = tree
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stamp = crate::snapshot::stamp_of(time::OffsetDateTime::now_utc());
    let to = dir.join(format!("{name}--{stamp}.sqlite"));
    db::copy_sqlite(file, &to)
        .map_err(|e| format!("couldn't keep a snapshot first, so nothing was removed: {e}"))?;
    Ok(to)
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
    fn only_files_kiln_wrote_let_a_failed_worktree_be_taken_away() {
        assert_eq!(
            not_kilns("?? .env\n?? vendor/\n?? node_modules/\n"),
            [""; 0]
        );
        assert_eq!(
            not_kilns("?? .env\n M app/User.php\n?? notes.txt\n"),
            ["app/User.php", "notes.txt"]
        );
        // A tracked .env changed since isn't Kiln's to throw away.
        assert_eq!(not_kilns(" M .env\n"), [".env"]);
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
        assert!(clear_links(&tree));
        assert!(!tree.exists());
        assert!(outside.join("data.txt").is_file());
        // A file that is still there stays, with its folder.
        std::fs::create_dir_all(tree.join("a")).unwrap();
        std::fs::write(tree.join("a").join("b.txt"), "x").unwrap();
        assert!(!clear_links(&tree));
        assert!(tree.join("a").join("b.txt").is_file());
    }

    #[test]
    fn one_kiln_at_a_time_works_on_a_worktree() {
        let dir = tempfile::tempdir().unwrap();
        let first = Busy::take(dir.path(), "x.shop.test").unwrap();
        assert!(!first.cut_off);
        assert!(Busy::take(dir.path(), "x.shop.test").is_err());
        Busy::take(dir.path(), "y.shop.test").unwrap().done();
        // Its kiln was killed: the lock goes with it, the file stays and says so.
        drop(first);
        let next = Busy::take(dir.path(), "x.shop.test").unwrap();
        assert!(next.cut_off);
        next.done();
        assert!(!Busy::take(dir.path(), "x.shop.test").unwrap().cut_off);
    }

    #[test]
    fn a_kept_sqlite_file_goes_beside_the_folder_and_over_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let tree = dir.path().join("shop-x");
        assert_eq!(beside(&tree), dir.path().join("shop-x.sqlite"));
        std::fs::write(dir.path().join("shop-x.sqlite"), "").unwrap();
        assert_ne!(beside(&tree), dir.path().join("shop-x.sqlite"));
    }
}
