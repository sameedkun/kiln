//! Copying `MongoDB` databases ([ADR 0113]) with its own `mongodump` and `mongorestore`, which
//! write and read documents as the server has them, byte for byte. The shell Kiln has for
//! `MongoDB` can't do that: a whole number read by it may come back as another kind of number.
//!
//! Here is what runs those programs, and what a dump holds, so that a copy can be dumped again and
//! compared. The password goes to them on their standard input, or to the shell through the
//! environment, never on a command line, which every program on the PC can read, nor in a file.
//!
//! [ADR 0113]: ../../../docs/adr/0113-redis-mongodb-and-sqlite.md

use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use kiln_migrate::contents::Rows;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{Auth, EXE_SUFFIX, InstanceDirs, Launch, Release, release_folder};

/// `MongoDB`'s Database Tools (Apache-2.0), pinned from the SHA-256 in `MongoDB`'s release feed
/// (`downloads.mongodb.org/tools/db/release.json`). They aren't in the server's archive, and are
/// only downloaded for the first copy.
pub const TOOLS: Release = Release {
    version: "100.20.1",
    os: "windows",
    arch: "x86_64",
    archive: "mongodb-database-tools-windows-x86_64-100.20.1.zip",
    url: "https://fastdl.mongodb.org/tools/db/mongodb-database-tools-windows-x86_64-100.20.1.zip",
    sha256: "5a1a8aa2c87ca0685ffdcad403601b110d495d44afe579473b8f75ec46621c80",
    executable: "bin/mongodump.exe",
    tree: Some("mongodb-database-tools-windows-x86_64-100.20.1"),
};

/// `MongoDB`'s own databases: never listed, copied into or dropped.
const ITS_OWN: [&str; 3] = ["admin", "config", "local"];

/// Whether `database` is one of `MongoDB`'s own, in any capitals.
#[must_use]
pub fn is_its_own(database: &str) -> bool {
    ITS_OWN.iter().any(|own| own.eq_ignore_ascii_case(database))
}

/// The oldest server these tools read.
pub const OLDEST: (u32, u32) = (4, 2);

/// Where the tools are unpacked, each version in a folder of its own.
#[must_use]
pub fn tools_folder(services: &Path) -> PathBuf {
    services.join("bin").join("mongodb-tools")
}

fn tool(services: &Path, name: &str) -> PathBuf {
    release_folder(&tools_folder(services), &TOOLS)
        .join("bin")
        .join(format!("{name}{EXE_SUFFIX}"))
}

/// Whether both tools are there.
#[must_use]
pub fn installed(services: &Path) -> bool {
    ["mongodump", "mongorestore"]
        .iter()
        .all(|name| tool(services, name).is_file())
}

