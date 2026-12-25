//! The sites Laravel Herd serves on Windows, from its own configuration ([ADR 0101] §1).
//!
//! Only read, and only what its documentation places there: `config\valet\config.json` (the TLD
//! and the parked folders), `config\valet\Sites` (a symlink or junction for each linked site),
//! `config\valet\Nginx` (a file for each site with HTTPS, a PHP version or a proxy of its own)
//! and `config\config.json` (the global PHP). Certificates and their keys are never opened.
//!
//! What isn't there, or isn't written as this knows it, is left out and said in
//! [`Herd::problems`], or as [`Php::Unknown`]: never guessed at.
//!
//! [ADR 0101]: ../../../docs/adr/0101-moving-sites-from-herd.md

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Everything Herd serves, as far as Kiln can read it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Herd {
    /// Without its dot: `test`.
    pub tld: String,
    /// The parked folders in Herd's order, without the one it keeps its links in. One may be gone.
    pub parked: Vec<PathBuf>,
    /// Every folder it serves, by name: parked projects and links.
    pub sites: Vec<Site>,
    pub proxies: Vec<Proxy>,
    /// Names Herd still has something for, and no folder: the name and what is missing.
    pub gone: Vec<(String, String)>,
    /// The PHP of every site without one of its own, e.g. `8.4`.
    pub php: Option<String>,
    /// What Kiln couldn't read, in words.
    pub problems: Vec<String>,
}

/// A folder Herd serves under a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    /// Without the TLD: `shop`, `api.shop`.
    pub name: String,
    /// In full, with links followed.
    pub folder: PathBuf,
    /// A name given to the folder, rather than the folder's own in a parked one.
    pub linked: bool,
    pub https: bool,
    pub php: Php,
}

/// The PHP version of a site.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Php {
    /// Herd's global one.
    #[default]
    Global,
    /// One of its own, e.g. `8.2`.
    Own(String),
    /// Its file isn't written as Kiln knows it, so it may have one of its own.
    Unknown,
}

/// A name Herd sends to another server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proxy {
    pub name: String,
    /// Where to, as Herd wrote it. More than one when the file was changed by hand.
    pub targets: Vec<String>,
    pub https: bool,
}

/// Herd's folder in the user's profile, `%USERPROFILE%\.config\herd`, if it is there.
#[must_use]
pub fn folder_here() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    let home = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty())?;
    Some(PathBuf::from(home).join(".config").join("herd")).filter(|dir| dir.is_dir())
}

/// Reads Herd's sites from its folder (see [`folder_here`]).
///
/// # Errors
/// Its list of parked folders isn't there or can't be read: without it nothing is known.
pub fn read(folder: &Path) -> Result<Herd, String> {
    let valet = folder.join("config").join("valet");
    let config = json(&valet.join("config.json"))?;
    let mut herd = Herd {
        tld: config["tld"]
            .as_str()
            .map(|t| t.trim_matches('.').to_ascii_lowercase())
            .unwrap_or_default(),
        ..Herd::default()
    };
    if herd.tld.is_empty() {
        "test".clone_into(&mut herd.tld);
        herd.problems
            .push("Herd's configuration doesn't say how its names end: taken as .test".to_owned());
    }
    match json(&folder.join("config").join("config.json")) {
        Ok(app) => herd.php = app["activeVersion"].as_str().and_then(version),
        Err(e) => herd.problems.push(e),
    }
    if herd.php.is_none() {
        herd.problems
            .push("which PHP version Herd's sites run on isn't known".to_owned());
    }
    if !config["paths"].is_array() {
        herd.problems
            .push("Herd's configuration names no parked folders".to_owned());
    }
    let paths: Vec<PathBuf> = config["paths"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p.as_str().filter(|p| !p.is_empty()).map(PathBuf::from))
        .collect();

    // Herd looks for a name in its folders in this order, and the first that has it wins.
    let links = valet.join("Sites");
    let mut sites = BTreeMap::new();
    if !paths.iter().any(|p| same_folder(p, &links)) {
        herd.folder(&links, true, &mut sites);
    }
    for path in &paths {
        let of_links = same_folder(path, &links);
        if !of_links {
            let path = full(path).unwrap_or_else(|_| path.clone());
            if herd.parked.contains(&path) {
                continue; // twice in the list, written in two ways
            }
            herd.parked.push(path);
        }
        herd.folder(path, of_links, &mut sites);
    }
    // A name whose first folder is gone may be another folder's.
    let (found, gone): (Vec<_>, Vec<_>) = std::mem::take(&mut herd.gone)
        .into_iter()
        .partition(|(name, _)| sites.contains_key(name));
    herd.gone = gone;
    for (name, why) in found {
        herd.problems.push(format!(
            "Herd has two folders for {name}.{}, and one isn't there: {why}",
            herd.tld
        ));
    }
    herd.files(&valet.join("Nginx"), &mut sites);
    herd.sites = sites.into_values().collect();
    Ok(herd)
}

