//! `kiln run <site> <command> [args...]` ([ADR 0084]): a site's own commands (`artisan`,
//! Kiln's Composer, a tool in `vendor/bin`) with the site's PHP, in its folder. Never another
//! program. On a terminal the command has the console; with `--json` each line is a `note`.
//! What it starts is in a kill-on-close job, so stopping `kiln` stops all of it.
//!
//! [ADR 0084]: ../../../docs/adr/0084-site-commands.md

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

use kiln_state::PhpRecord;

use crate::app_databases::{Connection, State};

/// What `kiln run` runs.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Program {
    Artisan,
    Composer,
    /// A tool in `vendor/bin`, by its file name.
    Tool(String),
}

/// A tool's name as Kiln takes it: letters, digits, `.`, `_`, `-`, nothing that leaves the
/// folder.
fn tool_name(name: &str) -> Option<&str> {
    let ok = !name.is_empty()
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    ok.then_some(name)
}

/// Whether `path` is a PHP script (`<?php`, or a shebang naming php): what Kiln runs with
/// PHP. A shell script (`sail`) or a `.bat` proxy isn't.
fn is_php_script(path: &Path) -> bool {
    let mut head = [0u8; 128];
    let read = std::fs::File::open(path)
        .and_then(|mut f| f.read(&mut head))
        .unwrap_or(0);
    let head = String::from_utf8_lossy(&head[..read]);
    let first = head.lines().next().unwrap_or_default();
    head.starts_with("<?php") || (first.starts_with("#!") && first.contains("php"))
}