/// `text` as a part of an address: everything but letters and digits as `%XX`.
fn escaped(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// The address of the server on `port` of this PC, with its login. `directConnection`: a container
/// may be a replica set of one, whose member has a name only the container knows.
#[must_use]
pub fn address(port: u16, auth: Option<&Auth>) -> String {
    address_with(port, &login(auth))
}

/// The same without the password, for a command line: the tools then read that from their standard
/// input, a line of its own.
#[must_use]
pub fn open_address(port: u16, auth: Option<&Auth>) -> String {
    let user = auth.filter(|a| !a.user.is_empty());
    address_with(
        port,
        &user.map_or_else(String::new, |a| format!("{}@", escaped(&a.user))),
    )
}

fn address_with(port: u16, login: &str) -> String {
    let admin = if login.is_empty() {
        ""
    } else {
        "&authSource=admin"
    };
    format!("mongodb://{login}127.0.0.1:{port}/?directConnection=true{admin}")
}

/// `user:password@`, or nothing for a server without a login.
#[must_use]
pub fn login(auth: Option<&Auth>) -> String {
    match auth {
        Some(a) if !a.user.is_empty() => {
            format!("{}:{}@", escaped(&a.user), escaped(&a.password))
        }
        _ => String::new(),
    }
}

const ADDRESS: &str = "KILN_MONGODB_ADDRESS";
const DATABASE: &str = "KILN_MONGODB_DATABASE";

/// The variable with what a database held when it was looked at, [`held`].
const HELD: &str = "KILN_MONGODB_HELD";

/// What a line of the shell's output begins with that is an answer.
const ANSWER: &str = "kiln:";

/// The shell running `script`, in which `server` is the connection and `database` a name.
fn shell(dirs: &InstanceDirs, address: &str, database: &str, script: &str) -> Launch {
    // Beside the shell itself: a server Kiln doesn't run has no folder here.
    let home = dirs.bin.join("shell-home").to_string_lossy().into_owned();
    let mut env = BTreeMap::from([
        ("APPDATA".to_owned(), home.clone()),
        ("LOCALAPPDATA".to_owned(), home),
    ]);
    env.insert(ADDRESS.to_owned(), address.to_owned());
    env.insert(DATABASE.to_owned(), database.to_owned());
    Launch {
        program: crate::mongodb::mongosh(&dirs.bin),
        args: vec![
            "--nodb".to_owned(),
            "--quiet".to_owned(),
            "--norc".to_owned(),
            "--eval".to_owned(),
            format!(
                "const server = connect(process.env.{ADDRESS}); const database = process.env.{DATABASE}; {script}"
            ),
        ],
        env,
        cwd: None,
        stop_command: None,
    }
}

const LOOK: &str = "\
const own = ['admin', 'config', 'local']; \
const admin = server.getSiblingDB('admin'); \
let hello; \
try { hello = admin.runCommand({ hello: 1 }); } catch { hello = admin.runCommand({ isMaster: 1 }); } \
let run = JSON.stringify(hello.topologyVersion?.processId); \
if (!run) { const s = admin.runCommand({ serverStatus: 1 }); run = s.host + ' ' + s.pid; } \
const about = { \
  run, \
  version: admin.runCommand({ buildInfo: 1 }).version, \
  router: hello.msg === 'isdbgrid', \
  databases: admin.runCommand({ listDatabases: 1 }).databases.filter((d) => !own.includes(d.name)).map((d) => ({ \
    name: d.name, \
    bytes: Number(d.sizeOnDisk), \
    collections: server.getSiblingDB(d.name).getCollectionInfos({}, { nameOnly: true }).map((c) => c.name).filter((n) => !n.startsWith('system.')), \
  })), \
}; \
print('kiln:' + JSON.stringify(about));";

/// What a database has, as one word: each collection, and how many documents are in it.
const COUNT: &str = "\
const held = () => { \
  const all = server.getSiblingDB(database); \
  const each = all.getCollectionInfos({}).filter((c) => !c.name.startsWith('system.')).map((c) => { \
    const one = all.getCollection(c.name); \
    let count = 0; \
    if (c.type === 'timeseries') { count = one.countDocuments({}); } \
    else if (c.type !== 'view') { count = one.estimatedDocumentCount(); } \
    return JSON.stringify([c.name, c.type, count]); \
  }); \
  return require('crypto').createHash('sha256').update(each.sort().join()).digest('hex'); \
}; ";

const SAY_HELD: &str = "print('kiln:' + JSON.stringify({ held: held() }));";

/// Only what still is as it was looked at, in one go: what an app writes until then is counted.
const DROP: &str = "\
const same = held() === process.env.KILN_MONGODB_HELD; \
const ok = same ? server.getSiblingDB(database).dropDatabase().ok : 1; \
print('kiln:' + JSON.stringify({ ok, same }));";

/// The shell asked what a server is and what it has; [`read_look`] reads its output.
#[must_use]
pub fn look(dirs: &InstanceDirs, address: &str) -> Launch {
    shell(dirs, address, "", LOOK)
}

/// The shell asked how much `database` has, for [`drop_database`]; [`read_held`] reads its output.
#[must_use]
pub fn held(dirs: &InstanceDirs, address: &str, database: &str) -> Launch {
    shell(dirs, address, database, &format!("{COUNT}{SAY_HELD}"))
}

/// # Errors
/// The shell's output doesn't say.
pub fn read_held(output: &str) -> Result<String, String> {
    answer(output)
        .and_then(|a| Some(a["held"].as_str()?.to_owned()))
        .ok_or_else(|| "it didn't say what it has".to_owned())
}

/// The shell dropping `database`, if it has as much as it `held`; [`dropped`] reads its output.
///
/// # Errors
/// It is one of `MongoDB`'s own.
pub fn drop_database(
    dirs: &InstanceDirs,
    address: &str,
    database: &str,
    held: &str,
) -> Result<Launch, String> {
    if is_its_own(database) {
        return Err(format!("{database} is MongoDB's own"));
    }
    let mut launch = shell(dirs, address, database, &format!("{COUNT}{DROP}"));
    launch.env.insert(HELD.to_owned(), held.to_owned());
    Ok(launch)
}

/// A database, by what the server lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub bytes: u64,
    /// Its collections, views and time series.
    pub collections: Vec<String>,
}

