//! A service of the user's own ([ADR 0110]): a small TOML file in Kiln's folder says which program,
//! with what, on which ports, and Kiln runs it like any other.
//!
//! ```toml
//! name = "NATS"
//! program = 'D:\Tools\nats-server.exe'
//! args = ["--addr", "127.0.0.1", "--port", "{port}", "--store_dir", "{data}"]
//!
//! [ports]
//! main = 4222
//!
//! [dotenv]
//! NATS_URL = "nats://127.0.0.1:{port}"
//! ```
//!
//! The file is the user's, never a project's: a clone can't bring a program with it.
//!
//! [ADR 0110]: ../../../docs/adr/0110-a-service-of-your-own.md

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

use sha2::Digest as _;

use crate::{EXE_SUFFIX, InstanceDirs, Launch, PortRole, Release, ServiceProvider};

/// The version of a program that is on the PC already, where the file names none.
pub const LOCAL: &str = "local";

/// The file, as it is written.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    name: String,
    version: Option<String>,
    program: String,
    #[serde(default)]
    args: Vec<String>,
    ports: toml::Table,
    #[serde(default)]
    dotenv: BTreeMap<String, String>,
    #[serde(default)]
    variables: BTreeMap<String, String>,
    stop: Option<Vec<String>>,
    web: Option<String>,
    license: Option<String>,
    download: Option<Download>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Download {
    url: String,
    sha256: String,
    folder: Option<String>,
}

/// A definition that was read and makes sense.
#[derive(Debug, Clone)]
pub struct Definition {
    kind: String,
    file: File,
    ports: Vec<(String, u16)>,
}

/// All a definition says, for the app's form ([ADR 0115]). The ports are a list: their order counts.
///
/// [ADR 0115]: ../../../docs/adr/0115-defining-a-service-in-the-app.md
#[derive(Debug, serde::Serialize)]
pub struct Said<'a> {
    name: &'a str,
    version: Option<&'a str>,
    program: &'a str,
    args: &'a [String],
    ports: &'a [(String, u16)],
    dotenv: &'a BTreeMap<String, String>,
    variables: &'a BTreeMap<String, String>,
    stop: Option<&'a [String]>,
    web: Option<&'a str>,
    license: Option<&'a str>,
    download: Option<&'a Download>,
}

/// A character that can't be seen, or changes how the ones around it look.
fn is_odd(c: char) -> bool {
    c.is_control()
        || (c.is_whitespace() && c != ' ')
        || matches!(c,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
            | '\u{180b}'..='\u{180f}'
            | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}'
            | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}'
            | '\u{fff0}'..='\u{fffb}' | '\u{13430}'..='\u{1343f}' | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0000}'..='\u{e0fff}')
}

/// `text` with each of those written out.
fn plain(text: &str) -> String {
    text.chars()
        .flat_map(|c| {
            if is_odd(c) {
                c.escape_unicode().collect::<Vec<char>>()
            } else {
                vec![c]
            }
        })
        .collect()
}

/// A command as Windows would take it: a word with a space in it, or without a letter, is in quotes,
/// so that two words never look like one.
fn command_line<'a>(words: impl IntoIterator<Item = &'a String>) -> String {
    let words = words.into_iter().map(|w| {
        if w.is_empty() || w.contains([' ', '"']) {
            quoted(w)
        } else {
            w.clone()
        }
    });
    words.collect::<Vec<_>>().join(" ")
}

/// `text` in quotes, by Windows' own rule: a backslash counts only before a quote.
fn quoted(text: &str) -> String {
    let mut out = String::from('"');
    let mut slashes = 0;
    for c in text.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(slashes + 1));
                slashes = 0;
            }
            _ => slashes = 0,
        }
        out.push(c);
    }
    out.push_str(&"\\".repeat(slashes));
    out.push('"');
    out
}

fn is_name(text: &str) -> bool {
    text.len() <= 30
        && text.starts_with(|c: char| c.is_ascii_lowercase())
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !text.ends_with('-')
}

/// A name that Windows gives to a device, whatever stands behind a dot in it: no folder or file can
/// be made with it.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let stem = stem.to_ascii_lowercase();
    matches!(
        stem.as_str(),
        "con" | "prn" | "aux" | "nul" | "conin$" | "conout$"
    ) || ["com", "lpt"].iter().any(|port| {
        stem.strip_prefix(port)
            .is_some_and(|n| n.len() == 1 && n.starts_with(|c: char| c.is_ascii_digit()))
    })
}

/// A path that stays inside the folder it is taken from. Windows leaves out a dot or a space at the end
/// of a name, so `.. ` would be `..`.
fn is_inside(path: &str) -> bool {
    !path.is_empty()
        && !path.contains([':', '\\'])
        && path
            .split('/')
            .all(|part| !part.is_empty() && !part.ends_with(['.', ' ']) && !is_device(part))
}