/// The program the first word names, if the project has it.
fn program(word: &str, folder: &Path) -> Result<Program, String> {
    match word {
        "artisan" if folder.join("artisan").is_file() => return Ok(Program::Artisan),
        "artisan" => return Err(format!("{} has no artisan", folder.display())),
        "composer" => return Ok(Program::Composer),
        _ => {}
    }
    let name = word
        .strip_prefix("vendor/bin/")
        .or_else(|| word.strip_prefix(r"vendor\bin\"))
        .unwrap_or(word);
    let tool =
        tool_name(name).filter(|n| is_php_script(&folder.join("vendor").join("bin").join(n)));
    tool.map(|n| Program::Tool(n.to_owned())).ok_or_else(|| {
        format!(
            "`{word}` isn't artisan, composer or a tool in {}'s vendor/bin",
            folder.display()
        )
    })
}

/// Whether an artisan command changes the database's shape or contents (ADR 0086): migrations
/// (not `migrate:status`), `db:wipe`, `db:seed`.
fn changes_database(args: &[String]) -> bool {
    args.first().is_some_and(|c| {
        (c == "migrate" || c.starts_with("migrate:")) && c != "migrate:status"
            || c == "db:wipe"
            || c == "db:seed"
    })
}

/// Whether a test run asks for coverage: `--coverage`, `--coverage-html out`… (ADR 0088 §3).
fn wants_coverage(args: &[String]) -> bool {
    args.iter().any(|a| a.starts_with("--coverage"))
}

/// Whether the arguments already say `--no-interaction`.
fn quiet_already(args: &[String]) -> bool {
    args.iter().any(|a| a == "-n" || a == "--no-interaction")
}

/// The command to run.
fn command(
    program: &Program,
    args: &[String],
    folder: &Path,
    php: &PhpRecord,
    json: bool,
) -> Result<Command, String> {
    let mut args: Vec<String> = args.to_vec();
    if json && matches!(program, Program::Artisan | Program::Composer) && !quiet_already(&args) {
        args.push("--no-interaction".into());
    }
    let mut command = match program {
        Program::Composer => crate::new::composer_command(
            args.into_iter().map(OsString::from).collect(),
            folder,
            php,
        )?,
        Program::Artisan | Program::Tool(_) => {
            let script: PathBuf = match program {
                Program::Tool(name) => ["vendor", "bin", name].iter().collect(),
                _ => PathBuf::from("artisan"),
            };
            let mut command = Command::new(php.dir.join(kiln_php::PHP_EXE));
            // Coverage needs Xdebug in this PHP, for this run only (ADR 0088 §3).
            if cfg!(windows) && wants_coverage(&args) {
                let dll = crate::xdebug::ensure_dll(php)?;
                command.args(kiln_php::xdebug::coverage_args(&dll));
            }
            command
                .arg(script)
                .args(args)
                .current_dir(folder)
                .env("PATH", crate::new::path_with(&php.dir)?);
            command
        }
    };
    command.current_dir(folder);
    Ok(command)
}

/// Runs it: on a terminal with the console; with `--json`, each line a note, standard input
/// empty. In a kill-on-close job on Windows.
fn run_tree(mut command: Command) -> Result<ExitStatus, String> {
    let json = crate::out::json();
    if json {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
    } else {
        #[cfg(windows)]
        {
            // Ctrl+C reaches the command (same console); Kiln waits for it to stop.
            let _ = kiln_sys::win::survive_ctrl_c();
        }
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("cannot start it: {e}"))?;
    #[cfg(windows)]
    let _tree = kiln_sys::win::KillOnCloseJob::new()
        .and_then(|job| job.assign(&child).map(|()| job))
        .ok();
    if json {
        let stderr = child.stderr.take().map(|err| {
            std::thread::spawn(move || crate::out::each_line(err, &mut crate::out::note))
        });
        if let Some(out) = child.stdout.take() {
            crate::out::each_line(out, &mut crate::out::note);
        }
        if let Some(thread) = stderr {
            let _ = thread.join();
        }
    }
    child.wait().map_err(|e| e.to_string())
}

/// The site's folder and PHP.
fn site(site: &str) -> Result<(String, PathBuf, PhpRecord), String> {
    let store = crate::web::open_store()?;
    let tld = kiln_runtime::tld(&store).map_err(|e| e.to_string())?;
    let host = crate::web::host_name_under(site, &tld)?;
    let found = crate::web::resolved(&store)?
        .sites
        .into_iter()
        .find(|s| s.host == host)
        .ok_or_else(|| format!("Kiln doesn't serve {host}"))?;
    let php = kiln_runtime::php_for_dir(&store, &found.project)
        .map_err(|e| e.to_string())?
        .php
        .php
        .ok_or_else(|| format!("Kiln has no PHP for {host}: `kiln php install` first"))?;
    Ok((host.to_string(), found.project, php))
}

/// `kiln run <site> <command> [args...]`.
pub fn run(name: &str, words: &[String]) -> Result<(), String> {
    let Some((first, args)) = words.split_first() else {
        return Err(
            "say what to run: artisan, composer or a vendor/bin tool (`kiln run <site> --list`)"
                .into(),
        );
    };
    let (host, folder, php) = site(name)?;
    let program = program(first, &folder)?;
    let shown = std::iter::once(first.as_str())
        .chain(args.iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join(" ");
    crate::out::step(&format!("{shown} in {host} (PHP {})", php.version));
    if program == Program::Artisan && changes_database(args) {
        crate::snapshot::before(&folder, crate::snapshot::Reason::BeforeMigrate);
    }
    let hot_file = kiln_services::hot::file(&folder);
    let written = |file: &Path| std::fs::metadata(file).and_then(|m| m.modified()).ok();
    let before = written(&hot_file);
    let status = run_tree(command(&program, args, &folder, &php, crate::out::json())?)?;
    // A script that ran Vite (`composer dev`) and ended with it: the site would keep asking the
    // gone dev server for its styles (I-110). One that was there before isn't this command's.
    if written(&hot_file) != before
        && let Some(url) =
            kiln_services::hot::remove_if_dead(&folder, std::time::Duration::from_secs(2))
    {
        say!(
            "Vite ended with it, so public/hot (naming {url}) was removed: {host} uses its built files again."
        );
    }
    let exit = status.code();
    if crate::out::json() {
        crate::out::data(serde_json::json!({ "host": host, "command": shown, "exit": exit }));
    }
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "`{shown}` exited with code {}",
            exit.map_or_else(|| "?".to_owned(), |c| c.to_string())
        ))
    }
}

/// The first `phpunit.xml` or `phpunit.xml.dist`, without its comments.
fn phpunit_xml(folder: &Path) -> Option<String> {
    let text = ["phpunit.xml", "phpunit.xml.dist"]
        .iter()
        .find_map(|f| std::fs::read_to_string(folder.join(f)).ok())?;
    let mut live = String::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.find("<!--") {
        live.push_str(&rest[..at]);
        rest = rest[at..]
            .find("-->")
            .map_or("", |end| &rest[at + end + 3..]);
    }
    live.push_str(rest);
    Some(live)
}