/// A server, by what it says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    pub version: String,
    /// What tells this run of the server from every other one.
    pub run: String,
    /// It leads to the parts of a cluster and has no data itself.
    pub router: bool,
    pub databases: Vec<Listed>,
}

impl Look {
    /// The version's first two numbers.
    #[must_use]
    pub fn number(&self) -> Option<(u32, u32)> {
        let mut parts = self.version.split('.').map(str::parse);
        Some((parts.next()?.ok()?, parts.next()?.ok()?))
    }

    /// The database called `name`; the server doesn't tell `Shop` from `shop`.
    #[must_use]
    pub fn has(&self, name: &str) -> Option<&Listed> {
        self.databases
            .iter()
            .find(|d| d.name.eq_ignore_ascii_case(name))
    }
}

/// The answer in the shell's output.
fn answer(output: &str) -> Option<Value> {
    let line = output
        .lines()
        .find_map(|l| l.trim_end().strip_prefix(ANSWER))?;
    serde_json::from_str(line).ok()
}

/// # Errors
/// The shell's output has no answer in it, or part of one: nothing is guessed.
pub fn read_look(output: &str) -> Result<Look, String> {
    let read = || -> Option<Look> {
        let v = answer(output)?;
        Some(Look {
            version: v["version"].as_str()?.to_owned(),
            run: v["run"].as_str().filter(|r| !r.is_empty())?.to_owned(),
            router: v["router"].as_bool()?,
            databases: v["databases"]
                .as_array()?
                .iter()
                .map(|d| {
                    let collections = d["collections"].as_array()?;
                    Some(Listed {
                        name: d["name"].as_str()?.to_owned(),
                        bytes: d["bytes"].as_u64()?,
                        collections: collections
                            .iter()
                            .map(|c| Some(c.as_str()?.to_owned()))
                            .collect::<Option<_>>()?,
                    })
                })
                .collect::<Option<_>>()?,
        })
    };
    read().ok_or_else(|| "it didn't say what it has".to_owned())
}

/// Whether the shell dropped the database: false when it had something else by then, and stays.
///
/// # Errors
/// It didn't say either.
pub fn dropped(output: &str) -> Result<bool, String> {
    let said = answer(output).unwrap_or_default();
    match (said["ok"].as_f64(), said["same"].as_bool()) {
        (Some(1.0), Some(same)) => Ok(same),
        _ => Err("the server didn't say that it is gone".to_owned()),
    }
}