impl Definition {
    /// Reads the definition of `kind`.
    ///
    /// # Errors
    /// What is wrong with it, for whoever wrote it.
    pub fn read(kind: &str, text: &str) -> Result<Self, String> {
        // The reason may repeat what the file says.
        Self::check(kind, text).map_err(|e| plain(&e))
    }

    fn check(kind: &str, text: &str) -> Result<Self, String> {
        if !is_name(kind) || matches!(kind, "bin" | "supervisor" | "external") {
            return Err(format!(
                "{kind:?} can't be a service's name: the file is called after it, in small letters, digits and '-', such as nats.toml"
            ));
        }
        if is_device(kind) {
            return Err(format!(
                "Windows keeps the name {kind} for a device: call yours something else"
            ));
        }
        if crate::providers().iter().any(|p| p.kind() == kind) {
            return Err(format!(
                "Kiln has a service called {kind} of its own: call yours something else"
            ));
        }
        let file: File = toml::from_str(text).map_err(|e| {
            let line = e.span().map(|s| 1 + text[..s.start].matches('\n').count());
            let line = line.map_or_else(String::new, |n| format!("line {n}: "));
            format!("{line}{}", e.message().trim_end().replace('\n', " "))
        })?;
        if file.name.trim().is_empty() || file.name.chars().count() > 40 {
            return Err("`name` is what the service is called, in up to 40 letters".into());
        }
        // It stands in the question itself.
        if file.name.contains(is_odd) {
            return Err("`name` has characters in it that can't be seen".into());
        }
        let ports = ports_of(&file.ports)?;
        let this = Self {
            kind: kind.to_owned(),
            file,
            ports,
        };
        this.check_program()?;
        this.check_words()?;
        Ok(this)
    }