/// An attribute of an XML tag, by either quote.
fn attribute(tag: &str, name: &str) -> Option<String> {
    ['"', '\''].iter().find_map(|q| {
        let start = tag.find(&format!(" {name}={q}"))? + name.len() + 3;
        let value = &tag[start..];
        let value = &value[..value.find(*q)?];
        Some(
            value
                .replace("&quot;", "\"")
                .replace("&apos;", "'")
                .replace("&lt;", "<")
                .replace("&gt;", ">")
                .replace("&amp;", "&"),
        )
    })
}

/// What `phpunit.xml` puts into a test run's environment. `PHPUnit` leaves what is there already,
/// unless told to `force`; `there` says what is.
fn phpunit_env(xml: &str, there: impl Fn(&str) -> bool) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for tag in ["<env", "<server"] {
        for part in xml.split(tag).skip(1) {
            let part = part.replace(['\r', '\n', '\t'], " ");
            let tag = &part[..part.find('>').unwrap_or(part.len())];
            let (Some(name), Some(value)) = (attribute(tag, "name"), attribute(tag, "value"))
            else {
                continue;
            };
            if attribute(tag, "force").as_deref() == Some("true") || !there(&name) {
                found.push((name, value));
            }
        }
    }
    found
}

/// The keys a project's settings name its database by.
const DATABASE_KEYS: &[&str] = &["DB_DATABASE", "DB_NAME", "DB_URL", "DATABASE_URL"];

/// The database the tests of a project that isn't Laravel's would run on, by what its files say.
/// Nobody can ask such an app: only a `phpunit.xml` that names one, by a key the project's own
/// settings have too, says that its code goes by it.
fn plain_test_database(
    host: &str,
    folder: &Path,
    env: &[(String, String)],
    sites: &[(String, PathBuf)],
) -> Result<String, String> {
    let settings: String = [".env", ".env.local", ".env.example", ".env.test"]
        .iter()
        .filter_map(|f| std::fs::read_to_string(folder.join(f)).ok())
        .map(|text| text + "\n")
        .collect();
    let has = |key: &str| kiln_platform::env_file::value_of(&settings, key).is_some();
    let Some((key, value)) = env
        .iter()
        .find(|(k, v)| DATABASE_KEYS.contains(&k.as_str()) && !v.is_empty() && has(k))
    else {
        return Err(format!(
            "Kiln can't tell which database {host}'s tests would use, as it isn't a Laravel app it could ask. {ANOTHER_DATABASE}"
        ));
    };
    if value.contains(MEMORY) {
        return Ok("an SQLite database in memory".to_owned());
    }
    // The name in `mysql://user@host/name?options`, or a plain one as it is.
    let path = value.split('?').next().unwrap_or_default();
    let named = path.rsplit('/').next().unwrap_or_default();
    // Of the server nothing is known here: the same name on another one counts as well.
    let users: Vec<String> = sites
        .iter()
        .filter(|(_, project)| {
            crate::worktree_db::named_in(project)
                .iter()
                .any(|n| match &n.name {
                    Some(n) => n
                        .rsplit(['/', '\\'])
                        .next()
                        .is_some_and(|n| n.eq_ignore_ascii_case(named)),
                    // One nobody can tell may be this one.
                    None => true,
                })
        })
        .map(|(host, _)| host.clone())
        .collect();
    if named.is_empty() || named.contains(['$', '%']) {
        return Err(format!(
            "Kiln can't tell which database {host}'s tests would use by phpunit.xml's {key}. {ANOTHER_DATABASE}"
        ));
    }
    if !users.is_empty() {
        return Err(on_a_sites(host, named, &users));
    }
    Ok(format!("the one phpunit.xml's {key} names"))
}