/// Why Kiln can't name `database` to the tools, which read `*` and `\` as patterns.
///
/// # Errors
/// Why not.
pub fn check_source_name(database: &str) -> Result<(), String> {
    let odd = |c: char| matches!(c, '*' | '\\' | '$' | '/' | '"') || c.is_control();
    if database.is_empty() || database.starts_with('-') || database.contains(odd) {
        return Err(format!("Kiln can't copy a database called {database:?}"));
    }
    Ok(())
}

/// `mongodump` writing `database` into the folder `into`, from the server at an [`open_address`].
#[must_use]
pub fn dump(services: &Path, address: &str, database: &str, into: &Path) -> Launch {
    run(
        tool(services, "mongodump"),
        vec![
            format!("--uri={address}"),
            format!("--db={database}"),
            format!("--out={}", into.display()),
        ],
    )
}

/// `mongorestore` loading `database` from the folder `from` as `to`, which mustn't be there: it
/// stops at the first document that is refused, and replaces nothing.
#[must_use]
pub fn restore(services: &Path, address: &str, from: &Path, database: &str, to: &str) -> Launch {
    run(
        tool(services, "mongorestore"),
        vec![
            format!("--uri={address}"),
            "--stopOnError".to_owned(),
            // A document can be older than its collection's rule. Both are compared after.
            "--bypassDocumentValidation".to_owned(),
            "--objcheck".to_owned(),
            format!("--nsInclude={database}.*"),
            format!("--nsFrom={database}.*"),
            format!("--nsTo={to}.*"),
            format!("--dir={}", from.display()),
        ],
    )
}

fn run(program: PathBuf, args: Vec<String>) -> Launch {
    Launch {
        program,
        args,
        env: BTreeMap::new(),
        cwd: None,
        stop_command: None,
    }
}

/// A collection, view or time series in a dump.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    pub documents: Rows,
    /// Its options and indexes, as the dump writes them, without what is each server's own.
    pub made: Value,
}

impl Collection {
    /// Whether an index of it deletes documents once they are old.
    fn forgets(&self) -> bool {
        self.made["indexes"]
            .as_array()
            .is_some_and(|all| all.iter().any(|i| !i["expireAfterSeconds"].is_null()))
    }
}

/// What a dump of one database holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Contents(pub BTreeMap<String, Collection>);

impl Contents {
    #[must_use]
    pub fn documents(&self) -> u64 {
        self.0.values().map(|c| c.documents.count).sum()
    }
}

/// How the file ends that says how a collection was made; its documents' ends with `.bson`.
const MADE: &str = ".metadata.json";

/// What a time series' documents are filed under by servers before version 9, which keep them in a
/// collection of this name; how it was made is filed under its own.
const BUCKETS: &str = "system.buckets.";

/// The file with the documents of the collection whose files are called `stem`; a view has none.
fn documents_of(folder: &Path, stem: &str) -> Option<PathBuf> {
    [format!("{stem}.bson"), format!("{BUCKETS}{stem}.bson")]
        .iter()
        .map(|name| folder.join(name))
        .find(|path| path.is_file())
}