impl Herd {
    /// The sites one of Herd's folders has. In the folder of its links, only links count.
    fn folder(&mut self, folder: &Path, of_links: bool, sites: &mut BTreeMap<String, Site>) {
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries,
            // A parked one that is gone is for the reader of `parked` to say.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => {
                self.problems
                    .push(format!("{} can't be read: {e}", folder.display()));
                return;
            }
        };
        let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let file = entry.file_name();
            let Some(name) = file.to_str().map(str::to_lowercase) else {
                self.problems.push(format!(
                    "{} has a name Kiln can't read",
                    entry.path().display()
                ));
                continue;
            };
            // `is_symlink` is true for junctions too.
            if name.starts_with('.') || !(kind.is_dir() || kind.is_symlink()) {
                continue;
            }
            if of_links && !kind.is_symlink() {
                self.problems.push(format!(
                    "{} is a folder among Herd's links, not a link: left out",
                    entry.path().display()
                ));
                continue;
            }
            if let Some(first) = sites.get(&name) {
                if kind.is_symlink() {
                    self.problems.push(format!(
                        "Herd serves {name}.{} from {}, so its link {} isn't used",
                        self.tld,
                        first.folder.display(),
                        entry.path().display()
                    ));
                }
                continue;
            }
            match full(&entry.path()) {
                Ok(target) if target.is_dir() => {
                    let site = Site {
                        name: name.clone(),
                        folder: target,
                        linked: kind.is_symlink(),
                        https: false,
                        php: Php::Global,
                    };
                    sites.insert(name, site);
                }
                // A link to a file is no site.
                Ok(_) => {}
                Err(e) => {
                    let to = std::fs::read_link(entry.path())
                        .map_or(entry.path(), |to| without_prefix(&to));
                    self.gone.push((
                        name,
                        format!("its folder {} {}", to.display(), why_not(&to, &e)),
                    ));
                }
            }
        }
    }

    /// What the web server files of single sites add: HTTPS, a PHP version, or a proxy.
    fn files(&mut self, folder: &Path, sites: &mut BTreeMap<String, Site>) {
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(e) => {
                self.problems.push(format!(
                    "which sites have HTTPS, a PHP version of their own or a proxy isn't known: {} {}",
                    folder.display(),
                    why_not(folder, &e)
                ));
                return;
            }
        };
        let mut files: Vec<_> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
        files.sort();
        for path in files {
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let host = name.to_ascii_lowercase();
            let Some(host) = host.strip_suffix(".conf") else {
                continue;
            };
            let Some(name) = host.strip_suffix(&format!(".{}", self.tld)) else {
                self.problems.push(format!(
                    "Herd has settings for {host}, which isn't under .{}: left out",
                    self.tld
                ));
                continue;
            };
            let file = match std::fs::read(&path) {
                Ok(bytes) => site_file(&String::from_utf8_lossy(&bytes)),
                Err(e) => {
                    self.problems.push(format!(
                        "{} can't be read, so whether {host} has HTTPS or a PHP version of its own isn't known: {e}",
                        path.display()
                    ));
                    continue;
                }
            };
            if !file.proxy.is_empty() {
                // Herd sends the name on, whether or not a folder has it too.
                sites.remove(name);
                self.gone.retain(|(gone, _)| gone != name);
                self.proxies.push(Proxy {
                    name: name.to_owned(),
                    targets: file.proxy,
                    https: file.https,
                });
                continue;
            }
            if !sites.contains_key(name) {
                // `herd secure api.shop` with only a `shop`: Herd opens it from shop's folder.
                let parent =
                    std::iter::successors(name.split_once('.'), |(_, rest)| rest.split_once('.'))
                        .find_map(|(_, parent)| sites.get(parent));
                let Some(parent) = parent else {
                    if !self.gone.iter().any(|(gone, _)| gone == name) {
                        self.gone.push((
                            name.to_owned(),
                            "Herd has settings for it, but no folder of that name".to_owned(),
                        ));
                    }
                    continue;
                };
                let site = Site {
                    name: name.to_owned(),
                    folder: parent.folder.clone(),
                    linked: true,
                    https: false,
                    php: Php::Global,
                };
                sites.insert(name.to_owned(), site);
            }
            if let Some(site) = sites.get_mut(name) {
                site.https = file.https;
                site.php = file.php;
            }
        }
    }
}

