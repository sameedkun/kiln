//! Which `kiln` commands a client may run as a job, and how ([ADR 0053] §4).
//!
//! A job is what the user could run in a terminal, but only these commands: no uninstall
//! (it stops the daemon), no reads (they have methods), nothing interactive. A preview is
//! only for commands that ask before changing anything, so asking for one can never change
//! the system.
//!
//! [ADR 0053]: ../../../docs/adr/0053-api-v2-and-json-output.md

/// What a job does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Run up to the confirmation and stop there, with the preview.
    Preview,
    /// Run it, answering yes to its confirmation.
    Apply,
}

impl Mode {
    /// # Errors
    /// Anything but `preview` or `apply`.
    pub fn parse(text: &str) -> Result<Self, String> {
        match text {
            "preview" => Ok(Self::Preview),
            "apply" => Ok(Self::Apply),
            other => Err(format!(
                "mode must be \"preview\" or \"apply\", not {other:?}"
            )),
        }
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Preview => "preview",
            Self::Apply => "apply",
        }
    }
}

/// The commands, by their words, and whether each asks before changing anything.
const COMMANDS: &[(&[&str], bool)] = &[
    // A repository's apps (ADR 0112): shown first.
    (&["link", "--apps"], true),
    (&["link"], false),
    (&["unlink"], false),
    (&["park"], false),
    (&["unpark"], false),
    (&["secure"], false),
    (&["unsecure"], false),
    (&["isolate"], false),
    (&["unisolate"], false),
    (&["proxy"], false),
    (&["group"], false),
    (&["domain", "add"], false),
    (&["domain", "remove"], false),
    (&["share"], false),
    (&["git", "switch"], false),
    (&["git", "trust"], false),
    (&["git", "worktree", "add"], false),
    (&["git", "worktree", "remove"], false),
    (&["unproxy"], false),
    (&["new"], false),
    // Runs the project's own scripts (Composer, npm, artisan): the steps are shown first.
    (&["init"], true),
    (&["import", "herd"], false),
    (&["php", "install"], false),
    (&["php", "remove"], false),
    (&["php", "default"], false),
    (&["php", "update"], false),
    (&["php", "rollback"], false),
    (&["php", "workers"], false),
    (&["php", "ext", "on"], false),
    (&["php", "ext", "off"], false),
    (&["php", "ext", "add"], false),
    (&["php", "xdebug", "on"], false),
    (&["php", "xdebug", "off"], false),
    (&["php", "xdebug", "mode"], false),
    (&["php", "xdebug", "clear"], false),
    (&["node", "install"], false),
    (&["node", "remove"], false),
    (&["node", "default"], false),
    (&["composer", "install"], false),
    (&["service", "add"], false),
    (&["service", "start"], false),
    (&["service", "stop"], false),
    (&["service", "restart"], false),
    (&["service", "port"], false),
    (&["service", "remove"], false),
    // Patch updates and going back (ADR 0090): the versions shown first.
    (&["service", "update"], true),
    // Servers Kiln doesn't run (ADR 0091): kept or forgotten, never changed.
    (&["service", "attach"], false),
    (&["service", "detach"], false),
    // A program of the user's own as a service (ADR 0115): what it would run is shown first, and
    // the yes is to that. Only the app's staged text, never a file.
    (&["service", "define"], true),
    (&["service", "undefine"], true),
    // Where new services keep their data (ADR 0092 §5): checked by kiln, nothing moved.
    (&["service", "data-folder"], false),
    (&["service", "rollback"], true),
    (&["services", "up"], false),
    (&["services", "down"], false),
    (&["env", "use"], true),
    (&["tool", "add"], false),
    (&["tool", "remove"], false),
    (&["db", "dump"], false),
    // Over a database that holds data it replaces tables: asked first, always (I-116).
    (&["db", "restore"], true),
    (&["db", "create"], false),
    // Copies into Kiln's own servers, never over a database (ADR 0097): the plan shown first.
    (&["migrate", "databases"], true),
    // Herd's sites into Kiln, and back out (ADR 0101): the plan shown first.
    (&["migrate", "sites"], true),
    (&["db", "drop"], true),
    (&["db", "snapshot"], false),
    (&["db", "rollback"], true),
    // Kiln's own snapshots (ADR 0086): keep one past the limit, and the settings.
    (&["db", "keep"], false),
    (&["db", "accept"], false),
    // Whole config files (ADR 0089): the changed lines shown first.
    (&["config", "save"], true),
    (&["config", "restore"], true),
    (&["db", "snapshot-settings"], false),
    (&["tinker"], false),
    // A Laravel app's own failed jobs (ADR 0107): back on the queue, or deleted, which asks first.
    (&["queue", "retry"], false),
    (&["queue", "forget"], true),
    // A site's own command (ADR 0084): artisan, composer or a vendor/bin tool, checked by kiln.
    (&["run"], false),
    // Which sites' requests are recorded, and forgetting them (ADR 0105).
    (&["record", "on"], false),
    (&["record", "off"], false),
    (&["record", "clear"], false),
    // The user's editor on a site's folder or a file inside it (ADR 0085).
    (&["code"], false),
    (&["editor", "use"], false),
    (&["undo"], true),
    (&["cache", "clear"], false),
    (&["updates", "check-kiln"], false),
    // A newer Kiln (ADR 0096): only from Kiln's own releases, only with its signature.
    (&["updates", "install"], true),
    (&["mcp", "allow-changes"], false),
    (&["mcp", "access"], false),
    (&["web", "install"], false),
    (&["web", "start"], false),
    (&["web", "stop"], false),
    (&["web", "restart"], false),
    (&["ca", "init"], false),
    (&["ca", "trust"], true),
    (&["hosts", "sync"], true),
    (&["dns", "on"], true),
    (&["dns", "off"], true),
    (&["shims", "install"], true),
    // A site's own app (ADR 0102): its command is shown before it first runs, and when it is
    // another one. Without a yes from the user, these only ever show it.
    (&["app", "start"], true),
    (&["app", "restart"], true),
    (&["app", "stop"], false),
    (&["app", "enable"], true),
    (&["app", "disable"], true),
    (&["daemon", "enable"], true),
    (&["daemon", "disable"], true),
];