/// Reads the folder `mongodump` wrote for `database` in `dump`: for each collection a file that
/// says how it was made, and one with its documents. `each` is told how many bytes were read, and
/// can end it.
///
/// # Errors
/// There is no such folder, or something in it isn't as the tool writes it.
pub fn read(
    dump: &Path,
    database: &str,
    each: &mut dyn FnMut(u64) -> Result<(), String>,
) -> Result<Contents, String> {
    let folder = dump.join(database);
    let cannot = |path: &Path, e: std::io::Error| format!("cannot read {}: {e}", path.display());
    let mut all = Contents::default();
    let mut documents = Vec::new();
    for entry in std::fs::read_dir(&folder).map_err(|e| cannot(&folder, e))? {
        let path = entry.map_err(|e| cannot(&folder, e))?.path();
        let file = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let Some(stem) = file.strip_suffix(MADE) {
            let text = std::fs::read_to_string(&path).map_err(|e| cannot(&path, e))?;
            let mut made: Value = serde_json::from_str(&text)
                .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            // In full, where a long name is cut off in the file's.
            let name = made["collectionName"].as_str().unwrap_or(stem).to_owned();
            tidy(&mut made);
            let rows = if let Some(of_it) = documents_of(&folder, stem) {
                let file = File::open(&of_it).map_err(|e| cannot(&of_it, e))?;
                read_documents(BufReader::with_capacity(1 << 20, file), each)
                    .map_err(|e| format!("cannot read {}: {e}", of_it.display()))?
            } else {
                Rows::default()
            };
            all.0.insert(
                name,
                Collection {
                    documents: rows,
                    made,
                },
            );
        } else if let Some(stem) = file.strip_suffix(".bson") {
            documents.push(stem.to_owned());
        }
    }
    // Each has the file beside it that was just read.
    for stem in documents {
        let own = stem.strip_prefix(BUCKETS).unwrap_or(&stem);
        if !folder.join(format!("{stem}{MADE}")).is_file()
            && !folder.join(format!("{own}{MADE}")).is_file()
        {
            return Err(format!("the dump has {stem}.bson without {stem}{MADE}"));
        }
    }
    Ok(all)
}

/// Leaves out what differs between two servers for the same collection: its number, and the order
/// its indexes are listed in.
fn tidy(made: &mut Value) {
    if let Some(map) = made.as_object_mut() {
        map.remove("uuid");
        map.remove("collectionName");
    }
    // Version 9 writes down that a time series' buckets are of a fixed length, which earlier ones do
    // without saying it. Nobody can set it.
    if let Some(series) = made
        .pointer_mut("/options/timeseries")
        .and_then(Value::as_object_mut)
    {
        series.remove("fixedBucketing");
    }
    if let Some(indexes) = made["indexes"].as_array_mut() {
        for index in indexes.iter_mut() {
            // Servers before 4.4 write the collection's full name into each.
            if let Some(map) = index.as_object_mut() {
                map.remove("ns");
            }
        }
        indexes.sort_by_key(|i| i["name"].as_str().unwrap_or_default().to_owned());
    }
}

fn read_documents(
    from: impl Read,
    each: &mut dyn FnMut(u64) -> Result<(), String>,
) -> Result<Rows, String> {
    let mut rows = Rows::default();
    each_document(from, &mut |document| {
        rows.add(document);
        each(document.len() as u64)
    })?;
    Ok(rows)
}

/// Goes through documents one after the other, each with its length in front.
fn each_document(
    mut from: impl Read,
    with: &mut dyn FnMut(&[u8]) -> Result<(), String>,
) -> Result<(), String> {
    /// More than the 16 MB a document may have, as a time series' buckets are a little bigger.
    const BIGGEST: u32 = 64 << 20;
    loop {
        let mut length = [0_u8; 4];
        let mut have = 0;
        while have < length.len() {
            match from.read(&mut length[have..]).map_err(|e| e.to_string())? {
                0 if have == 0 => return Ok(()),
                0 => return Err("it ends in the middle of a document".to_owned()),
                n => have += n,
            }
        }
        let size = u32::from_le_bytes(length);
        if !(5..=BIGGEST).contains(&size) {
            return Err("it isn't a list of documents".to_owned());
        }
        let mut document = length.to_vec();
        from.by_ref()
            .take(u64::from(size) - 4)
            .read_to_end(&mut document)
            .map_err(|e| e.to_string())?;
        if document.len() as u64 != u64::from(size) || document.last() != Some(&0) {
            return Err("it ends in the middle of a document".to_owned());
        }
        with(&document)?;
    }
}