/// The database a Laravel site's tests would run on, in words; refused when any connection of the
/// app leads, in a test run, to a database a site uses. Tests and migrations can name another
/// connection than the default one. Only a worktree's own, that Kiln made for it, may be used.
///
/// `served` is where the app's connections lead as the site, `runs` where in a test run, in each
/// way that may start.
fn laravel_test_database(
    host: &str,
    served: &[Connection],
    runs: &[Vec<Connection>],
    made: Option<&crate::worktree_db::Database>,
    sites: &[(String, PathBuf)],
) -> Result<String, String> {
    let own = made.and_then(|made| {
        served
            .iter()
            .find(|c| c.default && crate::app_databases::is_own(made, c))
    });
    for c in runs.iter().flatten() {
        if c.state == State::None {
            continue;
        }
        if c.state == State::Unsure || c.database.is_empty() {
            return Err(format!(
                "Kiln can't tell where {host}'s tests could reach through {c}. {ANOTHER_DATABASE}"
            ));
        }
        let is_own = own.is_some_and(|own| c.same_as(own));
        let mut users: Vec<String> = sites
            .iter()
            .filter(|(site, _)| !(is_own && site == host))
            .filter(|(_, project)| crate::worktree_db::names(project, c))
            .map(|(site, _)| site.clone())
            .collect();
        // One its own code or config names isn't in its files.
        let mut as_site = served.iter().filter(|s| s.state != State::None);
        if !is_own && as_site.any(|s| c.same_as(s)) && !users.iter().any(|u| u == host) {
            users.push(host.to_owned());
        }
        if !users.is_empty() {
            return Err(on_a_sites(host, &c.to_string(), &users));
        }
    }
    let default = runs
        .first()
        .and_then(|run| run.iter().find(|c| c.default))
        .ok_or_else(|| format!("Kiln can't tell which database {host}'s tests would use"))?;
    Ok(if default.database == MEMORY {
        "an SQLite database in memory".to_owned()
    } else if own.is_some_and(|own| default.same_as(own)) {
        format!("{}, this worktree's own", default.database)
    } else {
        default.to_string()
    })
}

/// The database a site's tests would run on, in words; refused when a site uses it, or when
/// nobody can tell.
fn test_database(
    host: &str,
    folder: &Path,
    php: &PhpRecord,
    sites: &[(String, PathBuf)],
    made: Option<&crate::worktree_db::Database>,
) -> Result<String, String> {
    let xml = phpunit_xml(folder);
    let env = phpunit_env(xml.as_deref().unwrap_or_default(), |k| {
        std::env::var_os(k).is_some()
    });
    let laravel =
        folder.join("artisan").is_file() && folder.join("vendor").join("autoload.php").is_file();
    if !laravel {
        return plain_test_database(host, folder, &env, sites);
    }
    let ask = |env: &[(String, String)]| {
        crate::app_databases::of(folder, php, env)
            .map_err(|e| format!("Kiln can't tell which databases {host}'s tests would use: {e}"))
    };
    // As the run starts. Without APP_ENV in phpunit.xml that is as the site itself, and a
    // `.env.testing` counts for nothing; but a runner may set it all the same.
    let testing = (!env.iter().any(|(k, _)| k == "APP_ENV")).then(|| {
        let mut testing = env.clone();
        testing.push(("APP_ENV".to_owned(), "testing".to_owned()));
        testing
    });
    // At once: each starts the app, and waits two seconds for a port nothing listens on.
    let (served, runs) = std::thread::scope(|s| {
        let served = s.spawn(|| ask(&[]));
        let testing = testing.as_ref().map(|env| s.spawn(|| ask(env)));
        let mut runs = vec![ask(&env)];
        let done = |t: std::thread::ScopedJoinHandle<'_, Result<_, String>>| {
            t.join()
                .unwrap_or_else(|_| Err("Kiln stopped asking".into()))
        };
        runs.extend(testing.map(done));
        (done(served), runs)
    });
    let runs = runs.into_iter().collect::<Result<Vec<_>, _>>()?;
    laravel_test_database(host, &served?, &runs, made, sites)
}

const MEMORY: &str = ":memory:";

const ANOTHER_DATABASE: &str = "Name a test database in phpunit.xml (DB_CONNECTION sqlite with DB_DATABASE :memory:, or another name), or run them in a worktree with its own: `kiln git worktree add … --db empty`";

fn on_a_sites(host: &str, named: &str, users: &[String]) -> String {
    format!(
        "{host}'s tests could change {named}, the database of {}. {ANOTHER_DATABASE}",
        users.join(", ")
    )
}

