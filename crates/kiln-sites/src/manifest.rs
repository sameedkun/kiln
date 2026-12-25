//! `kiln.toml`, a project's own settings ([ADR 0027]): read live from the project folder,
//! never copied into Kiln's state.
//!
//! [ADR 0027]: ../../../docs/adr/0027-project-config-kiln-toml.md

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

/// The file's name in a project folder.
pub const FILE: &str = "kiln.toml";

/// What a `kiln.toml` asks for. Everything is optional.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Manifest {
    /// The name `kiln link` and `kiln import herd` use by default.
    pub name: Option<String>,
    /// `Some(true)`: serve over HTTPS. `false` or absent adds nothing.
    pub secure: Option<bool>,
    /// Extra names for the same site, with or without the TLD.
    pub aliases: Vec<String>,
    /// A PHP minor (`8.3`) or exact (`8.3.36`) version.
    pub php: Option<String>,
    /// A Node version (`22`, `22.11`, `22.11.0`), used by the Node shims.
    pub node: Option<String>,
    /// The services the project uses ([ADR 0046]), in the file's order.
    ///
    /// [ADR 0046]: ../../../docs/adr/0046-project-services.md
    pub services: Vec<ServiceWant>,
    /// How the project serves itself ([ADR 0102]).
    ///
    /// [ADR 0102]: ../../../docs/adr/0102-sites-that-serve-themselves.md
    pub app: Option<AppWant>,
    /// What was ignored, such as unknown keys: shown, not fatal.
    pub warnings: Vec<String>,
}

/// One entry of `[services]`: `mysql = "8.4"`, `redis = "*"`, or
/// `mysql = { version = "8.4", port = 3307 }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceWant {
    /// The kind as written, e.g. `mysql` (the CLI knows which kinds exist).
    pub kind: String,
    /// A version such as `8.4`; `None` for `"*"`, any version.
    pub version: Option<String>,
    /// Its main port, if the project asks for one.
    pub port: Option<u16>,
}

/// `[app]`: the command that serves the project, its port and its environment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AppWant {
    /// The program and its arguments, split; empty when the file leaves it to Kiln.
    pub command: Vec<String>,
    /// The port the app always listens on; without it Kiln picks one and gives it in `PORT`.
    pub port: Option<u16>,
    pub env: BTreeMap<String, String>,
}