/// What one site's web server file says.
#[derive(Debug, Default, PartialEq, Eq)]
struct SiteFile {
    https: bool,
    proxy: Vec<String>,
    php: Php,
}

/// The line that names a site's own PHP version on top of its file, in Valet and Herd for macOS.
const OWN_PHP: &str = "ISOLATED_PHP_VERSION=";
/// Where PHP requests go: this for the global version, with `_82` after it for PHP 8.2.
const SOCKET: &str = "$herd_sock";

fn site_file(text: &str) -> SiteFile {
    let mut file = SiteFile::default();
    let marked = text
        .lines()
        .filter_map(|l| l.trim().strip_prefix('#')?.trim().strip_prefix(OWN_PHP))
        .map(|value| version(value).map_or(Php::Unknown, Php::Own))
        .next();
    let mut sockets: Vec<Php> = Vec::new();
    for statement in statements(text) {
        let [directive, value, ..] = statement.as_slice() else {
            continue;
        };
        match directive.as_str() {
            "listen" => file.https |= value.rsplit(':').next() == Some("443"),
            "proxy_pass" if !file.proxy.contains(value) => file.proxy.push(value.clone()),
            "fastcgi_pass" => {
                let php = match value.strip_prefix(SOCKET) {
                    Some("") => Php::Global,
                    Some(rest) => rest
                        .strip_prefix('_')
                        .and_then(version)
                        .map_or(Php::Unknown, Php::Own),
                    None => Php::Unknown,
                };
                if !sockets.contains(&php) {
                    sockets.push(php);
                }
            }
            _ => {}
        }
    }
    // A file with no word of PHP isn't one Kiln knows, unless it is a proxy's.
    file.php = marked.unwrap_or(match sockets.as_slice() {
        [one] => one.clone(),
        _ => Php::Unknown,
    });
    if !sockets.is_empty() {
        // A site of PHP that sends some paths on (Reverb, Vite) is still a site.
        file.proxy.clear();
    }
    file
}

/// The words of each statement in an nginx file: what `;`, `{` or `}` ends, on however many lines.
fn statements(text: &str) -> Vec<Vec<String>> {
    let mut all = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let (mut quote, mut comment) = (None, false);
    // The last statement ends with the text, whatever it is in.
    for c in text.chars().chain(['\n', ';']) {
        if comment {
            comment = c != '\n';
            continue;
        }
        match (quote, c) {
            (Some(end), c) if c == end => quote = None,
            (None, '"' | '\'') if word.is_empty() => quote = Some(c),
            (None, '#') if word.is_empty() => comment = true,
            (None, ';' | '{' | '}') => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                if !words.is_empty() {
                    all.push(std::mem::take(&mut words));
                }
            }
            (None, c) if c.is_whitespace() => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            _ => word.push(c),
        }
    }
    all
}