/// How a copy differs from the dump it was loaded from, one line per difference. Empty when it
/// holds the same.
#[must_use]
pub fn differences(loaded: &Contents, copy: &Contents) -> Vec<String> {
    let mut out = Vec::new();
    for (name, was) in &loaded.0 {
        let Some(is) = copy.0.get(name) else {
            out.push(format!("the collection {name} is missing"));
            continue;
        };
        let (a, b) = (was.documents, is.documents);
        if b.count < a.count && was.forgets() {
            out.push(format!(
                "{name} has {} documents, not {}: an index of it deletes old ones, which it does in the copy too",
                b.count, a.count
            ));
        } else if a.count != b.count {
            out.push(format!("{name} has {} documents, not {}", b.count, a.count));
        } else if a.digest != b.digest {
            out.push(format!("{name}: some of its {} documents differ", a.count));
        }
        if was.made["options"] != is.made["options"] || was.made["type"] != is.made["type"] {
            out.push(format!("{name} has other options"));
        }
        if was.made["indexes"] != is.made["indexes"] {
            out.push(format!("{name} has other indexes"));
        }
    }
    for name in copy.0.keys().filter(|n| !loaded.0.contains_key(*n)) {
        out.push(format!(
            "the copy has a collection {name}, which wasn't loaded"
        ));
    }
    out
}