/// Reads `<project>/kiln.toml`: `Ok(None)` if there is none, `Err` with a message naming the
/// file if it can't be used.
pub fn read(project: &Path) -> Result<Option<Manifest>, String> {
    let path = project.join(FILE);
    match std::fs::read_to_string(&path) {
        Ok(text) => parse(&text)
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

/// `1`, `1.2` or `1.2.3`: dotted numbers, as versions are written.
fn is_version(text: &str, parts: std::ops::RangeInclusive<usize>) -> bool {
    let numbers: Vec<&str> = text.split('.').collect();
    parts.contains(&numbers.len())
        && numbers
            .iter()
            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Parses a `kiln.toml`.
pub fn parse(text: &str) -> Result<Manifest, String> {
    let table: toml::Table = text.parse().map_err(|e: toml::de::Error| {
        e.message().to_owned()
            + &e.span()
                .map(|s| format!(" (at byte {})", s.start))
                .unwrap_or_default()
    })?;
    let mut manifest = Manifest::default();
    for (section, value) in &table {
        let Some(fields) = value.as_table() else {
            manifest
                .warnings
                .push(format!("ignored `{section}`: expected a [section]"));
            continue;
        };
        for (key, value) in fields {
            let at = format!("[{section}] {key}");
            match (section.as_str(), key.as_str()) {
                ("site", "name") => manifest.name = Some(string(value, &at)?),
                ("site", "secure") => {
                    manifest.secure = Some(
                        value
                            .as_bool()
                            .ok_or_else(|| format!("{at} must be true or false"))?,
                    );
                }
                ("site", "aliases") => {
                    let list = value
                        .as_array()
                        .ok_or_else(|| format!("{at} must be a list of names"))?;
                    manifest.aliases = list
                        .iter()
                        .map(|v| string(v, &at))
                        .collect::<Result<_, _>>()?;
                }
                ("php", "version") => {
                    let version = version(value, &at)?;
                    if !is_version(&version, 2..=3) {
                        return Err(format!(
                            "{at} must be a version like \"8.3\" or \"8.3.36\", not {version:?}"
                        ));
                    }
                    manifest.php = Some(version);
                }
                ("node", "version") => {
                    let version = version(value, &at)?;
                    let trimmed = version.strip_prefix('v').unwrap_or(&version);
                    if !is_version(trimmed, 1..=3) {
                        return Err(format!(
                            "{at} must be a version like \"22\" or \"22.11.0\", not {version:?}"
                        ));
                    }
                    manifest.node = Some(trimmed.to_owned());
                }
                ("services", kind) => manifest.services.push(service_want(kind, value, &at)?),
                ("app", "command") => {
                    let line = string(value, &at)?;
                    manifest.app.get_or_insert_default().command =
                        split_command(&line).map_err(|e| format!("{at} {e}"))?;
                }
                ("app", "port") => {
                    manifest.app.get_or_insert_default().port = Some(port(value, &at)?);
                }
                ("app", "env") => {
                    manifest.app.get_or_insert_default().env = environment(value, &at)?;
                }
                ("site" | "php" | "node" | "app", _) => {
                    manifest.warnings.push(format!("ignored unknown key {at}"));
                }
                _ => {
                    manifest
                        .warnings
                        .push(format!("ignored unknown section [{section}]"));
                    break;
                }
            }
        }
    }
    Ok(manifest)
}

fn string(value: &toml::Value, at: &str) -> Result<String, String> {
    value
        .as_str()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("{at} must be a non-empty string"))
}

fn port(value: &toml::Value, at: &str) -> Result<u16, String> {
    value
        .as_integer()
        .and_then(|p| u16::try_from(p).ok())
        .filter(|p| *p >= 1024)
        .ok_or_else(|| format!("{at} must be a number from 1024 to 65535"))
}

/// `[app] env`: names and texts, as a program's environment takes them.
fn environment(value: &toml::Value, at: &str) -> Result<BTreeMap<String, String>, String> {
    let table = value
        .as_table()
        .ok_or_else(|| format!("{at} must be a table, like {{ LOG = \"debug\" }}"))?;
    let mut env = BTreeMap::new();
    for (name, value) in table {
        let plain = !name.is_empty()
            && !name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !plain {
            return Err(format!("{at}: {name:?} can't be a variable's name"));
        }
        if name.eq_ignore_ascii_case("PORT") {
            return Err(format!(
                "{at}: Kiln sets PORT itself; use `port` for one the app insists on"
            ));
        }
        let text = value
            .as_str()
            .filter(|v| !v.contains('\0'))
            .ok_or_else(|| format!("{at}: {name} must be text in quotes"))?;
        env.insert(name.clone(), text.to_owned());
    }
    Ok(env)
}

/// A `[services]` entry: a version or `"*"`, or a table with `version` and `port`.
fn service_want(kind: &str, value: &toml::Value, at: &str) -> Result<ServiceWant, String> {
    let (version_value, port) = match value {
        toml::Value::Table(table) => {
            if let Some(key) = table
                .keys()
                .find(|k| !matches!(k.as_str(), "version" | "port"))
            {
                return Err(format!(
                    "{at} has an unknown key `{key}`; it takes version and port"
                ));
            }
            let port = match table.get("port") {
                None => None,
                Some(value) => Some(port(value, &format!("{at} port"))?),
            };
            (table.get("version"), port)
        }
        other => (Some(other), None),
    };
    let version = match version_value {
        None => None,
        Some(value) => {
            let text = version(value, at)?;
            if text == "*" {
                None
            } else if is_version(&text, 1..=3) {
                Some(text)
            } else {
                return Err(format!(
                    "{at} must be a version like \"8.4\", or \"*\" for any, not {text:?}"
                ));
            }
        }
    };
    if kind.is_empty()
        || !kind
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    {
        return Err(format!("{at}: a service is named in lowercase, like mysql"));
    }
    Ok(ServiceWant {
        kind: kind.to_owned(),
        version,
        port,
    })
}

/// A version must be a string: TOML reads `8.10` as the number 8.1.
fn version(value: &toml::Value, at: &str) -> Result<String, String> {
    match value {
        toml::Value::String(s) => Ok(s.trim().to_owned()),
        toml::Value::Float(_) | toml::Value::Integer(_) => Err(format!(
            "{at} must be quoted, like \"8.3\": unquoted it is a number, and 8.10 would read as 8.1"
        )),
        _ => Err(format!("{at} must be a version in quotes, like \"8.3\"")),
    }
}

/// A command line as its program and arguments. Quotes, single or double, keep spaces
/// together; a backslash is itself, as in a Windows path. No shell reads it, so what only a
/// shell understands is refused rather than passed on as an argument.
///
/// # Errors
/// Why it can't be run as it is, to follow the key's name.
pub fn split_command(line: &str) -> Result<Vec<String>, String> {
    let mut words: Vec<String> = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut was_quoted = false;
    let mut end = |word: &mut Option<String>, was_quoted: &mut bool| -> Result<(), String> {
        if let Some(word) = word.take() {
            let shell = matches!(
                word.as_str(),
                "&&" | "||" | "|" | "&" | ";" | "<" | ">" | ">>"
            );
            if shell && !*was_quoted {
                return Err(format!(
                    "is one program and its arguments, not a shell line: `{word}` isn't possible"
                ));
            }
            words.push(word);
        }
        *was_quoted = false;
        Ok(())
    };
    for c in line.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => {
                quote = Some(c);
                was_quoted = true;
                word.get_or_insert_default();
            }
            (None, c) if c.is_whitespace() => end(&mut word, &mut was_quoted)?,
            (_, '\0') => return Err("can't hold a NUL character".into()),
            (_, c) => word.get_or_insert_default().push(c),
        }
    }
    end(&mut word, &mut was_quoted)?;
    if quote.is_some() {
        return Err("has a quote that isn't closed".into());
    }
    match words.first() {
        Some(first) if !first.is_empty() && !first.contains('=') => Ok(words),
        Some(first) if first.contains('=') => Err(format!(
            "starts with a variable ({first}): put it under `env`"
        )),
        _ => Err("names no program".into()),
    }
}