/// `8.2`, `82`, `php82` or `php@8.2` as `8.2`; a patch version keeps only its line.
fn version(text: &str) -> Option<String> {
    let text = text
        .trim()
        .trim_start_matches("php")
        .trim_start_matches('@');
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    let mut parts = text.split('.');
    match (parts.next()?, parts.next()) {
        (major, Some(minor)) if digits(major) && digits(minor) => Some(format!("{major}.{minor}")),
        // Two or three digits: PHP's majors have one.
        (both, None) if digits(both) && both.len() > 1 => {
            Some(format!("{}.{}", &both[..1], &both[1..]))
        }
        _ => None,
    }
}

fn json(file: &Path) -> Result<serde_json::Value, String> {
    let text = std::fs::read_to_string(file)
        .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("{} isn't written as Kiln knows it: {e}", file.display()))
}

/// Why a folder can't be used, for after its path. A drive that isn't there now may come back.
#[must_use]
pub fn why_not(folder: &Path, error: &std::io::Error) -> String {
    if error.kind() != std::io::ErrorKind::NotFound {
        return format!("can't be read: {error}");
    }
    match folder.ancestors().last() {
        Some(root) if root.has_root() && !root.exists() => {
            format!("can't be read: {} isn't there now", root.display())
        }
        _ => "is gone".to_owned(),
    }
}

/// The folder itself, links followed, as people write it: without Windows' `\\?\`.
fn full(path: &Path) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(path).map(|p| without_prefix(&p))
}

fn without_prefix(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with(r"UNC\") => PathBuf::from(rest),
        _ => path.to_owned(),
    }
}