/// `kiln test <site> [--filter <name>]` ([ADR 0100]): its Pest or `PHPUnit` tests, only on a
/// database no site uses.
///
/// [ADR 0100]: ../../../docs/adr/0100-what-assistants-may-do.md
pub fn test(name: &str, filter: Option<&str>) -> Result<(), String> {
    let (host, folder, php) = site(name)?;
    let runner = suggestions(&found(&folder))
        .into_iter()
        .find(|s| s.label == TESTS)
        .ok_or_else(|| {
            format!("{host} has neither Pest nor PHPUnit in vendor/bin: `composer install` first?")
        })?;
    let store = crate::web::open_store()?;
    let sites: Vec<(String, PathBuf)> = crate::web::resolved(&store)?
        .sites
        .into_iter()
        .filter(|s| s.alias_of.is_none())
        .map(|s| (s.host.to_string(), s.project))
        .collect();
    let made = crate::worktree_db::record_for(&store, &folder).map(|r| r.database);
    drop(store);
    let database = test_database(&host, &folder, &php, &sites, made.as_ref())?;
    say!("Its tests use {database}.");
    let mut words: Vec<String> = runner.args.iter().map(|a| (*a).to_owned()).collect();
    words.extend(filter.map(|f| format!("--filter={f}")));
    run(name, &words)
}

/// What a site can run, for `--list` and the app's buttons.
#[derive(Debug, Default, PartialEq, Eq)]
struct Found {
    artisan: bool,
    scripts: Vec<String>,
    tools: Vec<String>,
    /// `phpunit.xml` sets no test database, so a test run with `RefreshDatabase` uses (and
    /// empties) the one `.env` names.
    tests_use_env_database: bool,
}

/// Whether `phpunit.xml` (or `.dist`) sets `DB_CONNECTION` or `DB_DATABASE` outside a comment.
fn tests_use_env_database(folder: &Path) -> bool {
    phpunit_xml(folder).is_some_and(|live| {
        !live.contains("name=\"DB_CONNECTION\"") && !live.contains("name=\"DB_DATABASE\"")
    })
}