/// Whether the dump of `copy` in `now` has something that the dump of `database` in `loaded` hasn't:
/// a collection, or a document in one. For a copy that broke off, that is somebody else's.
///
/// # Errors
/// One of the two can't be read.
pub fn has_others(loaded: &Path, database: &str, now: &Path, copy: &str) -> Result<bool, String> {
    let (was, is) = (loaded.join(database), now.join(copy));
    let cannot = |path: &Path, e: std::io::Error| format!("cannot read {}: {e}", path.display());
    // The tool makes no folder for a database that isn't there.
    if !is.exists() {
        return Ok(false);
    }
    for entry in std::fs::read_dir(&is).map_err(|e| cannot(&is, e))? {
        let path = entry.map_err(|e| cannot(&is, e))?.path();
        let file = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let Some(stem) = file.strip_suffix(".bson") else {
            // How a collection was made: that there is one of that name is enough.
            if !was.join(&file).is_file() {
                return Ok(true);
            }
            continue;
        };
        let Some(of_it) = documents_of(&was, stem.strip_prefix(BUCKETS).unwrap_or(stem)) else {
            return Ok(true);
        };
        let each = |path: &Path, with: &mut dyn FnMut([u8; 32])| {
            let file = File::open(path).map_err(|e| cannot(path, e))?;
            each_document(BufReader::with_capacity(1 << 20, file), &mut |document| {
                with(Sha256::digest(document).into());
                Ok(())
            })
        };
        // Only the copy's are held, which is the smaller one: a part.
        let mut left = HashSet::new();
        each(&path, &mut |document| {
            left.insert(document);
        })?;
        each(&of_it, &mut |document| {
            left.remove(&document);
        })?;
        if !left.is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Collections the server listed that aren't in its dump: made or dropped meanwhile, or passed over
/// by the tool.
#[must_use]
pub fn unseen(listed: &[String], loaded: &Contents) -> Vec<String> {
    listed
        .iter()
        .filter(|name| !loaded.0.contains_key(*name))
        .map(|name| format!("the collection {name} isn't in the dump"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_is_part_of_the_address_whatever_is_in_it() {
        let auth = Auth {
            user: "app".into(),
            password: "p@ss:/w?&%é\"".into(),
        };
        assert_eq!(
            address(27018, Some(&auth)),
            "mongodb://app:p%40ss%3A%2Fw%3F%26%25%C3%A9%22@127.0.0.1:27018/?directConnection=true&authSource=admin"
        );
        assert_eq!(
            address(27018, None),
            "mongodb://127.0.0.1:27018/?directConnection=true"
        );
        assert_eq!(
            open_address(27018, Some(&auth)),
            "mongodb://app@127.0.0.1:27018/?directConnection=true&authSource=admin"
        );
    }

    #[test]
    fn no_command_line_has_the_address() {
        let dirs = InstanceDirs::new(Path::new("/k"), "mongodb", "9.0.4", "mongodb-9");
        let secret = "mongodb://app:secret@127.0.0.1:1/";
        for launch in [
            look(&dirs, secret),
            held(&dirs, secret, "shop"),
            drop_database(&dirs, secret, "shop", "1").unwrap(),
        ] {
            assert!(!launch.args.join(" ").contains("secret"));
            assert_eq!(launch.env[ADDRESS], secret);
        }
        for own in ["local", "admin", "Config"] {
            assert!(drop_database(&dirs, secret, own, "1").is_err(), "{own}");
        }
        assert!(!is_its_own("shop"));
    }

    #[test]
    fn what_a_server_has_is_read_whole_or_not_at_all() {
        let output = "Warning: something\nkiln:{\"run\":\"1\",\"version\":\"7.0.5\",\"router\":false,\"databases\":[{\"name\":\"shop\",\"bytes\":40960,\"collections\":[\"users\"]}]}\r\n";
        let look = read_look(output).unwrap();
        assert_eq!(look.number(), Some((7, 0)));
        assert_eq!(look.has("SHOP").unwrap().collections, ["users"]);
        assert!(look.has("shop2").is_none());
        for bad in [
            "",
            "kiln:{}",
            &output.replace("\"run\":\"1\"", "\"run\":\"\""),
            &output.replace("40960", "null"),
            &output.replace("\"users\"", "7"),
            &output[..60],
        ] {
            assert!(read_look(bad).is_err(), "{bad}");
        }
        assert_eq!(dropped("kiln:{\"ok\":1,\"same\":true}"), Ok(true));
        assert_eq!(dropped("kiln:{\"ok\":1,\"same\":false}"), Ok(false));
        for unclear in [
            "kiln:{\"ok\":0,\"same\":true}",
            "kiln:{\"ok\":1}",
            "kiln:{}",
            "",
        ] {
            assert!(dropped(unclear).is_err(), "{unclear}");
        }
    }

    #[test]
    fn names_the_tools_would_read_as_patterns_are_refused() {
        for fine in ["shop", "my-blog", "café"] {
            assert_eq!(check_source_name(fine), Ok(()));
        }
        for bad in ["", "-x", "a*", "a\\b", "$a", "a\nb"] {
            assert!(check_source_name(bad).is_err(), "{bad}");
        }
    }

    fn document(text: &str) -> Vec<u8> {
        let size = u32::try_from(text.len() + 5).unwrap();
        [&size.to_le_bytes()[..], text.as_bytes(), &[0]].concat()
    }

    fn folder(files: &[(&str, &[u8])]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("shop")).unwrap();
        for (name, bytes) in files {
            std::fs::write(dir.path().join("shop").join(name), bytes).unwrap();
        }
        dir
    }

    fn made(indexes: &str, uuid: &str) -> Vec<u8> {
        format!("{{\"indexes\":[{indexes}],\"uuid\":\"{uuid}\",\"collectionName\":\"users\",\"type\":\"collection\"}}")
            .into_bytes()
    }

    fn contents(files: &[(&str, &[u8])]) -> Result<Contents, String> {
        read(folder(files).path(), "shop", &mut |_| Ok(()))
    }

    #[test]
    fn a_dump_is_the_same_in_another_order_and_with_another_number() {
        let (a, b) = (document("a"), document("b"));
        let (x, y) = ("{\"name\":\"x\"}", "{\"name\":\"y\",\"ns\":\"shop.users\"}");
        let one = contents(&[
            ("users.metadata.json", &made(&format!("{x},{y}"), "1")),
            ("users.bson", &[&a[..], &b].concat()),
        ])
        .unwrap();
        let two = contents(&[
            (
                "users.metadata.json",
                &made(&format!("{{\"name\":\"y\"}},{x}"), "2"),
            ),
            ("users.bson", &[&b[..], &a].concat()),
        ])
        .unwrap();
        assert_eq!(differences(&one, &two), [] as [String; 0]);
        assert_eq!(one.documents(), 2);

        let other = contents(&[
            ("users.metadata.json", &made(x, "1")),
            ("users.bson", &[&a[..], &a].concat()),
        ])
        .unwrap();
        assert_eq!(
            differences(&one, &other),
            [
                "users: some of its 2 documents differ",
                "users has other indexes"
            ]
        );
        assert_eq!(
            differences(&one, &Contents::default()),
            ["the collection users is missing"]
        );
        assert_eq!(
            unseen(&["users".into(), "log".into()], &one),
            ["the collection log isn't in the dump"]
        );
    }

    #[test]
    fn what_a_part_of_a_copy_has_that_the_dump_hasnt_is_somebody_elses() {
        let (a, b, c) = (document("a"), document("b"), document("c"));
        let data = made("", "1");
        let loaded = folder(&[
            ("users.metadata.json", &data),
            ("users.bson", &[&a[..], &b].concat()),
        ]);
        let others = |files: &[(&str, &[u8])]| {
            has_others(loaded.path(), "shop", folder(files).path(), "shop")
        };
        assert_eq!(others(&[]), Ok(false));
        assert_eq!(
            others(&[("users.metadata.json", &data), ("users.bson", &b)]),
            Ok(false)
        );
        assert_eq!(
            others(&[("users.metadata.json", &data), ("users.bson", &c)]),
            Ok(true)
        );
        assert_eq!(others(&[("orders.metadata.json", &data)]), Ok(true));
        assert!(others(&[("users.bson", &b[..3])]).is_err());
        let gone = tempfile::tempdir().unwrap();
        assert_eq!(
            has_others(loaded.path(), "shop", gone.path(), "shop"),
            Ok(false)
        );
    }

    #[test]
    fn a_time_series_is_the_same_wherever_its_documents_are_filed() {
        let a = document("a");
        let made = |more: &str| {
            format!("{{\"options\":{{\"timeseries\":{{\"timeField\":\"t\"{more}}}}},\"indexes\":[],\"collectionName\":\"heat\",\"type\":\"timeseries\"}}")
                .into_bytes()
        };
        let (data, nine) = (made(""), made(",\"fixedBucketing\":true"));
        let files: [&[(&str, &[u8])]; 2] = [
            &[
                ("heat.metadata.json", &data),
                ("system.buckets.heat.bson", &a),
            ],
            &[("heat.metadata.json", &nine), ("heat.bson", &a)],
        ];
        let [old, new] = files.map(|all| contents(all).unwrap());
        assert_eq!(old.documents(), 1);
        assert_eq!(differences(&old, &new), [] as [String; 0]);
        for (loaded, now) in [(0, 1), (1, 0)] {
            let (loaded, now) = (folder(files[loaded]), folder(files[now]));
            assert_eq!(
                has_others(loaded.path(), "shop", now.path(), "shop"),
                Ok(false)
            );
        }
        assert!(contents(&[("system.buckets.heat.bson", &a)]).is_err());
    }

    #[test]
    fn a_dump_that_is_cut_short_is_an_error() {
        let whole = document("abc");
        let data = made("", "1");
        for cut in [
            &whole[..2],
            &whole[..whole.len() - 1],
            b"\xff\xff\xff\xff",
            b"\0\0\0\0",
        ] {
            let files: &[(&str, &[u8])] = &[("users.metadata.json", &data), ("users.bson", cut)];
            assert!(contents(files).is_err(), "{cut:?}");
        }
        assert!(
            contents(&[("users.bson", &whole)]).is_err(),
            "nothing says how it is made"
        );
        assert!(read(Path::new("not-there"), "shop", &mut |_| Ok(())).is_err());
    }
}