fn same_folder(a: &Path, b: &Path) -> bool {
    match (full(a), full(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up Herd folder with nothing in it but its configuration.
    fn herd(dir: &Path, paths: &[PathBuf]) -> PathBuf {
        let folder = dir.join("herd");
        let valet = folder.join("config").join("valet");
        std::fs::create_dir_all(valet.join("Sites")).unwrap();
        std::fs::create_dir_all(valet.join("Nginx")).unwrap();
        let config = serde_json::json!({"tld": "test", "paths": paths});
        std::fs::write(valet.join("config.json"), config.to_string()).unwrap();
        folder
    }

    fn file(folder: &Path, host: &str, text: &str) {
        let nginx = folder.join("config").join("valet").join("Nginx");
        std::fs::write(nginx.join(format!("{host}.conf")), text).unwrap();
    }

    fn link(at: &Path, to: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, at).unwrap();
        #[cfg(windows)]
        assert!(
            std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(at)
                .arg(to)
                .output()
                .unwrap()
                .status
                .success()
        );
    }

    fn site<'a>(herd: &'a Herd, name: &str) -> &'a Site {
        herd.sites.iter().find(|s| s.name == name).unwrap()
    }

    const SECURED: &str = "server {\n listen 127.0.0.1:80;\n return 301 https://$host$request_uri;\n}\n\
        server {\n listen 127.0.0.1:443 ssl;\n location ~ \\.php {\n  fastcgi_pass $herd_sock;\n }\n}\n";

    #[test]
    fn parked_folders_links_and_their_settings_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let code = dir.path().join("Code");
        let far = dir.path().join("elsewhere").join("shop");
        for folder in [code.join("Blog"), code.join(".git"), far.clone()] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(code.join("notes.txt"), "").unwrap();
        let gone = dir.path().join("gone");
        let folder = herd(dir.path(), &[]);
        let links = folder.join("config").join("valet").join("Sites");
        // Its own folder of links is in the list, as Herd writes it.
        herd(dir.path(), &[links.clone(), code.clone(), gone.clone()]);
        link(&links.join("api.shop"), &far);
        std::fs::create_dir(&gone).unwrap();
        link(&links.join("lost"), &gone);
        std::fs::remove_dir(&gone).unwrap();
        std::fs::write(
            folder.join("config").join("config.json"),
            r#"{"activeVersion": "8.4"}"#,
        )
        .unwrap();
        file(&folder, "blog.test", SECURED);
        file(&folder, "admin.blog.test", SECURED);
        file(&folder, "old.test", SECURED);
        file(&folder, "blog.dev", SECURED);

        let read = read(&folder).unwrap();
        assert_eq!(
            (read.tld.as_str(), read.php.as_deref()),
            ("test", Some("8.4"))
        );
        assert_eq!(read.parked, [full(&code).unwrap(), gone]);
        let names: Vec<_> = read.sites.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["admin.blog", "api.shop", "blog"]);
        let blog = site(&read, "blog");
        assert!(blog.https && !blog.linked);
        assert_eq!(site(&read, "admin.blog").folder, blog.folder);
        let api = site(&read, "api.shop");
        assert!(api.linked && !api.https);
        assert_eq!(api.folder, full(&far).unwrap());
        let gone: Vec<_> = read.gone.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(gone, ["lost", "old"]);
        assert!(read.gone[0].1.contains("is gone"), "{:?}", read.gone);
        assert_eq!(read.problems.len(), 1, "{:?}", read.problems);
        assert!(read.problems[0].contains("blog.dev"));
    }

    #[test]
    fn the_first_of_herds_folders_with_a_name_has_it() {
        let dir = tempfile::tempdir().unwrap();
        let (code, other) = (dir.path().join("Code"), dir.path().join("Other"));
        std::fs::create_dir_all(code.join("shop")).unwrap();
        std::fs::create_dir_all(other.join("shop")).unwrap();
        std::fs::create_dir_all(other.join("app")).unwrap();
        // A link in a parked folder is a site too.
        link(&code.join("alias"), &other.join("app"));
        let folder = herd(dir.path(), &[]);
        let links = folder.join("config").join("valet").join("Sites");
        link(&links.join("shop"), &other.join("shop"));

        // Not in the list: Herd's links come first.
        herd(dir.path(), std::slice::from_ref(&code));
        let first = read(&folder).unwrap();
        assert_eq!(
            site(&first, "shop").folder,
            full(&other.join("shop")).unwrap()
        );
        assert!(site(&first, "alias").linked);
        assert!(!first.problems.iter().any(|p| p.contains("isn't used")));

        // After the parked folder, whose own shop wins.
        herd(dir.path(), &[code.clone(), links]);
        let second = read(&folder).unwrap();
        assert_eq!(
            site(&second, "shop").folder,
            full(&code.join("shop")).unwrap()
        );
        assert!(second.problems.iter().any(|p| p.contains("isn't used")));
    }

    #[test]
    fn a_folder_twice_in_the_list_or_gone_from_one_of_two_is_one_site() {
        let dir = tempfile::tempdir().unwrap();
        let code = dir.path().join("Code");
        std::fs::create_dir_all(code.join("shop")).unwrap();
        let again = dir.path().join("again");
        link(&again, &code);
        let folder = herd(dir.path(), &[]);
        let links = folder.join("config").join("valet").join("Sites");
        let gone = dir.path().join("gone");
        std::fs::create_dir(&gone).unwrap();
        link(&links.join("shop"), &gone);
        std::fs::remove_dir(&gone).unwrap();
        herd(dir.path(), &[links, code.clone(), again]);
        let read = read(&folder).unwrap();
        assert_eq!(read.parked, [full(&code).unwrap()]);
        assert_eq!((read.sites.len(), read.gone.len()), (1, 0));
        assert!(
            read.problems
                .iter()
                .any(|p| p.contains("two folders for shop.test"))
        );
    }

    #[test]
    fn a_drive_that_isnt_there_isnt_a_folder_that_is_gone() {
        let missing = std::io::Error::from(std::io::ErrorKind::NotFound);
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(why_not(&dir.path().join("x"), &missing), "is gone");
        #[cfg(windows)]
        if let Some(free) = ('D'..='Z')
            .rev()
            .find(|d| !Path::new(&format!("{d}:/")).exists())
        {
            let why = why_not(Path::new(&format!("{free}:/code/shop")), &missing);
            assert!(why.contains("isn't there now"), "{why}");
        }
    }

    #[test]
    fn a_proxy_is_told_from_a_site_that_sends_some_paths_on() {
        let dir = tempfile::tempdir().unwrap();
        let code = dir.path().join("Code");
        std::fs::create_dir_all(code.join("vite")).unwrap();
        std::fs::create_dir_all(code.join("chat")).unwrap();
        let folder = herd(dir.path(), &[code]);
        file(
            &folder,
            "vite.test",
            "# valet stub: proxy.valet.conf\n\nserver {\n #listen 127.0.0.1:443;\n listen 127.0.0.1:80;\n location / {\n  proxy_pass http://localhost:5173;\n }\n}\n\
             server {\n listen 127.0.0.1:60;\n location / {\n  proxy_pass http://localhost:5173;\n }\n}\n",
        );
        file(
            &folder,
            "chat.test",
            &format!("{SECURED}location /app {{\n proxy_pass http://127.0.0.1:8080;\n}}\n"),
        );
        let read = read(&folder).unwrap();
        assert_eq!(
            read.proxies,
            [Proxy {
                name: "vite".into(),
                targets: vec!["http://localhost:5173".into()],
                https: false,
            }]
        );
        let names: Vec<_> = read.sites.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["chat"], "the proxy has vite's name");
        assert!(site(&read, "chat").https);
    }

    #[test]
    fn a_php_version_of_its_own_is_read_or_said_to_be_unknown() {
        let php = |text: &str| site_file(text).php;
        assert_eq!(php(SECURED), Php::Global);
        assert_eq!(
            php("fastcgi_pass \"$herd_sock_74\";"),
            Php::Own("7.4".into())
        );
        assert_eq!(
            php("# ISOLATED_PHP_VERSION=8.3\nserver {\n fastcgi_pass $herd_sock;\n}"),
            Php::Own("8.3".into())
        );
        assert_eq!(
            php("# ISOLATED_PHP_VERSION=php@8.1\n"),
            Php::Own("8.1".into())
        );
        assert_eq!(php("fastcgi_pass 127.0.0.1:9083;"), Php::Unknown);
        assert_eq!(php("fastcgi_pass $herd_sock_next;"), Php::Unknown);
        assert_eq!(
            php("fastcgi_pass $herd_sock_82;\nfastcgi_pass $herd_sock;"),
            Php::Unknown,
            "two answers are none"
        );
        // However it is broken into lines; a comment and a quoted `;` end nothing.
        assert_eq!(
            php("location ~ \\.php$ { fastcgi_pass $herd_sock_82; } # fastcgi_pass $herd_sock;"),
            Php::Own("8.2".into())
        );
        let one_line = site_file(
            "server { listen 443 ssl; add_header X \"a;b\"; location / { proxy_pass http://localhost:5173; } }",
        );
        assert_eq!(one_line.proxy, ["http://localhost:5173"]);
        assert!(one_line.https);
        assert_eq!(php("server {\n listen 80;\n}"), Php::Unknown);
        assert_eq!(version("810"), Some("8.10".into()));
        assert_eq!(version("8.4.27"), Some("8.4".into()));
        assert_eq!(version("8"), None);
        assert_eq!(version("next"), None);
    }

    #[test]
    fn whats_missing_is_no_error_but_without_its_configuration_nothing_is_known() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read(dir.path()).is_err());
        let valet = dir.path().join("config").join("valet");
        std::fs::create_dir_all(&valet).unwrap();
        std::fs::write(valet.join("config.json"), "\u{feff}{}").unwrap();
        let empty = read(dir.path()).unwrap();
        assert_eq!((empty.tld.as_str(), empty.php), ("test", None));
        assert!(empty.sites.is_empty() && empty.parked.is_empty());
        // The TLD, the app's own file, its PHP, the parked folders and the sites' files.
        assert_eq!(empty.problems.len(), 5, "{:?}", empty.problems);
        std::fs::write(valet.join("config.json"), "not json").unwrap();
        assert!(read(dir.path()).unwrap_err().contains("config.json"));
    }
}