    fn check_program(&self) -> Result<(), String> {
        let version = self.version();
        if version.is_empty()
            || !version
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ".-_+".contains(c))
            || version.starts_with('.')
            // A folder is called after it.
            || version.ends_with('.')
            || is_device(version)
        {
            return Err(format!("{version:?} isn't a `version` such as \"2.12.0\""));
        }
        let program = &self.file.program;
        let Some(download) = &self.file.download else {
            return if Path::new(program).is_absolute() {
                Ok(())
            } else {
                Err(format!(
                    "`program` is the whole path of a program on this PC, not {program:?}; or say with [download] where it comes from"
                ))
            };
        };
        if self.file.version.is_none() {
            return Err("a [download] needs the `version` it is".into());
        }
        if !download.url.starts_with("https://") || self.archive().is_none() {
            return Err(format!(
                "`url` is an https:// address of a .zip, .tar.gz, .tar.xz or a program, not {:?}",
                download.url
            ));
        }
        if download.sha256.len() != 64 || !download.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(
                "`sha256` is the download's checksum, 64 digits and letters a to f: its publisher lists it, or `Get-FileHash` says it"
                    .into(),
            );
        }
        if !is_inside(program) || download.folder.as_ref().is_some_and(|f| !is_inside(f)) {
            return Err(
                "with [download], `program` is its path in the archive with '/', and `folder` the archive's top folder, if all of it is needed"
                    .into(),
            );
        }
        if download.folder.as_ref().is_some_and(|f| f.contains('/')) {
            return Err("`folder` is one folder at the top of the archive".into());
        }
        Ok(())
    }

    /// Every word with braces has ones that Kiln knows, and every setting a name.
    fn check_words(&self) -> Result<(), String> {
        if let Some(web) = &self.file.web
            && !self.ports.iter().any(|(role, _)| role == web)
        {
            return Err(format!(
                "`web` names one of the [ports], and {web:?} isn't one"
            ));
        }
        if self.file.stop.as_ref().is_some_and(Vec::is_empty) {
            return Err("`stop` is the command that ends it, its program first".into());
        }
        for key in self.file.dotenv.keys().chain(self.file.variables.keys()) {
            let plain = !key.is_empty()
                && !key.starts_with(|c: char| c.is_ascii_digit())
                && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            if !plain {
                return Err(format!("{key:?} can't be a setting's name"));
            }
        }
        let dirs = InstanceDirs::new(Path::new("s"), &self.kind, self.version(), &self.kind);
        let ports = self.ports.iter().cloned().collect();
        let words = self.file.args.iter().chain(self.file.variables.values());
        for word in words.chain(self.file.stop.iter().flatten()) {
            self.fill(word, &dirs, &ports)?;
        }
        for word in self.file.dotenv.values() {
            // A project's .env is told where it answers, not where its files are.
            fill(word, |name| self.port_named(name, &ports))?;
            if word.contains(['\n', '\r']) {
                return Err("a [dotenv] value is one line".into());
            }
        }
        Ok(())
    }

    #[must_use]
    pub fn kind(&self) -> &str {
        &self.kind
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.file.name
    }

    #[must_use]
    pub fn version(&self) -> &str {
        self.file.version.as_deref().unwrap_or(LOCAL)
    }

    #[must_use]
    pub fn said(&self) -> Said<'_> {
        Said {
            name: &self.file.name,
            version: self.file.version.as_deref(),
            program: &self.file.program,
            args: &self.file.args,
            ports: &self.ports,
            dotenv: &self.file.dotenv,
            variables: &self.file.variables,
            stop: self.file.stop.as_deref(),
            web: self.file.web.as_deref(),
            license: self.file.license.as_deref(),
            download: self.file.download.as_ref(),
        }
    }

    /// The program, if it is one of this PC's and isn't there. One in the network isn't looked for:
    /// Windows would sign in to that computer, and the file may be a stranger's.
    #[must_use]
    pub fn missing(&self) -> Option<String> {
        let program = self.file.program.as_str();
        let network = program.chars().take(2).all(|c| matches!(c, '\\' | '/'));
        let here = self.file.download.is_none() && !network;
        (here && !Path::new(program).is_file()).then(|| plain(program))
    }

    /// Whether Kiln downloads its program.
    #[must_use]
    pub fn is_download(&self) -> bool {
        self.file.download.is_some()
    }

    /// Whether one of its ports has a web page.
    #[must_use]
    pub fn has_page(&self) -> bool {
        self.file.web.is_some()
    }

    /// Whether `bin` has this very program, and not another under the same version.
    #[must_use]
    pub fn installed(&self, bin: &Path) -> bool {
        if !self.is_download() {
            return Path::new(&self.file.program).is_file();
        }
        let link = format!("{}{EXE_SUFFIX}", self.link());
        bin.join(link).is_file() && self.launched(bin).is_file()
    }

    /// What a new or changed one is held to, and one that was kept earlier isn't, as it runs: a stop
    /// command that is found. By its name alone it mostly isn't, and then the program is ended hard.
    ///
    /// # Errors
    /// What its first word has to be.
    pub fn check_stop(&self) -> Result<(), String> {
        let Some(first) = self.file.stop.as_ref().and_then(|stop| stop.first()) else {
            return Ok(());
        };
        if first == "{program}" || Path::new(first).is_absolute() {
            return Ok(());
        }
        Err(format!(
            "`stop` begins with {{program}} or the whole path of a program, not {}",
            plain(&quoted(first))
        ))
    }

    /// The program's name in Kiln's folder, without its ending.
    fn link(&self) -> String {
        format!("kiln-{}{}", self.kind, self.mark())
    }

    /// The archive's file name, from its address.
    fn archive(&self) -> Option<&str> {
        let url = &self.file.download.as_ref()?.url;
        let name = url.split(['?', '#']).next()?.rsplit('/').next()?;
        let plain = name.contains('.')
            && !name.starts_with('.')
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ".-_+".contains(c));
        plain.then_some(name)
    }

    /// What tells the downloaded program from another of the same version: the checksum, and which
    /// files of it are kept. Part of its file's name, so that another one isn't taken for it.
    fn mark(&self) -> String {
        let Some(d) = &self.file.download else {
            return String::new();
        };
        let all = format!(
            "{}\n{}\n{}",
            d.sha256.to_ascii_lowercase(),
            self.file.program,
            d.folder.as_deref().unwrap_or_default()
        );
        let digest = sha2::Sha256::digest(all.as_bytes());
        digest.iter().take(4).fold("-".to_owned(), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
    }

    /// Whether `other` is another program under the same version: the two can't be there at once.
    #[must_use]
    pub fn clashes_with(&self, other: &Self) -> bool {
        self.version() == other.version() && self.mark() != other.mark()
    }

    /// What it means, for the user to agree to: all the file says, and nothing in it can change how
    /// the rest is shown. `tld` is what sites' names end with.
    #[must_use]
    pub fn describe(&self, tld: &str) -> Vec<(String, String)> {
        self.lines(tld)
            .into_iter()
            .map(|(what, text)| (what, plain(&text)))
            .collect()
    }

    fn lines(&self, tld: &str) -> Vec<(String, String)> {
        let run = std::iter::once(&self.file.program).chain(&self.file.args);
        let mut all = vec![("Runs".to_owned(), command_line(run))];
        if let Some(d) = &self.file.download {
            all.push(("Downloaded from".to_owned(), d.url.clone()));
            all.push(("Its SHA-256".to_owned(), d.sha256.to_ascii_lowercase()));
            if let Some(folder) = &d.folder {
                all.push(("Kept of it".to_owned(), format!("all of {folder}")));
            }
        }
        let list = |of: &BTreeMap<String, String>| {
            of.iter()
                .map(|(k, v)| {
                    if v.contains([' ', '"', ';']) {
                        format!("{k}={}", quoted(v))
                    } else {
                        format!("{k}={v}")
                    }
                })
                .collect::<Vec<_>>()
                .join("; ")
        };
        let ports: Vec<_> = self.ports.iter().map(|(r, p)| format!("{r} {p}")).collect();
        all.push(("Ports".to_owned(), ports.join(", ")));
        if !self.file.variables.is_empty() {
            all.push(("With".to_owned(), list(&self.file.variables)));
        }
        if let Some(stop) = &self.file.stop {
            all.push(("Stopped by".to_owned(), command_line(stop)));
        }
        if !self.file.dotenv.is_empty() {
            all.push((".env of a project".to_owned(), list(&self.file.dotenv)));
        }
        if let Some(web) = &self.file.web {
            let site = format!("{}.{tld}, from its port {web}", self.kind);
            all.push(("Its page".to_owned(), site));
        }
        if let Some(version) = &self.file.version {
            all.push(("Version".to_owned(), version.clone()));
        }
        if let Some(license) = &self.file.license {
            all.push(("Licence".to_owned(), license.clone()));
        }
        all.push(("Called".to_owned(), self.file.name.clone()));
        all
    }

    fn port_named(&self, name: &str, ports: &BTreeMap<String, u16>) -> Option<String> {
        let role = match name.split_once('.') {
            Some(("port", role)) => role,
            None if name == "port" => &self.ports[0].0,
            _ => return None,
        };
        let usual = &self.ports.iter().find(|(r, _)| r == role)?.1;
        Some(ports.get(role).unwrap_or(usual).to_string())
    }

    fn fill(
        &self,
        word: &str,
        dirs: &InstanceDirs,
        ports: &BTreeMap<String, u16>,
    ) -> Result<String, String> {
        fill(word, |name| match name {
            "data" => Some(dirs.data.to_string_lossy().into_owned()),
            "program" => Some(self.launched(&dirs.bin).to_string_lossy().into_owned()),
            _ => self.port_named(name, ports),
        })
    }

    /// The program that runs. One kept with its folder runs from its place in it, beside its own
    /// files, and not by the link Kiln puts at the top.
    fn launched(&self, bin: &Path) -> PathBuf {
        match &self.file.download {
            None => PathBuf::from(&self.file.program),
            Some(d) if d.folder.is_some() => bin.join(&self.file.program),
            Some(_) => bin.join(format!("{}{EXE_SUFFIX}", self.link())),
        }
    }
}