/// Flags only the daemon decides, never a client.
const RESERVED: &[&str] = &["--json", "--confirmed", "--yes", "-y"];

/// Whether a client may run `kiln <args>` this way.
///
/// # Errors
/// Why not, in words for the app to show.
pub fn check(args: &[String], mode: Mode) -> Result<(), String> {
    // A site's command (ADR 0084) keeps its own options: `artisan route:list --json` is the
    // tool's --json. Only the words before the command are kiln's.
    let kilns = if args.first().is_some_and(|a| a == "run") {
        &args[..args.len().min(2)]
    } else {
        args
    };
    if let Some(flag) = kilns
        .iter()
        .find(|a| RESERVED.contains(&a.split('=').next().unwrap_or_default()))
    {
        return Err(format!("{flag} is set by kilnd, not by the caller"));
    }
    if let Some(why) = refused_option(args) {
        return Err(why);
    }
    let Some((words, asks)) = COMMANDS.iter().find(|(words, _)| {
        args.len() >= words.len() && words.iter().zip(args).all(|(w, a)| *w == a.as_str())
    }) else {
        let shown = args.iter().take(2).cloned().collect::<Vec<_>>().join(" ");
        return Err(format!("`kiln {shown}` can't be run through the API"));
    };
    if mode == Mode::Preview && !asks {
        return Err(format!(
            "`kiln {}` makes its change without asking, so it has no preview to stop at",
            words.join(" ")
        ));
    }
    Ok(())
}

/// Options a client may not pass, though a terminal may: a file to read (`config save --from`
/// would show any readable file in its preview), a password (it would be in kilnd's log and the
/// job list: the app stages it, ADR 0091), a folder of programs to run (`--bin`).
fn refused_option(args: &[String]) -> Option<String> {
    let has = |flag: &str| {
        args.iter()
            .any(|a| a == flag || a.starts_with(&format!("{flag}=")))
    };
    let starts = |words: &[&str]| {
        args.len() >= words.len() && words.iter().zip(args).all(|(w, a)| *w == a.as_str())
    };
    if starts(&["config", "save"]) && has("--from") {
        return Some(
            "through the API, `config save` takes the app's staged text (--staged), not a file"
                .into(),
        );
    }
    // A name that isn't known here is a file to clap, so only these pass, each with its value.
    if starts(&["service", "define"]) {
        let (pairs, rest) = args[2..].as_chunks::<2>();
        let known = pairs.iter().all(|[name, value]| {
            matches!(name.as_str(), "--staged" | "--kind" | "--shown") && !value.starts_with('-')
        });
        let staged = pairs.iter().any(|[name, _]| name == "--staged");
        if !known || !staged || !rest.is_empty() {
            return Some(
                "through the API, `service define` takes the app's staged text (--staged, --kind), not a file"
                    .into(),
            );
        }
    }
    if starts(&["updates", "install"]) && has("--from") {
        return Some("through the API, Kiln updates only from its own releases".into());
    }
    if starts(&["service", "attach"]) && (has("--password") || has("--bin")) {
        return Some(
            "through the API, `service attach` takes its password staged (--password-staged) and no --bin".into(),
        );
    }
    None
}