fn found(folder: &Path) -> Found {
    let scripts = std::fs::read_to_string(folder.join("composer.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|c| c["scripts"].as_object().cloned())
        .map(|s| {
            s.keys()
                // Composer's own hooks (post-autoload-dump, pre-install-cmd) aren't to run.
                .filter(|k| !k.starts_with("pre-") && !k.starts_with("post-"))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let mut tools: Vec<String> = std::fs::read_dir(folder.join("vendor").join("bin"))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| {
            tool_name(n).is_some() && is_php_script(&folder.join("vendor").join("bin").join(n))
        })
        .collect();
    tools.sort();
    Found {
        artisan: folder.join("artisan").is_file(),
        scripts,
        tools,
        tests_use_env_database: tests_use_env_database(folder),
    }
}

/// One of the app's buttons; `warn` is said, and agreed to, before it runs.
#[derive(Debug, PartialEq, Eq)]
struct Suggestion {
    label: &'static str,
    args: Vec<&'static str>,
    warn: Option<&'static str>,
}

/// The label of the button that runs the tests.
const TESTS: &str = "Run the tests";
const TESTS_WARNING: &str = "phpunit.xml sets no test database, so tests that refresh the database run on the one .env names, and may empty it.";

/// The app's buttons: tests, style, analysis, then a few artisan reads.
fn suggestions(f: &Found) -> Vec<Suggestion> {
    let has = |t: &str| f.tools.iter().any(|x| x == t);
    let mut out: Vec<(&'static str, Vec<&'static str>)> = Vec::new();
    if f.artisan && (has("pest") || has("phpunit")) {
        out.push((TESTS, vec!["artisan", "test"]));
    } else if has("pest") {
        out.push((TESTS, vec!["pest"]));
    } else if has("phpunit") {
        out.push((TESTS, vec!["phpunit"]));
    }
    if has("pint") {
        out.push(("Check the code style (Pint)", vec!["pint", "--test"]));
    }
    if has("phpstan") {
        out.push((
            "Analyse with PHPStan",
            vec!["phpstan", "analyse", "--no-progress"],
        ));
    }
    if f.artisan {
        out.push(("Migrations", vec!["artisan", "migrate:status"]));
        out.push(("Routes", vec!["artisan", "route:list"]));
        out.push(("About the app", vec!["artisan", "about"]));
    }
    out.into_iter()
        .map(|(label, args)| Suggestion {
            warn: (label == TESTS && f.tests_use_env_database).then_some(TESTS_WARNING),
            label,
            args,
        })
        .collect()
}

/// `kiln run <site> --list`.
pub fn list(name: &str) -> Result<(), String> {
    let (host, folder, _) = site(name)?;
    let f = found(&folder);
    let suggested = suggestions(&f);
    if crate::out::json() {
        crate::out::data(serde_json::json!({
            "host": host,
            "artisan": f.artisan,
            "scripts": f.scripts,
            "tools": f.tools,
            "suggested": suggested.iter().map(|s| serde_json::json!({"label": s.label, "args": s.args, "warn": s.warn})).collect::<Vec<_>>(),
        }));
        return Ok(());
    }
    say!("{host}: artisan {}", if f.artisan { "yes" } else { "no" });
    if !f.scripts.is_empty() {
        say!(
            "Composer scripts (`composer <name>`): {}",
            f.scripts.join(", ")
        );
    }
    if !f.tools.is_empty() {
        say!("vendor/bin: {}", f.tools.join(", "));
    }
    for s in &suggested {
        say!("  {}: kiln run {host} {}", s.label, s.args.join(" "));
        if let Some(warn) = s.warn {
            say!("    ({warn})");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHP_TOOL: &str = "#!/usr/bin/env php\n<?php\n// a Composer proxy\n";

    fn project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("vendor").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        for f in ["pest", "pint", "phpstan"] {
            std::fs::write(bin.join(f), PHP_TOOL).unwrap();
        }
        std::fs::write(
            bin.join("pest.bat"),
            "@ECHO OFF\r\nphp \"%~dp0pest\" %*\r\n",
        )
        .unwrap();
        std::fs::write(bin.join("sail"), "#!/usr/bin/env bash\necho sail\n").unwrap();
        std::fs::write(dir.path().join("artisan"), "#!/usr/bin/env php\n<?php\n").unwrap();
        std::fs::write(
            dir.path().join("composer.json"),
            r#"{"scripts":{"test":"pest","dev":"x","post-autoload-dump":"y","pre-install-cmd":"z"}}"#,
        )
        .unwrap();
        dir
    }

    #[test]
    fn only_artisan_composer_and_vendor_bin_php_tools_run() {
        let dir = project();
        let p = dir.path();
        assert_eq!(program("artisan", p), Ok(Program::Artisan));
        assert_eq!(program("composer", p), Ok(Program::Composer));
        assert_eq!(program("pest", p), Ok(Program::Tool("pest".into())));
        assert_eq!(
            program("vendor/bin/pint", p),
            Ok(Program::Tool("pint".into()))
        );
        assert_eq!(
            program(r"vendor\bin\pint", p),
            Ok(Program::Tool("pint".into()))
        );
        for refused in [
            "php",
            "phpunit",
            "cmd",
            "sail",
            "pest.bat",
            "../../evil",
            "vendor/bin/../x",
            r"C:\x.exe",
            ".hidden",
            "",
        ] {
            assert!(program(refused, p).is_err(), "{refused}");
        }
        let bare = tempfile::tempdir().unwrap();
        assert!(
            program("artisan", bare.path())
                .unwrap_err()
                .contains("has no artisan")
        );
    }

    #[test]
    fn the_app_gets_scripts_php_tools_and_suggestions() {
        let dir = project();
        let f = found(dir.path());
        assert!(f.artisan);
        assert_eq!(f.scripts, ["dev", "test"]);
        assert_eq!(f.tools, ["pest", "phpstan", "pint"]);
        let all = suggestions(&f);
        let args: Vec<&Vec<&str>> = all.iter().map(|s| &s.args).collect();
        assert_eq!(*args[0], ["artisan", "test"]);
        assert_eq!(*args[1], ["pint", "--test"]);
        assert_eq!(*args[2], ["phpstan", "analyse", "--no-progress"]);
        assert!(args.contains(&&vec!["artisan", "migrate:status"]));
        // No phpunit.xml: nothing to say before the tests.
        assert_eq!(all[0].warn, None);
    }

    #[test]
    fn tests_on_the_envs_database_are_warned_about() {
        let dir = project();
        let xml = dir.path().join("phpunit.xml");
        std::fs::write(&xml, "<php>\n<env name=\"APP_ENV\" value=\"testing\"/>\n<!-- <env name=\"DB_CONNECTION\" value=\"sqlite\"/> -->\n</php>").unwrap();
        assert_eq!(suggestions(&found(dir.path()))[0].warn, Some(TESTS_WARNING));
        std::fs::write(&xml, "<php>\n<env name=\"DB_CONNECTION\" value=\"sqlite\"/>\n<env name=\"DB_DATABASE\" value=\":memory:\"/>\n</php>").unwrap();
        assert_eq!(suggestions(&found(dir.path()))[0].warn, None);
    }

    #[test]
    fn a_test_runs_environment_is_read_from_phpunit_xml_as_phpunit_does() {
        let xml = r#"<php>
            <ini name="memory_limit" value="1G"/>
            <env name="DB_CONNECTION" value="sqlite"/>
            <env
                name='DB_DATABASE'
                value='a&amp;b' />
            <env name="THERE" value="x"/>
            <env name="FORCED" value="y" force="true"/>
            <server name="APP_ENV" value="testing"/>
        </php>"#;
        let env = phpunit_env(xml, |k| k == "THERE" || k == "FORCED");
        let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (&**k, &**v)).collect();
        assert_eq!(
            env,
            [
                ("DB_CONNECTION", "sqlite"),
                ("DB_DATABASE", "a&b"),
                ("FORCED", "y"),
                ("APP_ENV", "testing")
            ]
        );
    }

    fn connection(name: &str, driver: &str, database: &str, state: State) -> Connection {
        Connection {
            name: name.into(),
            default: name == "main",
            driver: driver.into(),
            host: "127.0.0.1".into(),
            port: 3307,
            database: database.into(),
            state,
        }
    }

    #[test]
    fn a_laravel_apps_tests_reach_no_sites_database_through_any_connection() {
        let (shop, blog) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let env = |dir: &tempfile::TempDir, text: &str| {
            std::fs::write(dir.path().join(".env"), text).unwrap();
        };
        env(&shop, "DB_PORT=3307\nDB_DATABASE=shop\n");
        env(&blog, "DB_URL=mysql://root@localhost:3307/blog\n");
        let sites = [("shop.test", &shop), ("blog.test", &blog)]
            .map(|(h, d)| (h.to_owned(), d.path().to_path_buf()));
        let there = |name: &str, database: &str| connection(name, "mysql", database, State::There);
        let served = [there("main", "shop"), there("crm", "crm")];
        let memory = connection("main", "sqlite", MEMORY, State::None);
        let judge = |runs: Vec<Connection>, made: Option<&str>, served: &[Connection]| {
            let made = made.map(|name| crate::worktree_db::Database {
                on: "mysql-9.7".into(),
                name: name.into(),
            });
            laravel_test_database("shop.test", served, &[runs], made.as_ref(), &sites)
        };
        assert!(
            judge(vec![memory.clone()], None, &served)
                .unwrap()
                .contains("memory")
        );
        assert!(judge(vec![there("main", "shop_test")], None, &served).is_ok());
        for (runs, whose) in [
            (vec![there("main", "Shop")], "shop.test"),
            // Another site's, named there by a URL.
            (vec![there("main", "blog")], "blog.test"),
            // The default one is safe, a second one isn't.
            (vec![memory.clone(), there("crm", "crm")], "shop.test"),
        ] {
            let said = judge(runs, None, &served).unwrap_err();
            assert!(said.contains(whose), "{said}");
        }
        let unsure = connection("events", "mongodb", "events", State::Unsure);
        assert!(
            judge(vec![memory, unsure], None, &served)
                .unwrap_err()
                .contains("can't tell")
        );

        // A worktree's own, until another site uses it too.
        env(&shop, "DB_PORT=3307\nDB_DATABASE=shop_x\n");
        let served = [there("main", "shop_x")];
        let own = || judge(vec![there("main", "shop_x")], Some("shop_x"), &served);
        assert!(own().unwrap().contains("this worktree's own"));
        assert!(judge(vec![there("main", "shop_x")], None, &served).is_err());
        env(&blog, "DB_PORT=3307\nDB_DATABASE=shop_x\n");
        assert!(own().unwrap_err().contains("blog.test"));
    }

    #[test]
    fn a_plain_projects_tests_run_only_when_its_files_say_where() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        let (xml, env) = (p.join("phpunit.xml.dist"), p.join(".env"));
        let php = PhpRecord {
            version: "8.5.1".into(),
            dir: p.to_path_buf(),
            archive: String::new(),
            sha256: String::new(),
        };
        let blog = tempfile::tempdir().unwrap();
        std::fs::write(blog.path().join(".env"), "DATABASE_URL=mysql://a@b/blog\n").unwrap();
        let sites = [("blog.test", blog.path()), ("x.test", p)]
            .map(|(h, d)| (h.to_owned(), d.to_path_buf()));
        let refused = || test_database("x.test", p, &php, &sites, None).unwrap_err();
        // With nothing said, its own code may name any.
        assert!(refused().contains("can't tell"));
        std::fs::write(&env, "APP_NAME=x\n").unwrap();
        assert!(refused().contains("can't tell"));
        // Named for the tests, but by a key nothing shows the project goes by.
        let set = |url: &str| {
            let text = format!(r#"<server name="DATABASE_URL" value="{url}"/>"#);
            std::fs::write(&xml, text).unwrap();
        };
        set("mysql://a@b/x_test");
        assert!(refused().contains("can't tell"));
        std::fs::write(&env, "DATABASE_URL=\"mysql://a@b:3306/app?v=8\"\n").unwrap();
        assert!(test_database("x.test", p, &php, &sites, None).is_ok());
        set("mysql://a@b:3306/app");
        assert!(refused().contains("x.test"));
        set("mysql://a@b/blog?x=1");
        assert!(refused().contains("blog.test"));
        std::fs::write(&xml, r#"<!-- <env name="DATABASE_URL" value="x"/> -->"#).unwrap();
        assert!(refused().contains("can't tell"));
    }

    #[test]
    fn migrations_wipes_and_seeds_change_the_database_status_doesnt() {
        let yes =
            |w: &[&str]| changes_database(&w.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
        for c in [
            &["migrate"][..],
            &["migrate:fresh", "--seed"],
            &["migrate:rollback"],
            &["db:wipe"],
            &["db:seed"],
        ] {
            assert!(yes(c), "{c:?}");
        }
        for c in [&["migrate:status"][..], &["route:list"], &["about"], &[]] {
            assert!(!yes(c), "{c:?}");
        }
    }

    #[test]
    fn coverage_is_asked_for_by_any_coverage_option() {
        let w = |a: &[&str]| wants_coverage(&a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
        assert!(w(&["test", "--coverage"]));
        assert!(w(&["--coverage-html", "out"]));
        assert!(w(&["--coverage-clover=c.xml"]));
        assert!(!w(&["test", "--filter", "coverage"]));
    }

    #[test]
    fn the_app_never_waits_on_a_question() {
        let dir = project();
        let php = PhpRecord {
            version: "8.4.1".into(),
            dir: dir.path().join("php"),
            archive: String::new(),
            sha256: String::new(),
        };
        let args = |c: &Command| -> Vec<String> {
            c.get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };
        let run = |program: &Program, words: &[&str], json: bool| {
            let words: Vec<String> = words.iter().map(|w| (*w).to_owned()).collect();
            args(&command(program, &words, dir.path(), &php, json).unwrap())
        };
        assert_eq!(
            run(&Program::Artisan, &["migrate"], true),
            ["artisan", "migrate", "--no-interaction"]
        );
        assert_eq!(
            run(&Program::Artisan, &["migrate", "-n"], true),
            ["artisan", "migrate", "-n"]
        );
        assert_eq!(
            run(&Program::Artisan, &["migrate"], false),
            ["artisan", "migrate"]
        );
        let pint: PathBuf = ["vendor", "bin", "pint"].iter().collect();
        assert_eq!(
            run(&Program::Tool("pint".into()), &["--test"], true),
            [pint.to_string_lossy().into_owned(), "--test".to_owned()]
        );
    }
}