/// The ports, in the file's order: the first is the one apps connect to.
fn ports_of(table: &toml::Table) -> Result<Vec<(String, u16)>, String> {
    let mut ports = Vec::new();
    for (role, value) in table {
        if !is_name(role) {
            return Err(format!("{role:?} can't be a port's name: small letters"));
        }
        let port = value
            .as_integer()
            .and_then(|n| u16::try_from(n).ok())
            .filter(|p| *p >= 1024)
            .ok_or_else(|| {
                format!("the port {role} is a number from 1024 to 65535, the one it usually has")
            })?;
        ports.push((role.clone(), port));
    }
    if ports.is_empty() {
        return Err(
            "[ports] needs at least one, such as `main = 4222`: Kiln knows by it whether the service runs"
                .into(),
        );
    }
    Ok(ports)
}

/// `word` with each `{name}` replaced; `{{` and `}}` are braces.
fn fill(word: &str, value: impl Fn(&str) -> Option<String>) -> Result<String, String> {
    let mut out = String::with_capacity(word.len());
    let mut rest = word;
    while let Some(at) = rest.find(['{', '}']) {
        out.push_str(&rest[..at]);
        let (brace, after) = rest[at..].split_at(1);
        if after.starts_with(brace) {
            out.push_str(brace);
            rest = &after[1..];
            continue;
        }
        let named = (brace == "{").then(|| after.split_once('}')).flatten();
        let (name, after) = named.ok_or_else(|| {
            format!("{word:?} has a single brace: write it twice for one that is meant as it is")
        })?;
        out.push_str(&value(name).ok_or_else(|| {
            format!("{word:?}: Kiln has nothing called {{{name}}}; there are {{port}}, {{port.<name>}}, {{data}} and {{program}}")
        })?);
        rest = after;
    }
    out.push_str(rest);
    Ok(out)
}

/// A definition as a provider. Its texts live as long as the program, as those of Kiln's own do.
#[derive(Debug)]
struct Defined {
    of: Definition,
    kind: &'static str,
    name: &'static str,
    license: &'static str,
    ports: &'static [PortRole],
    releases: &'static [Release],
    link: &'static str,
    web: Option<(&'static str, &'static str)>,
    dotenv: Vec<(&'static str, String)>,
}

fn forever(text: &str) -> &'static str {
    Box::leak(text.to_owned().into_boxed_str())
}

impl Defined {
    fn new(of: Definition) -> Self {
        let ports: Vec<PortRole> = of
            .ports
            .iter()
            .map(|(role, usual)| PortRole {
                role: forever(role),
                usual: *usual,
                what: forever(&format!("its {role} port")),
            })
            .collect();
        let release = Release {
            version: forever(of.version()),
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            archive: forever(of.archive().unwrap_or_default()),
            url: forever(of.file.download.as_ref().map_or("", |d| d.url.as_str())),
            sha256: forever(
                &of.file
                    .download
                    .as_ref()
                    .map(|d| d.sha256.to_ascii_lowercase())
                    .unwrap_or_default(),
            ),
            executable: forever(&of.file.program),
            tree: of
                .file
                .download
                .as_ref()
                .and_then(|d| d.folder.as_deref())
                .map(forever),
        };
        let kind = forever(&of.kind);
        Self {
            kind,
            name: forever(&of.file.name),
            license: forever(of.file.license.as_deref().unwrap_or("not said")),
            ports: Vec::leak(ports),
            releases: Vec::leak(vec![release]),
            link: forever(&of.link()),
            web: of.file.web.as_deref().map(|role| (kind, forever(role))),
            dotenv: of
                .file
                .dotenv
                .iter()
                .map(|(k, v)| (forever(k), v.clone()))
                .collect(),
            of,
        }
    }
}