/// Options of `service add` and `services up` that take a value as the next argument.
const VALUED: &[&str] = &["--project", "--version", "--name", "--port"];

/// For `service add <kind>` and `services up`: the `--project` folder named anywhere in the
/// arguments, which the daemon checks is a Kiln site's ([ADR 0060] §5), since processes run
/// there. A kind that runs in a project must name one: without it, the command would use the
/// daemon's own working folder.
///
/// # Errors
/// A project kind without `--project`, or `--project` without a folder.
///
/// [ADR 0060]: ../../../docs/adr/0060-dev-processes.md
pub fn project_of_service_add(args: &[String]) -> Result<Option<&str>, String> {
    let add = args.len() >= 2 && args[0] == "service" && args[1] == "add";
    let up = args.len() >= 2 && args[0] == "services" && args[1] == "up";
    if !add && !up {
        return Ok(None);
    }
    let mut project = None;
    let mut kind = None;
    let mut rest = args[2..].iter();
    while let Some(arg) = rest.next() {
        if let Some(value) = arg.strip_prefix("--project=") {
            project = Some(value);
        } else if VALUED.contains(&arg.as_str()) {
            let value = rest
                .next()
                .map(String::as_str)
                .ok_or_else(|| format!("{arg} needs a value"))?;
            if arg == "--project" {
                project = Some(value);
            }
        } else if !arg.starts_with('-') && kind.is_none() {
            kind = Some(arg.as_str());
        }
    }
    let in_project = add
        && kind
            .and_then(kiln_services::provider)
            .is_some_and(kiln_services::ServiceProvider::runs_in_project);
    if in_project && project.is_none() {
        return Err(format!(
            "`kiln service add {}` through the API needs --project <a site's folder>",
            kind.unwrap_or_default()
        ));
    }
    Ok(project)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_passwords_and_programs_stay_off_the_api() {
        let args = |w: &[&str]| w.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
        assert!(
            check(
                &args(&["config", "save", "env:shop", "--from", "C:/secret.txt"]),
                Mode::Preview
            )
            .is_err()
        );
        assert_eq!(
            check(
                &args(&["config", "save", "env:shop", "--staged", "ab"]),
                Mode::Preview
            ),
            Ok(())
        );
        assert!(
            check(
                &args(&[
                    "service",
                    "attach",
                    "mysql",
                    "--port",
                    "3306",
                    "--password",
                    "x"
                ]),
                Mode::Apply
            )
            .is_err()
        );
        assert!(
            check(
                &args(&["service", "attach", "mysql", "--port", "3306", "--bin=C:/x"]),
                Mode::Apply
            )
            .is_err()
        );
        assert_eq!(
            check(
                &args(&[
                    "service",
                    "attach",
                    "mysql",
                    "--port",
                    "3306",
                    "--password-staged",
                    "ab"
                ]),
                Mode::Apply
            ),
            Ok(())
        );
    }

    #[test]
    fn a_service_is_defined_only_from_the_apps_text() {
        for good in [
            "service define --staged ab --kind nats",
            "service define --kind nats --staged ab --shown cd",
            "service undefine nats",
        ] {
            assert_eq!(check(&args(good), Mode::Preview), Ok(()), "{good}");
            assert_eq!(check(&args(good), Mode::Apply), Ok(()), "{good}");
        }
        for bad in [
            "service define",
            "service define C:/x/nats.toml",
            "service define --kind nats",
            "service define --staged ab --kind nats C:/x/nats.toml",
            "service define C:/x/nats.toml --staged ab --kind nats",
            "service define --staged=ab --kind nats",
            "service define --staged --kind nats",
            "service define --staged ab --kind nats --from C:/x",
            "service define --staged ab -- C:/x/nats.toml",
            "service define --staged ab --kind nats --yes",
        ] {
            for mode in [Mode::Preview, Mode::Apply] {
                assert!(check(&args(bad), mode).is_err(), "{bad}");
            }
        }
    }

    #[test]
    fn a_sites_command_keeps_its_own_options() {
        let args = |w: &[&str]| w.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            check(
                &args(&["run", "shop", "artisan", "route:list", "--json"]),
                Mode::Apply
            ),
            Ok(())
        );
        assert!(check(&args(&["run", "--confirmed", "shop"]), Mode::Apply).is_err());
        assert!(check(&args(&["link", "shop", "--json"]), Mode::Apply).is_err());
        assert!(check(&args(&["run", "shop", "pest"]), Mode::Preview).is_err());
    }

    #[test]
    fn a_project_process_names_its_folder() {
        assert_eq!(
            project_of_service_add(&args("service add queue --project D:/Code/shop")),
            Ok(Some("D:/Code/shop"))
        );
        assert_eq!(
            project_of_service_add(&args("service add vite --project=D:/Code/shop")),
            Ok(Some("D:/Code/shop"))
        );
        assert!(project_of_service_add(&args("service add queue")).is_err());
        assert!(project_of_service_add(&args("service add queue --project")).is_err());
        assert_eq!(project_of_service_add(&args("service add mysql")), Ok(None));
        assert_eq!(project_of_service_add(&args("link shop")), Ok(None));
        // The folder is found wherever it is, and for `services up` too.
        assert_eq!(
            project_of_service_add(&args("service add --project D:/x queue")),
            Ok(Some("D:/x"))
        );
        assert_eq!(
            project_of_service_add(&args("service add --name q --project=D:/x queue")),
            Ok(Some("D:/x"))
        );
        assert!(project_of_service_add(&args("service add --name q queue")).is_err());
        assert_eq!(
            project_of_service_add(&args("services up --yes --project D:/x")),
            Ok(Some("D:/x"))
        );
        assert_eq!(project_of_service_add(&args("services up")), Ok(None));
    }

    fn args(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn listed_commands_run_with_their_arguments() {
        assert!(check(&args("link shop --path D:/Code/shop --secure"), Mode::Apply).is_ok());
        assert!(check(&args("link --apps --path D:/Code/shop"), Mode::Preview).is_ok());
        assert!(check(&args("link shop --path D:/Code/shop"), Mode::Preview).is_err());
        assert!(check(&args("php ext on xdebug --php 8.4"), Mode::Apply).is_ok());
        assert!(check(&args("service remove mysql-8 --delete-data"), Mode::Apply).is_ok());
    }

    #[test]
    fn everything_else_is_refused() {
        for refused in [
            "",
            "uninstall --delete-data",
            "sites",
            "db mysql-8",
            "php ext list",
            "php",
            "daemon stop",
            "migrate scan",
            "updates install --from D:/x",
            "updates install --from=D:/x",
            "--help",
            "-V",
        ] {
            assert!(check(&args(refused), Mode::Apply).is_err(), "{refused}");
        }
    }

    #[test]
    fn the_daemons_own_flags_are_never_passed_in() {
        for refused in [
            "undo --yes",
            "undo -y",
            "env use mysql-8 --confirmed",
            "link x --json",
            "link x --json=true",
        ] {
            let error = check(&args(refused), Mode::Apply).unwrap_err();
            assert!(error.contains("set by kilnd"), "{refused}: {error}");
        }
    }

    #[test]
    fn a_preview_only_for_commands_that_ask_before_changing() {
        for asks in [
            "hosts sync",
            "ca trust",
            "undo 12",
            "env use redis-8",
            "app start shop",
            "app restart shop",
            "daemon enable",
            "shims install",
            "migrate databases old mysql-9.7 --as shop=shop2 -- shop blog",
            "migrate sites --install-php -- shop.test D:/Code",
            "migrate sites --undo",
        ] {
            assert!(check(&args(asks), Mode::Preview).is_ok(), "{asks}");
        }
        let error = check(&args("php install 8.4"), Mode::Preview).unwrap_err();
        assert!(error.contains("without asking"), "{error}");
        assert!(check(&args("services up"), Mode::Preview).is_err());
    }

    #[test]
    fn modes_parse() {
        assert_eq!(Mode::parse("preview"), Ok(Mode::Preview));
        assert_eq!(Mode::parse("apply"), Ok(Mode::Apply));
        assert!(Mode::parse("force").is_err());
    }
}