/// The line [`split_command`] reads as `words`.
#[must_use]
pub fn join_command(words: &[String]) -> String {
    let plain = |w: &String| {
        !w.is_empty()
            && !w.contains(|c: char| c.is_whitespace() || matches!(c, '"' | '\''))
            && !matches!(w.as_str(), "&&" | "||" | "|" | "&" | ";" | "<" | ">" | ">>")
    };
    words
        .iter()
        .map(|w| {
            if plain(w) {
                return w.clone();
            }
            // A quote of one kind goes inside the other; a word with both is made of parts.
            let mut out = String::new();
            for part in w.split_inclusive('"') {
                let (text, quote) = part.strip_suffix('"').map_or((part, ""), |t| (t, "'\"'"));
                if !text.is_empty() {
                    let _ = write!(out, "\"{text}\"");
                }
                out.push_str(quote);
            }
            if out.is_empty() {
                "\"\"".to_owned()
            } else {
                out
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `text` as a TOML basic string: quotes and backslashes escaped, control characters as
/// `\uXXXX` (TOML has no `\u{…}` form).
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The text of a `kiln.toml` holding `manifest`, after `comment` (one line, without `#`).
#[must_use]
pub fn render(manifest: &Manifest, comment: &str) -> String {
    let mut out = format!("# {comment}\n");
    if manifest.name.is_some() || manifest.secure.is_some() || !manifest.aliases.is_empty() {
        out.push_str("\n[site]\n");
        if let Some(name) = &manifest.name {
            let _ = writeln!(out, "name = {}", quoted(name));
        }
        if let Some(secure) = manifest.secure {
            let _ = writeln!(out, "secure = {secure}");
        }
        if !manifest.aliases.is_empty() {
            let list: Vec<String> = manifest.aliases.iter().map(|a| quoted(a)).collect();
            let _ = writeln!(out, "aliases = [{}]", list.join(", "));
        }
    }
    if let Some(php) = &manifest.php {
        let _ = write!(out, "\n[php]\nversion = {}\n", quoted(php));
    }
    if let Some(node) = &manifest.node {
        let _ = write!(out, "\n[node]\nversion = {}\n", quoted(node));
    }
    if let Some(app) = &manifest.app {
        out.push_str("\n[app]\n");
        if !app.command.is_empty() {
            let _ = writeln!(out, "command = {}", quoted(&join_command(&app.command)));
        }
        if let Some(port) = app.port {
            let _ = writeln!(out, "port = {port}");
        }
        if !app.env.is_empty() {
            let list: Vec<String> = app
                .env
                .iter()
                .map(|(name, value)| format!("{name} = {}", quoted(value)))
                .collect();
            let _ = writeln!(out, "env = {{ {} }}", list.join(", "));
        }
    }
    if !manifest.services.is_empty() {
        out.push_str("\n[services]\n");
        for want in &manifest.services {
            let version = quoted(want.version.as_deref().unwrap_or("*"));
            let _ = match want.port {
                Some(port) => writeln!(
                    out,
                    "{} = {{ version = {version}, port = {port} }}",
                    want.kind
                ),
                None => writeln!(out, "{} = {version}", want.kind),
            };
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: &str = r#"
[site]
name = "shop"
secure = true
aliases = ["admin", "api.test"]

[php]
version = "8.3"

[node]
version = "v22"

[services]
mysql = "8.4"
redis = "*"
mailpit = { version = "1", port = 2025 }

[app]
command = "uvicorn 'my app:web' --port {port}"
port = 8000
env = { LOG = "debug" }
"#;

    #[test]
    fn reads_every_setting() {
        let m = parse(FULL).unwrap();
        assert_eq!(m.name.as_deref(), Some("shop"));
        assert_eq!(m.secure, Some(true));
        assert_eq!(m.aliases, ["admin", "api.test"]);
        assert_eq!(m.php.as_deref(), Some("8.3"));
        assert_eq!(m.node.as_deref(), Some("22"), "a leading v is dropped");
        assert_eq!(
            m.services,
            [
                ServiceWant {
                    kind: "mysql".into(),
                    version: Some("8.4".into()),
                    port: None
                },
                ServiceWant {
                    kind: "redis".into(),
                    version: None,
                    port: None
                },
                ServiceWant {
                    kind: "mailpit".into(),
                    version: Some("1".into()),
                    port: Some(2025)
                },
            ]
        );
        let app = m.app.unwrap();
        assert_eq!(app.command, ["uvicorn", "my app:web", "--port", "{port}"]);
        assert_eq!((app.port, app.env["LOG"].as_str()), (Some(8000), "debug"));
        assert_eq!(m.warnings, Vec::<String>::new());
        assert_eq!(parse("").unwrap(), Manifest::default());
    }

    #[test]
    fn unknown_keys_warn_and_bad_values_fail_with_the_key_named() {
        let m = parse("[php]\nversion = \"8.4\"\nini = 1\n[cache]\nx = 1\n").unwrap();
        assert_eq!(m.php.as_deref(), Some("8.4"));
        assert_eq!(m.warnings.len(), 2, "{:?}", m.warnings);
        assert!(
            parse("[services]\nmysql = true\n")
                .unwrap_err()
                .contains("[services] mysql")
        );
        let unquoted = parse("[php]\nversion = 8.10\n").unwrap_err();
        assert!(
            unquoted.contains("[php] version must be quoted"),
            "{unquoted}"
        );
        assert!(
            parse("[php]\nversion = \"8\"\n").is_err(),
            "a major alone is too vague for PHP"
        );
        assert!(parse("[node]\nversion = \"lts\"\n").is_err());
        assert!(
            parse("[site]\nsecure = \"yes\"\n")
                .unwrap_err()
                .contains("[site] secure")
        );
        assert!(parse("[site]\naliases = \"admin\"\n").is_err());
        assert!(parse("[site\n").is_err(), "not TOML");
    }

    #[test]
    fn an_apps_command_is_a_program_and_its_arguments_not_a_shell_line() {
        let split = |l: &str| split_command(l);
        assert_eq!(
            split(r#"C:\Tools\run.exe "two words" 'a "b"' "" x"y z""#).unwrap(),
            [r"C:\Tools\run.exe", "two words", "a \"b\"", "", "xy z"]
        );
        assert_eq!(split("echo '&&'").unwrap(), ["echo", "&&"]);
        for (line, says) in [
            ("npm run build && npm start", "`&&`"),
            ("node server.js > out.log", "`>`"),
            ("LOG=debug go run .", "under `env`"),
            ("node \"server.js", "isn't closed"),
            ("  ", "no program"),
        ] {
            let why = split(line).unwrap_err();
            assert!(why.contains(says), "{line}: {why}");
        }
        for words in [
            vec!["a b", "", "&&"],
            vec!["it's", "say \"hi\" to 'em", "\""],
        ] {
            let words: Vec<String> = words.into_iter().map(String::from).collect();
            let first = ["run".to_owned()]
                .into_iter()
                .chain(words)
                .collect::<Vec<_>>();
            assert_eq!(split(&join_command(&first)).unwrap(), first);
        }
    }

    #[test]
    fn bad_app_settings_name_the_problem() {
        for (text, says) in [
            ("[app]\ncommand = 5\n", "[app] command"),
            (
                "[app]\nport = 80\n",
                "[app] port must be a number from 1024",
            ),
            ("[app]\nenv = \"x\"\n", "must be a table"),
            ("[app]\nenv = { Port = \"1\" }\n", "Kiln sets PORT itself"),
            ("[app]\nenv = { A = 1 }\n", "text in quotes"),
            ("[app.env]\n\"A B\" = \"1\"\n", "can't be a variable's name"),
        ] {
            let why = parse(text).unwrap_err();
            assert!(why.contains(says), "{text}: {why}");
        }
        let m = parse("[app]\ncommand = \"x\"\nworkers = 2\n").unwrap();
        assert_eq!(m.warnings, ["ignored unknown key [app] workers"]);
    }

    #[test]
    fn bad_service_entries_name_the_problem() {
        for (text, says) in [
            (
                "[services]
mysql = 8.4
",
                "must be quoted",
            ),
            (
                "[services]
mysql = \"latest\"
",
                "like \"8.4\"",
            ),
            (
                "[services]
mysql = { version = \"8.4\", port = 80 }
",
                "1024 to 65535",
            ),
            (
                "[services]
mysql = { tag = \"x\" }
",
                "unknown key `tag`",
            ),
            (
                "[services]
MySQL = \"*\"
",
                "lowercase",
            ),
        ] {
            let err = parse(text).unwrap_err();
            assert!(err.contains(says), "{text:?}: {err}");
        }
    }

    #[test]
    fn rendered_files_read_back_the_same() {
        let m = parse(FULL).unwrap();
        let text = render(&m, "Kiln project settings");
        assert!(text.starts_with("# Kiln project settings\n"));
        assert_eq!(parse(&text).unwrap(), m);
        let odd = Manifest {
            name: Some("quote \" and \\ back, tab\there, escape \u{1b}".into()),
            ..Manifest::default()
        };
        assert_eq!(parse(&render(&odd, "x")).unwrap(), odd);
    }

    #[test]
    fn a_missing_file_is_none_and_a_bad_one_names_its_path() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path()).unwrap(), None);
        std::fs::write(dir.path().join(FILE), "[php]\nversion = 8.3\n").unwrap();
        let err = read(dir.path()).unwrap_err();
        assert!(err.contains(FILE), "{err}");
    }
}