impl ServiceProvider for Defined {
    fn kind(&self) -> &'static str {
        self.kind
    }

    fn display_name(&self) -> &'static str {
        self.name
    }

    fn license(&self) -> &'static str {
        self.license
    }

    fn ports(&self) -> &'static [PortRole] {
        self.ports
    }

    fn releases(&self) -> &'static [Release] {
        self.releases
    }

    fn executable_name(&self) -> &'static str {
        self.link
    }

    fn defined(&self) -> bool {
        true
    }

    fn installed(&self, bin: &Path) -> bool {
        self.of.installed(bin)
    }

    fn check(&self, bin: &Path) -> Result<(), String> {
        let program = self.of.launched(bin);
        if program.is_file() {
            Ok(())
        } else {
            Err(format!("{} isn't there", program.display()))
        }
    }

    /// Its own name for a program on the PC: "nats", not "nats-local".
    fn series(&self, version: &str) -> String {
        version.split('.').next().unwrap_or(version).to_owned()
    }

    fn init_data(&self, dirs: &InstanceDirs, _: &BTreeMap<String, u16>) -> Result<(), String> {
        fs::create_dir_all(&dirs.data)
            .map_err(|e| format!("cannot create {}: {e}", dirs.data.display()))
    }

    fn launch(&self, dirs: &InstanceDirs, ports: &BTreeMap<String, u16>) -> Launch {
        // Every word was filled once when the file was read, so none fails now.
        let filled = |word: &String| {
            self.of
                .fill(word, dirs, ports)
                .unwrap_or_else(|_| word.clone())
        };
        Launch {
            program: self.of.launched(&dirs.bin),
            args: self.of.file.args.iter().map(filled).collect(),
            env: self
                .of
                .file
                .variables
                .iter()
                .map(|(k, v)| (k.clone(), filled(v)))
                .collect(),
            cwd: Some(dirs.data.clone()),
            stop_command: self
                .of
                .file
                .stop
                .as_ref()
                .map(|stop| stop.iter().map(filled).collect()),
        }
    }

    fn env_keys(&self, ports: &BTreeMap<String, u16>) -> Vec<(&'static str, String)> {
        self.dotenv
            .iter()
            .map(|(key, value)| {
                let value = fill(value, |name| self.of.port_named(name, ports));
                (*key, value.unwrap_or_default())
            })
            .collect()
    }

    fn web_ui(&self) -> Option<(&'static str, &'static str)> {
        self.web
    }
}

static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// Where the definitions are, `<kind>.toml` each. Without it, there are none.
pub fn look_in(folder: PathBuf) {
    let _ = FOLDER.set(folder);
}

/// The folder given to [`look_in`].
#[must_use]
pub fn folder() -> Option<&'static Path> {
    FOLDER.get().map(PathBuf::as_path)
}

/// Those read, with the text they came from: read again when the file has another one, as kilnd
/// runs for days.
type Known = BTreeMap<String, (String, Result<&'static dyn ServiceProvider, String>)>;
static KNOWN: Mutex<Known> = Mutex::new(BTreeMap::new());

fn load(folder: &Path, kind: &str) -> Option<Result<&'static dyn ServiceProvider, String>> {
    if !is_name(kind) {
        return None;
    }
    let text = match fs::read_to_string(folder.join(format!("{kind}.toml"))) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
            return Some(Err("it isn't text in UTF-8".into()));
        }
        Err(_) => return None,
    };
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((from, provider)) = known.get(kind)
        && *from == text
    {
        return Some(provider.clone());
    }
    let provider = Definition::read(kind, &text)
        .map(|d| -> &'static dyn ServiceProvider { Box::leak(Box::new(Defined::new(d))) });
    known.insert(kind.to_owned(), (text, provider.clone()));
    Some(provider)
}

/// The provider the user defined as `kind`, if that file is there and right.
pub(crate) fn provider(kind: &str) -> Option<&'static dyn ServiceProvider> {
    load(folder()?, kind)?.ok()
}

/// Each definition in the folder: its provider, or what is wrong with it.
#[must_use]
pub fn all() -> Vec<(String, Result<&'static dyn ServiceProvider, String>)> {
    let Some(folder) = folder() else {
        return Vec::new();
    };
    let mut kinds: Vec<String> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|f| Some(f.file_name().to_str()?.strip_suffix(".toml")?.to_owned()))
        .collect();
    kinds.sort_unstable();
    kinds
        .into_iter()
        .filter_map(|kind| {
            let provider = load(folder, &kind)?;
            Some((kind, provider))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: &str = if cfg!(windows) {
        r"C:\Tools\nats-server.exe"
    } else {
        "/opt/nats/nats-server"
    };

    fn nats() -> String {
        format!(
            r#"
name = "NATS"
program = '{HERE}'
args = ["--port", "{{port}}", "-m", "{{port.http}}", "--store_dir", "{{data}}", "{{{{x}}}}"]
stop = ["{{program}}", "--signal", "quit"]
web = "http"
[ports]
main = 4222
http = 8222
[variables]
NATS_LOG = "{{data}}/log"
[dotenv]
NATS_URL = "nats://127.0.0.1:{{port}}"
"#
        )
    }

    fn ports() -> BTreeMap<String, u16> {
        BTreeMap::from([("main".into(), 4300), ("http".into(), 8300)])
    }

    #[test]
    fn a_program_on_the_pc_runs_with_its_ports_and_folder() {
        let provider = Defined::new(Definition::read("nats", &nats()).unwrap());
        let dirs = InstanceDirs::new(Path::new("/k"), "nats", LOCAL, "nats");
        let launch = provider.launch(&dirs, &ports());
        let data = dirs.data.to_string_lossy();
        assert_eq!(launch.program, Path::new(HERE));
        assert_eq!(
            launch.args,
            ["--port", "4300", "-m", "8300", "--store_dir", &data, "{x}"]
        );
        assert_eq!(launch.env["NATS_LOG"], format!("{data}/log"));
        assert_eq!(launch.stop_command.unwrap(), [HERE, "--signal", "quit"]);
        assert_eq!(
            provider.env_keys(&ports()),
            [("NATS_URL", "nats://127.0.0.1:4300".to_owned())]
        );
        assert_eq!(provider.web_ui(), Some(("nats", "http")));
        // The first in the file is the main one, whatever the alphabet says.
        assert_eq!(provider.ports()[0].role, "main");
        assert_eq!(provider.releases()[0].version, LOCAL);
        assert!(!provider.installed(&dirs.bin), "it isn't there");
        assert!(provider.check(&dirs.bin).unwrap_err().contains(HERE));
    }

    #[test]
    fn a_download_is_a_pinned_release_like_kilns_own() {
        let sha = "AB".repeat(32);
        let text = |folder: &str| {
            format!(
                "name = \"NATS\"\nversion = \"2.12.0\"\nprogram = \"nats-2.12/nats-server.exe\"\n[ports]\nmain = 4222\n[download]\nurl = \"https://example.com/v2.12.0/nats-2.12.zip?x=1\"\nsha256 = \"{sha}\"\n{folder}"
            )
        };
        let provider = Defined::new(Definition::read("nats", &text("")).unwrap());
        let release = provider.releases()[0];
        assert_eq!(release.archive, "nats-2.12.zip");
        assert_eq!(release.sha256, sha.to_lowercase());
        assert_eq!(release.tree, None);
        let dirs = InstanceDirs::new(Path::new("/k"), "nats", "2.12.0", "nats-2");
        assert_eq!(
            provider.launch(&dirs, &ports()).program,
            provider.executable(&dirs.bin)
        );
        // With its folder: from its own place in it.
        let whole =
            text("folder = \"nats-2.12\"").replace("nats-2.12/nats-server", "bin/nats-server");
        let provider = Defined::new(Definition::read("nats", &whole).unwrap());
        assert_eq!(provider.releases()[0].tree, Some("nats-2.12"));
        assert_eq!(
            provider.launch(&dirs, &ports()).program,
            dirs.bin.join("bin/nats-server.exe")
        );
    }

    #[test]
    fn what_is_wrong_is_said_before_anything_is_kept() {
        let good = nats();
        for (from, to, says) in [
            ("main = 4222", "main = 80", "1024"),
            ("main = 4222\nhttp = 8222", "", "at least one"),
            ("web = \"http\"", "web = \"ui\"", "isn't one"),
            ("{port}\", \"-m\"", "{prot}\", \"-m\"", "{prot}"),
            ("nats://127.0.0.1:{port}", "{data}", "{data}"),
            ("NATS_URL", "\"NATS URL\"", "setting's name"),
            ("name = \"NATS\"", "name = \"\"", "`name`"),
            ("name = \"NATS\"", "name = 1", "line 2: invalid type"),
            ("name = \"NATS\"", "name = \"NATS\"\nrun = \"x\"", "run"),
            ("{{x}}", "{x", "single brace"),
            ("stop = [", "stop = []\nlicense = \"MIT\" # [", "`stop`"),
        ] {
            let text = good.replacen(from, to, 1);
            assert_ne!(text, good, "{from}");
            let why = Definition::read("nats", &text).unwrap_err();
            assert!(why.contains(says), "{to}: {why}");
        }
        let relative = good.replace(HERE, "nats-server.exe");
        assert!(
            Definition::read("nats", &relative)
                .unwrap_err()
                .contains("whole path")
        );
        for kind in [
            "mysql",
            "Nats",
            "../nats",
            "supervisor",
            "",
            "a b",
            "nats-",
            "nul",
            "con",
            "com0",
            "lpt9",
        ] {
            assert!(Definition::read(kind, &good).is_err(), "{kind}");
        }
        for kind in ["console", "com10", "null", "com-1"] {
            assert!(Definition::read(kind, &good).is_ok(), "{kind}");
        }
    }

    #[test]
    fn a_stop_command_is_one_that_is_found() {
        let of = |first: &str| {
            let text = nats().replace("[\"{program}\"", &format!("[{first}"));
            Definition::read("nats", &text).unwrap().check_stop()
        };
        assert_eq!(of("\"{program}\""), Ok(()));
        assert_eq!(of(&format!("'{HERE}'")), Ok(()));
        for no in [
            "\"nats-server\"",
            "\"./stop.cmd\"",
            "\"{data}/stop\"",
            "\"\"",
        ] {
            assert!(of(no).unwrap_err().contains("{program}"), "{no}");
        }
        let none = nats().replace("stop =", "# stop =");
        assert_eq!(
            Definition::read("nats", &none).unwrap().check_stop(),
            Ok(())
        );
    }

    #[test]
    fn a_download_is_only_taken_with_its_checksum_and_stays_in_its_folder() {
        let sha = "ab".repeat(32);
        let text = |version: &str, program: &str, url: &str, sha: &str, more: &str| {
            format!(
                "name = \"X\"\n{version}\nprogram = \"{program}\"\n[ports]\nmain = 4222\n[download]\nurl = \"{url}\"\nsha256 = \"{sha}\"\n{more}"
            )
        };
        let (v, url) = ("version = \"1.0\"", "https://e.com/x.zip");
        assert!(Definition::read("x", &text(v, "x.exe", url, &sha, "")).is_ok());
        for bad in [
            text("", "x.exe", url, &sha, ""),
            text("version = \"../1\"", "x.exe", url, &sha, ""),
            text(v, "x.exe", "http://e.com/x.zip", &sha, ""),
            text(v, "x.exe", "https://e.com/", &sha, ""),
            text(v, "x.exe", url, "abc", ""),
            text(v, "../x.exe", url, &sha, ""),
            text(v, "C:/x.exe", url, &sha, ""),
            text(v, "x.exe", url, &sha, "folder = \"..\""),
            text(v, "x.exe", url, &sha, "folder = \"a/b\""),
            // Windows leaves the space out, and a device is no folder.
            text(v, ".. /x.exe", url, &sha, ""),
            text(v, "a./x.exe", url, &sha, ""),
            text(v, "a/NUL.txt", url, &sha, ""),
            text(v, "x.exe", url, &sha, "folder = \"aux\""),
            text("version = \"con\"", "x.exe", url, &sha, ""),
            text("version = \"Lpt1.2\"", "x.exe", url, &sha, ""),
            text("version = \"1.\"", "x.exe", url, &sha, ""),
        ] {
            assert!(Definition::read("x", &bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn another_download_of_the_same_version_isnt_taken_for_the_one_that_is_there() {
        let text = |sha: &str, program: &str, folder: &str| {
            let text = format!(
                "name = \"X\"\nversion = \"1.0\"\nprogram = \"{program}\"\n[ports]\nmain = 4222\n[download]\nurl = \"https://e.com/x.zip\"\nsha256 = \"{}\"\n{folder}",
                sha.repeat(32)
            );
            Definition::read("x", &text).unwrap()
        };
        let first = text("ab", "x.exe", "");
        let dir = tempfile::tempdir().unwrap();
        let provider = Defined::new(first.clone());
        assert!(!provider.installed(dir.path()));
        fs::write(provider.executable(dir.path()), "").unwrap();
        assert!(provider.installed(dir.path()));
        assert!(!first.clashes_with(&text("AB", "x.exe", "")));
        for other in [
            text("cd", "x.exe", ""),
            text("ab", "y.exe", ""),
            text("ab", "x.exe", "folder = \"x\""),
        ] {
            assert!(first.clashes_with(&other));
            assert!(!Defined::new(other).installed(dir.path()));
        }
    }

    #[test]
    fn what_is_shown_is_all_of_it_and_as_it_is() {
        let text = nats()
            .replace("name = \"NATS\"", "name = \"NATS\"\nlicense = \"MIT\"")
            .replace("\"-m\"", "\"\\u001b[2K\\r  Runs: nice.exe\\u202e\"");
        let said = Definition::read("nats", &text).unwrap().describe("wip");
        let of = |what: &str| &said.iter().find(|(w, _)| w == what).unwrap().1;
        assert!(
            of("Runs").contains("\\u{1b}[2K\\u{d}  Runs: nice.exe\\u{202e}"),
            "{said:?}"
        );
        assert_eq!(of("Its page"), "nats.wip, from its port http");
        assert_eq!(of("Licence"), "MIT");
        assert!(of("Stopped by").contains("quit") && of("With").contains("NATS_LOG"));
    }

    #[test]
    fn two_words_never_look_like_one() {
        let shown = |words: &[&str]| {
            command_line(&words.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>())
        };
        assert_eq!(
            shown(&[r"C:\Program Files\x.exe", "-a", "b c", "", r"D:\y\"]),
            r#""C:\Program Files\x.exe" -a "b c" "" D:\y\"#
        );
        assert_eq!(
            shown(&[r"C:\Program", r"Files\x.exe"]),
            r"C:\Program Files\x.exe"
        );
        assert_eq!(shown(&[r#"say "hi""#, r"a b\"]), r#""say \"hi\"" "a b\\""#);
        assert_eq!(shown(&[r#"a\"b"#]), r#""a\\\"b""#);
        // Nor one setting like two.
        let text = nats().replace("{data}/log", "x; PATH=y");
        let said = Definition::read("nats", &text).unwrap().describe("test");
        assert!(
            said.contains(&("With".into(), "NATS_LOG=\"x; PATH=y\"".into())),
            "{said:?}"
        );
        // A letter that can't be seen isn't left out, and none is in the name.
        for odd in [
            '\u{a0}',
            '\u{34f}',
            '\u{17b4}',
            '\u{2800}',
            '\u{fff0}',
            '\u{13430}',
            '\u{1bca0}',
            '\u{e0041}',
        ] {
            let text = nats().replace("--store_dir", &format!("--store{odd}dir"));
            let said = Definition::read("nats", &text).unwrap().describe("test");
            let written = format!("--store{}dir", odd.escape_unicode());
            assert!(said[0].1.contains(&written), "{said:?}");
        }
        let text = nats().replace("name = \"NATS\"", "name = \"NA\\u001b[2KTS\"");
        assert!(Definition::read("nats", &text).is_err());
        // Nor does a reason carry one to the terminal.
        for odd in ["\"\\u001b[2K\" = 1", "stop = [\"{\\u001b[2K}\"]"] {
            let why = Definition::read("nats", &format!("{odd}\n{}", nats().replace("stop", "#")));
            let why = why.unwrap_err();
            assert!(!why.contains('\u{1b}') && why.contains("[2K"), "{why:?}");
        }
    }

    /// The app writes the file from its form (`definition.ts`), and its test has it write this one.
    #[test]
    fn what_the_apps_form_writes_is_read_as_it_was_typed() {
        let text = include_str!("../../../apps/desktop/src/app/definition.toml");
        // Elsewhere that path isn't a whole one.
        let written = r"C:\Program Files\Odd\new\tool.exe";
        assert!(text.contains(written));
        let program = if cfg!(windows) { written } else { "/opt/odd" };
        let text = text.replace(written, program);
        let read = Definition::read("odd-words", &text).unwrap();
        assert_eq!(
            serde_json::to_value(read.said()).unwrap(),
            serde_json::json!({
                "name": "Odd \"words\"",
                "version": null,
                "program": program,
                "args": ["--port", "{port}", "a b", "", r"C:\x\", "say \"hi\"", "{{as it is}}", "tab\there", "é \u{1f600}", "\u{7f}"],
                "ports": [["main", 4222], ["http", 8222]],
                "dotenv": { "ODD_URL": "x://127.0.0.1:{port}/?a=b#c" },
                "variables": { "ODD_LOG": r"{data}\log" },
                "stop": ["{program}", "stop"],
                "web": "http",
                "license": null,
                "download": null,
            })
        );
    }

    #[test]
    fn a_program_that_isnt_there_is_said_and_none_is_looked_for_in_the_network() {
        let read = |program: &str| {
            Definition::read("nats", &nats().replace(HERE, program)).map(|d| d.missing().is_some())
        };
        if cfg!(windows) {
            assert_eq!(read(HERE), Ok(true));
            assert_eq!(read(r"\\server\share\x.exe"), Ok(false));
            assert_eq!(read("//server/share/x.exe"), Ok(false));
        }
    }

    #[test]
    fn a_file_that_changes_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("mine.toml");
        assert!(load(dir.path(), "mine").is_none());
        fs::write(&file, nats()).unwrap();
        let first = load(dir.path(), "mine").unwrap().unwrap();
        assert_eq!(first.display_name(), "NATS");
        fs::write(&file, nats().replace("\"NATS\"", "\"Mine\"")).unwrap();
        assert_eq!(
            load(dir.path(), "mine").unwrap().unwrap().display_name(),
            "Mine"
        );
        fs::write(&file, "name = 1").unwrap();
        assert!(load(dir.path(), "mine").unwrap().is_err());
        assert!(load(dir.path(), "../mine").is_none());
        fs::write(&file, [0xff, 0xfe]).unwrap();
        assert!(load(dir.path(), "mine").unwrap().is_err());
    }
}
