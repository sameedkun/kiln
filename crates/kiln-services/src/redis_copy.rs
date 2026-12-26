//! Copying one of Redis's numbered databases, key by key ([ADR 0113]). A key is read whole, its
//! value once as Redis's own serialised form (`DUMP`), which goes to the destination, and once
//! through the commands an app uses, which is what the copy is compared by. Both are of one
//! moment: `WATCH` says whether the key changed between them.
//!
//! The source gets commands that read, and nothing else. In the destination a key that is there is
//! never replaced (`RESTORE` without `REPLACE`), and only a key this copy made and nobody changed
//! since is taken away again. Nothing here empties a database.
//!
//! [ADR 0113]: ../../../docs/adr/0113-redis-mongodb-and-sqlite.md

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};

use crate::resp::{Connection, Reply};

/// Keys asked for at a time, and about how many bytes of values are held at once.
const KEYS_AT_ONCE: usize = 200;
const BYTES_AT_ONCE: u64 = 8 << 20;

/// What a key counts for whose size isn't known.
const UNKNOWN_SIZE: u64 = BYTES_AT_ONCE / 8;

/// How often a key that changes while it is read is tried.
const TRIES: u32 = 20;

/// The most Redis takes for one value (`proto-max-bulk-len`): it closes the connection on more.
const BIGGEST: usize = 512 << 20;

/// How far apart the ends of a key's time may be when an earlier try copied it: each try works
/// them out anew, from what is left.
const SAME_TIME: u64 = 60_000;

/// How many keys one connection watches, and the most it may. Redis goes through all that one
/// watches already for each more, and nobody else is served meanwhile: 40,000 on one connection
/// kept an app waiting for five seconds.
const WATCHED: usize = 1_000;
const MOST_WATCHED: usize = 10_000;

/// Keys watched with one command, for the same reason.
const WATCHED_AT_ONCE: usize = 100;

/// The most connections that watch, and how many when a server doesn't say what it has room for.
const MOST_GUARDS: usize = 500;
const SOME_GUARDS: usize = 50;

/// A key that ends within this many milliseconds after a look at the source isn't watched in it:
/// its end counts as a change.
const SOON: u64 = 5_000;

type Key = Vec<u8>;

/// A key this copy made: its kind, its value's hash and when it goes.
type Made = (Key, Kind, [u8; 32], Option<u64>);

/// Asked between two steps: an error once the user wants it to stop.
pub type Stop<'a> = dyn Fn() -> Result<(), String> + 'a;

/// What is done with some of a database's keys.
type With<'a> = dyn FnMut(&mut Server, Vec<Key>) -> Result<(), String> + 'a;

/// A value's hash, and a hash's fields; none when it isn't what was asked for.
type Value = Option<([u8; 32], Vec<Field>)>;

/// How far apart, in milliseconds, two clocks may be before the times of a hash's fields, which are
/// by the source's clock, can't be judged here.
const SAME_CLOCK: u64 = 2_000;

/// The kinds of value Kiln can compare: Redis's own, up to version 8.6. Newer ones (arrays, vector
/// sets) and those of modules are refused, not guessed at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    String,
    List,
    Set,
    Sorted,
    Hash,
    Stream,
}

impl Kind {
    fn of(name: &str) -> Option<Self> {
        Some(match name {
            "string" => Self::String,
            "list" => Self::List,
            "set" => Self::Set,
            "zset" => Self::Sorted,
            "hash" => Self::Hash,
            "stream" => Self::Stream,
            _ => return None,
        })
    }
}

/// What a numbered database holds, before anything is copied.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    pub keys: u64,
    pub bytes: u64,
    /// Kinds of value Kiln can't compare, and how many keys have each.
    pub unknown: BTreeMap<String, u64>,
    /// One key's value as the source writes it, to ask the destination whether it reads that.
    pub sample: Option<Vec<u8>>,
}

/// A key as it was read from the source.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Read {
    kind: Kind,
    hash: [u8; 32],
    /// When it goes, in milliseconds since 1970; none for one that stays.
    until: Option<u64>,
    /// A hash's fields, where one of them can go before the hash does.
    fields: Vec<Field>,
    /// About how many bytes it is.
    size: u64,
}

/// One field of a hash: its name's hash, its value's, and when it goes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Field {
    name: [u8; 32],
    value: [u8; 32],
    until: Option<u64>,
}

impl Read {
    /// Whether `self` is `was`, but for fields whose time was up by `now`.
    fn is_still(&self, was: &Self, now: u64) -> bool {
        if self.kind != was.kind {
            return false;
        }
        if self.hash == was.hash {
            return true;
        }
        if was.fields.is_empty() {
            return false;
        }
        let left: HashMap<&[u8; 32], &Field> = self.fields.iter().map(|f| (&f.name, f)).collect();
        // Each that is there is one that was, and each that isn't had its time.
        let there = was
            .fields
            .iter()
            .filter(|f| left.get(&f.name).is_some_and(|is| *is == *f))
            .count();
        there == self.fields.len()
            && was
                .fields
                .iter()
                .all(|f| left.contains_key(&f.name) || f.until.is_some_and(|until| until <= now))
    }

    /// Whether it is gone by itself by `now`: its own time was up, or that of all its fields.
    fn is_over(&self, now: u64) -> bool {
        let up = |until: Option<u64>| until.is_some_and(|until| until <= now);
        up(self.until) || !self.fields.is_empty() && self.fields.iter().all(|f| up(f.until))
    }

    /// When something of it first goes by itself.
    fn first_end(&self) -> Option<u64> {
        let fields = self.fields.iter().filter_map(|f| f.until);
        self.until.into_iter().chain(fields).min()
    }
}

/// Splits what has a size into parts of at most [`KEYS_AT_ONCE`] and about [`BYTES_AT_ONCE`].
fn in_parts<T>(all: impl IntoIterator<Item = T>, size: impl Fn(&T) -> u64) -> Vec<Vec<T>> {
    let mut parts = Vec::new();
    let (mut part, mut held) = (Vec::new(), 0);
    for one in all {
        held += size(&one);
        part.push(one);
        if held >= BYTES_AT_ONCE || part.len() >= KEYS_AT_ONCE {
            parts.push(std::mem::take(&mut part));
            held = 0;
        }
    }
    if !part.is_empty() {
        parts.push(part);
    }
    parts
}

/// How a copy ended, once every key was through.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Copied {
    /// Keys that are the same on both sides.
    pub same: u64,
    /// Keys whose time was up meanwhile.
    pub expired: u64,
    /// What isn't the same, or couldn't be told.
    pub differences: Vec<String>,
}

/// Which step a copy is on, and how far: done, of all.
pub type Progress<'a> = dyn FnMut(Step, u64, u64) + 'a;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Loading,
    Checking,
}

/// A copy that didn't get through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub why: String,
    /// Whether keys are in the destination still: ones that couldn't be taken away again, that
    /// were changed since, or that were there before.
    pub left: bool,
}

/// How a server is reached.
#[derive(Clone)]
struct Door {
    port: u16,
    user: String,
    password: String,
}

impl Door {
    fn open(&self) -> Result<Connection, String> {
        Connection::open(self.port, &self.user, &self.password)
    }
}

impl std::fmt::Debug for Door {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Door({})", self.port)
    }
}

/// A Redis server, as a copy sees it.
#[derive(Debug)]
pub struct Server {
    connection: Connection,
    door: Door,
    /// The numbered database it is in.
    number: u32,
    /// `8.10.3`.
    pub version: String,
    /// It can tell when a hash's fields go (7.4 and later).
    field_times: bool,
    /// It isn't Redis but reads and writes as it does: `valkey`.
    pub is_valkey: bool,
    /// How far its clock is from this PC's, in milliseconds.
    apart: u64,
    /// The name it gave itself when it was started: no other server has it.
    pub run: String,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// A key as people read it: text, or its bytes escaped.
fn shown(key: &[u8]) -> String {
    let text: String = String::from_utf8_lossy(key)
        .chars()
        .map(|c| if c.is_control() { '·' } else { c })
        .take(80)
        .collect();
    format!("{text:?}")
}

fn info<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .find_map(|l| l.trim_end().strip_prefix(key)?.strip_prefix(':'))
}

impl Server {
    /// Connects and logs in, and asks what it is.
    ///
    /// # Errors
    /// It doesn't answer, refuses the login, isn't Redis, or is one Kiln doesn't copy: a cluster's
    /// member, which has a part of the keys, or a sentinel, which has none.
    pub fn open(port: u16, user: &str, password: &str) -> Result<Self, String> {
        let door = Door {
            port,
            user: user.to_owned(),
            password: password.to_owned(),
        };
        let mut connection = door.open()?;
        let about = connection.ask(&[b"INFO"])?.text()?;
        // Valkey also says which version of Redis it is like.
        let version = info(&about, "valkey_version")
            .or(info(&about, "redis_version"))
            .ok_or("it doesn't say which version of Redis it is")?
            .to_owned();
        if info(&about, "garnet_version").is_some() {
            return Err(
                "it is Garnet, which doesn't give lists, hashes and sets away whole".into(),
            );
        }
        let run = info(&about, "run_id")
            .filter(|id| !id.is_empty())
            .ok_or("it doesn't say which server it is (run_id)")?
            .to_owned();
        let clock = connection.ask(&[b"TIME"])?.many()?;
        let apart = clock
            .into_iter()
            .next()
            .and_then(|seconds| seconds.text().ok()?.parse::<u64>().ok())
            .map(|seconds| (seconds * 1_000).abs_diff(now()))
            .ok_or("it doesn't say what time it is")?;
        if info(&about, "redis_mode").is_some_and(|m| m != "standalone")
            || info(&about, "cluster_enabled").is_some_and(|c| c != "0")
        {
            return Err(
                "it is part of a Redis cluster or a sentinel, which Kiln doesn't copy".into(),
            );
        }
        if info(&about, "loading").is_some_and(|l| l != "0") {
            return Err("it is still reading its data from the disk: try again in a moment".into());
        }
        let field_times = connection
            .ask(&[b"HPEXPIRETIME", b"kiln:not-there", b"FIELDS", b"1", b"x"])
            .is_ok();
        // Its own figures for how lately a key was used stay as they are. Not in older versions.
        let _ = connection.ask(&[b"CLIENT", b"NO-TOUCH", b"ON"]);
        Ok(Self {
            is_valkey: info(&about, "server_name").is_some_and(|n| n == "valkey"),
            run,
            // It gives whole seconds.
            apart: apart.saturating_sub(1_000),
            connection,
            door,
            number: 0,
            version,
            field_times,
        })
    }

    /// Connects anew, to the first database: a server can close a connection that was idle, and one
    /// that broke is of no more use.
    ///
    /// # Errors
    /// It doesn't answer, or isn't the one it was.
    pub fn renew(&mut self) -> Result<(), String> {
        let new = Self::open(self.door.port, &self.door.user, &self.door.password)?;
        if new.run != self.run {
            return Err(format!(
                "the server on port {} isn't the one it was a moment ago, or was started again: copy once more",
                self.door.port
            ));
        }
        *self = new;
        Ok(())
    }

    /// How many more connections may be opened to it, with plenty left for its apps.
    fn room(&mut self) -> usize {
        let about = self.connection.ask(&[b"INFO", b"clients"]);
        let about = about.and_then(Reply::text).unwrap_or_default();
        let number = |text: &str| text.trim().parse::<usize>().ok();
        // Newer servers say it there too, also where the settings are locked.
        let most = info(&about, "maxclients").and_then(number).or_else(|| {
            let answer = self.connection.ask(&[b"CONFIG", b"GET", b"maxclients"]);
            number(&answer.ok()?.many().ok()?.pop()?.text().ok()?)
        });
        let now = info(&about, "connected_clients").and_then(number);
        match (most, now) {
            (Some(most), Some(now)) => (most.saturating_sub(now) / 4).clamp(1, MOST_GUARDS),
            _ => SOME_GUARDS,
        }
    }

    /// The numbered databases with something in them, and how many keys each has.
    ///
    /// # Errors
    /// The server doesn't say.
    pub fn databases(&mut self) -> Result<Vec<(u32, u64)>, String> {
        let text = self.connection.ask(&[b"INFO", b"keyspace"])?.text()?;
        Ok(keyspace(&text))
    }

    /// How many libraries of functions it has. They belong to the server, not to a database.
    pub fn functions(&mut self) -> usize {
        self.connection
            .ask(&[b"FUNCTION", b"LIST"])
            .and_then(Reply::many)
            .map_or(0, |all| all.len())
    }

    /// Goes to the numbered database `number`.
    ///
    /// # Errors
    /// The server has none of that number.
    pub fn select(&mut self, number: u32) -> Result<(), String> {
        self.connection
            .ask(&[b"SELECT", number.to_string().as_bytes()])?;
        self.number = number;
        Ok(())
    }

    /// How many keys are in the database it is in.
    ///
    /// # Errors
    /// The server doesn't say.
    pub fn size(&mut self) -> Result<u64, String> {
        let n = self.connection.ask(&[b"DBSIZE"])?.number()?;
        u64::try_from(n).map_err(|e| e.to_string())
    }

    /// Goes through every key of the database it is in, some at a time; a key can come twice.
    fn each(&mut self, stop: &Stop<'_>, with: &mut With<'_>) -> Result<(), String> {
        let mut cursor = b"0".to_vec();
        loop {
            stop()?;
            let count = KEYS_AT_ONCE.to_string();
            let answer = self
                .connection
                .ask(&[b"SCAN", &cursor, b"COUNT", count.as_bytes()])?
                .many()?;
            let [next, keys] = <[Reply; 2]>::try_from(answer)
                .map_err(|_| "it answered something else than Redis does".to_owned())?;
            cursor = next.bytes()?;
            let keys: Vec<Key> = keys
                .many()?
                .into_iter()
                .map(Reply::bytes)
                .collect::<Result<_, _>>()?;
            if !keys.is_empty() {
                with(self, keys)?;
            }
            if cursor == b"0" {
                return Ok(());
            }
        }
    }

    /// Each key's kind, by name, and about how many bytes it takes; `none` for one that is gone.
    fn kinds(&mut self, keys: &[Key]) -> Result<Vec<(String, u64)>, String> {
        for key in keys {
            self.connection.add(&[b"TYPE", key]);
            self.connection.add(&[b"MEMORY", b"USAGE", key]);
        }
        let mut answers = self.connection.answers()?.into_iter();
        let mut all = Vec::with_capacity(keys.len());
        while let (Some(kind), Some(bytes)) = (answers.next(), answers.next()) {
            // A server before version 4 doesn't say how much a key takes, nor does one that denies
            // it: then only a few are read at once.
            let bytes = bytes.number().ok().and_then(|n| u64::try_from(n).ok());
            all.push((kind.text()?, bytes.unwrap_or(UNKNOWN_SIZE)));
        }
        Ok(all)
    }

    /// What the database it is in holds.
    ///
    /// # Errors
    /// The server refused to say.
    pub fn facts(&mut self) -> Result<Facts, String> {
        let mut facts = Facts::default();
        let mut smallest: Option<(u64, Key)> = None;
        self.each(&|| Ok(()), &mut |server, keys| {
            let kinds = server.kinds(&keys)?;
            for (key, (kind, bytes)) in keys.into_iter().zip(kinds) {
                if kind == "none" {
                    continue;
                }
                facts.keys += 1;
                if bytes != UNKNOWN_SIZE {
                    facts.bytes += bytes;
                }
                if Kind::of(&kind).is_none() {
                    *facts.unknown.entry(kind).or_default() += 1;
                } else if smallest.as_ref().is_none_or(|(b, _)| bytes < *b) {
                    smallest = Some((bytes, key));
                }
            }
            Ok(())
        })?;
        if let Some((_, key)) = smallest {
            // Gone meanwhile: then there is no sample, and the copy itself finds out.
            facts.sample = self.connection.ask(&[b"DUMP", &key])?.bytes().ok();
        }
        Ok(facts)
    }

    /// Whether this server reads values as `sample` is written. Asked with a time that is already
    /// up, so that it checks the value and makes no key.
    ///
    /// # Errors
    /// It doesn't, in its own words.
    pub fn takes(&mut self, sample: &[u8]) -> Result<(), String> {
        let name = format!("kiln:probe:{}:{}", std::process::id(), now());
        self.connection
            .ask(&[b"RESTORE", name.as_bytes(), b"1", sample, b"ABSTTL"])
            .map(|_| ())
    }

    /// How many keys of the database it is in aren't in the one `other` is in, or are something else
    /// there. One that can't be compared counts too.
    ///
    /// # Errors
    /// One of the two doesn't answer.
    pub fn not_in(&mut self, other: &mut Self) -> Result<u64, String> {
        let mut foreign = 0;
        self.each(&|| Ok(()), &mut |server, keys| {
            let kinds = server.kinds(&keys)?;
            let mut known = Vec::new();
            for (key, (kind, bytes)) in keys.into_iter().zip(kinds) {
                match Kind::of(&kind) {
                    Some(kind) => known.push((key, kind, bytes)),
                    None => foreign += u64::from(kind != "none"),
                }
            }
            for some in in_parts(known, |(.., bytes)| *bytes) {
                let named: Vec<_> = some.into_iter().map(|(key, kind, _)| (key, kind)).collect();
                let here = server.read(&named, false)?;
                let there = other.read(&named, false)?;
                for (here, there) in here.iter().zip(&there) {
                    foreign += u64::from(match (here, there) {
                        (Found::There(is, _), Found::There(was, _)) => !is.is_still(was, now()),
                        (Found::Gone, _) => false,
                        _ => true,
                    });
                }
            }
            Ok(())
        })?;
        Ok(foreign)
    }

    /// Adds the commands that read a value of `kind`; [`take_value`] reads as many answers.
    fn add_reading(&mut self, key: &[u8], kind: Kind, fields: &[Key]) {
        let c = &mut self.connection;
        match kind {
            Kind::String => c.add(&[b"GET", key]),
            Kind::List => c.add(&[b"LRANGE", key, b"0", b"-1"]),
            Kind::Set => c.add(&[b"SMEMBERS", key]),
            Kind::Sorted => c.add(&[b"ZRANGE", key, b"0", b"-1", b"WITHSCORES"]),
            Kind::Hash => {
                c.add(&[b"HGETALL", key]);
                if !fields.is_empty() {
                    let count = fields.len().to_string();
                    let mut ask: Vec<&[u8]> =
                        vec![b"HPEXPIRETIME", key, b"FIELDS", count.as_bytes()];
                    ask.extend(fields.iter().map(Vec::as_slice));
                    c.add(&ask);
                }
            }
            Kind::Stream => {
                c.add(&[b"XRANGE", key, b"-", b"+"]);
                c.add(&[b"XINFO", b"STREAM", key]);
                c.add(&[b"XINFO", b"GROUPS", key]);
            }
        }
    }

    /// When each of these keys goes, exactly; servers before version 7 can't say.
    fn ends(&mut self, keys: &[(Key, Kind)]) -> Result<Vec<Option<u64>>, String> {
        for (key, _) in keys {
            self.connection.add(&[b"PEXPIRETIME", key]);
        }
        self.connection
            .answers()?
            .into_iter()
            .map(|a| Ok(u64::try_from(a.number()?).ok()))
            .collect()
    }

    /// The names of the fields of those of `keys` that are hashes, where a field can have a time
    /// of its own: that is asked for by name.
    fn fields(&mut self, keys: &[(Key, Kind)]) -> Result<Vec<Vec<Key>>, String> {
        let mut all = vec![Vec::new(); keys.len()];
        if !self.field_times {
            return Ok(all);
        }
        let hashes: Vec<usize> = (0..keys.len())
            .filter(|i| keys[*i].1 == Kind::Hash)
            .collect();
        for i in &hashes {
            self.connection.add(&[b"HKEYS", &keys[*i].0]);
        }
        for (i, answer) in hashes.into_iter().zip(self.connection.answers()?) {
            // One that became something else meanwhile is seen to when it is read.
            if let Reply::Many(names) = answer {
                all[i] = names
                    .into_iter()
                    .map(Reply::bytes)
                    .collect::<Result<_, _>>()?;
            }
        }
        Ok(all)
    }

    /// Reads keys, each at one moment, with their values as `DUMP` writes them if `whole`. None for
    /// one that changed while it was read.
    fn read(&mut self, keys: &[(Key, Kind)], whole: bool) -> Result<Vec<Found>, String> {
        let fields = self.fields(keys)?;
        for ((key, kind), fields) in keys.iter().zip(&fields) {
            self.connection.add(&[b"WATCH", key]);
            self.connection.add(&[b"TYPE", key]);
            self.connection.add(&[b"PTTL", key]);
            self.add_reading(key, *kind, fields);
            self.connection.add(&[b"MULTI"]);
            if whole {
                self.connection.add(&[b"DUMP", key]);
            } else {
                self.connection.add(&[b"EXISTS", key]);
            }
            self.connection.add(&[b"EXEC"]);
        }
        // Before the answers: a key's time then ends a moment early, never late.
        let (asked, times) = (now(), self.field_times);
        let mut answers = self.connection.answers()?.into_iter();
        keys.iter()
            .zip(&fields)
            .map(|((_, kind), fields)| take_key(&mut answers, *kind, fields, times, asked))
            .collect()
    }

    /// Reads a key that changed while it was read, by itself, until it stays the same for as long
    /// as that takes.
    fn read_again(&mut self, key: &Key, whole: bool) -> Result<Found, String> {
        for tried in 0..TRIES {
            std::thread::sleep(Duration::from_millis(u64::from(tried)));
            let kinds = self.kinds(std::slice::from_ref(key))?;
            let kind = kinds.first().map_or("none", |(kind, _)| kind);
            if kind == "none" {
                return Ok(Found::Gone);
            }
            let Some(kind) = Kind::of(kind) else {
                break;
            };
            let found = self.read(&[(key.clone(), kind)], whole)?.pop();
            if let Some(found @ (Found::There(..) | Found::Gone)) = found {
                return Ok(found);
            }
        }
        Ok(Found::Changed)
    }

    /// Takes away those of `keys` that are still as they were read, together: watched until they
    /// are deleted, so that one an app changes in between stays, and then each by itself.
    fn take_away(&mut self, keys: &[Made]) -> Result<(), String> {
        for (key, ..) in keys {
            self.connection.add(&[b"WATCH", key]);
        }
        for answer in self.connection.answers()? {
            answer.text()?;
        }
        let named: Vec<_> = keys
            .iter()
            .map(|(k, kind, ..)| (k.clone(), *kind))
            .collect();
        let ends = self.ends(&named)?;
        let fields = self.fields(&named)?;
        for ((key, kind), fields) in named.iter().zip(&fields) {
            self.connection.add(&[b"TYPE", key]);
            self.connection.add(&[b"PTTL", key]);
            self.add_reading(key, *kind, fields);
        }
        let (asked, times) = (now(), self.field_times);
        let mut answers = self.connection.answers()?.into_iter();
        let mut gone = Vec::new();
        for (((key, kind, hash, until), fields), ends) in keys.iter().zip(&fields).zip(ends) {
            let state = take_state(&mut answers, *kind, fields, times, asked)?;
            // One that was told to stay, or to go at another time, is somebody's too.
            if matches!(state, State::Is(is) if is.hash == *hash) && ends == *until {
                gone.push(key);
            }
        }
        // Only now: an error above must leave nothing half said to the server.
        self.connection.add(&[b"MULTI"]);
        for key in gone {
            self.connection.add(&[b"DEL", key]);
        }
        self.connection.add(&[b"EXEC"]);
        match self.connection.answers()?.pop() {
            Some(Reply::Nothing) if keys.len() > 1 => keys
                .iter()
                .try_for_each(|one| self.take_away(std::slice::from_ref(one))),
            Some(Reply::Error(e)) => Err(e),
            _ => Ok(()),
        }
    }
}

/// A copy into a numbered database of another server: its keys, as they were read.
#[derive(Debug, Default)]
pub struct Copy {
    /// What was read, and whether this copy made it: false for one that was there already.
    keys: HashMap<Key, (Read, bool)>,
    differences: Vec<String>,
    bytes: u64,
    /// Hashes with fields that go by a clock that isn't this PC's.
    by_another_clock: u64,
    apart: u64,
    /// Keys that aren't in the copy, which was said.
    left_out: HashSet<Key>,
    /// How long it took, in milliseconds.
    took: u64,
}

/// Connections to the source of a copy that watch its keys, so many each that no command of theirs
/// holds the server up.
struct Guards {
    all: Vec<Connection>,
    /// When they last said something: a server can close one that is idle.
    heard: Instant,
}

impl Guards {
    /// Watches `keys` in the database `from` is in, until [`Self::held_still`]. None when there are
    /// too many for the connections that server has room for.
    fn watch(from: &mut Server, keys: &[&Key], stop: &Stop<'_>) -> Result<Option<Self>, String> {
        let each = keys.len().div_ceil(from.room()).max(WATCHED);
        if each > MOST_WATCHED {
            return Ok(None);
        }
        let mut guards = Self {
            all: Vec::new(),
            heard: Instant::now(),
        };
        for some in keys.chunks(each) {
            let mut guard = from.door.open()?;
            guard.ask(&[b"SELECT", from.number.to_string().as_bytes()])?;
            for few in some.chunks(WATCHED_AT_ONCE) {
                stop()?;
                guards.stay()?;
                let mut watch: Vec<&[u8]> = vec![b"WATCH"];
                watch.extend(few.iter().map(|k| k.as_slice()));
                // One after the other: a server does all it was sent at once before it turns to
                // anybody else.
                guard.ask(&watch)?;
            }
            guards.all.push(guard);
        }
        Ok(Some(guards))
    }

    /// Lets the server hear of them now and then.
    fn stay(&mut self) -> Result<(), String> {
        if self.heard.elapsed() > Duration::from_secs(5) {
            for guard in &mut self.all {
                guard.ask(&[b"PING"])?;
            }
            self.heard = Instant::now();
        }
        Ok(())
    }

    /// Whether none of the watched keys changed since. Reads one name, and writes nothing.
    fn held_still(mut self) -> Result<bool, String> {
        for guard in &mut self.all {
            guard.add(&[b"MULTI"]);
            guard.add(&[b"EXISTS", b"kiln:not-there"]);
            guard.add(&[b"EXEC"]);
            match guard.answers()?.pop() {
                Some(Reply::Many(_)) => {}
                Some(Reply::Nothing) => return Ok(false),
                Some(other) => return Err(other.text().err().unwrap_or_default()),
                None => return Err("it didn't answer".to_owned()),
            }
        }
        Ok(true)
    }
}

/// What became of the source's keys since they were read.
#[derive(Debug, Default)]
struct Moved {
    changed: Vec<Key>,
    new: Vec<Key>,
    gone: Vec<Key>,
}

impl Moved {
    fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.new.is_empty() && self.gone.is_empty()
    }

    fn words(&self) -> String {
        let some = |what: &str, keys: &[Key]| {
            let named: Vec<_> = keys.iter().take(3).map(|k| shown(k)).collect();
            let more = if keys.len() > 3 { ", …" } else { "" };
            (!keys.is_empty())
                .then(|| format!("{} {what} ({}{more})", keys.len(), named.join(", ")))
        };
        let all: Vec<_> = [
            some("changed", &self.changed),
            some("came", &self.new),
            some("went", &self.gone),
        ]
        .into_iter()
        .flatten()
        .collect();
        format!(
            "keys of the original moved while Kiln copied, so a job can be here twice or not at all: {}. Stop what writes to it, and copy it again",
            all.join(", ")
        )
    }
}

impl Copy {
    /// Copies every key of the database `from` is in to the one `to` is in. `about` is how many
    /// bytes there are, for the progress. If it doesn't get through, what it made is taken away.
    ///
    /// # Errors
    /// Why not, and what is left of it.
    pub fn load(
        from: &mut Server,
        to: &mut Server,
        about: u64,
        stop: &Stop<'_>,
        progress: &mut Progress<'_>,
    ) -> Result<Self, Failure> {
        let mut copy = Self {
            apart: from.apart,
            ..Self::default()
        };
        let began = now();
        let through = from.each(stop, &mut |from, keys| {
            // A key can come twice, also in one answer.
            let mut once = HashSet::new();
            let new: Vec<Key> = keys
                .into_iter()
                .filter(|k| !copy.keys.contains_key(k) && once.insert(k.clone()))
                .collect();
            let mut some = Vec::new();
            let mut held = 0;
            for (key, (kind, bytes)) in new.iter().cloned().zip(from.kinds(&new)?) {
                if kind == "none" {
                    continue;
                }
                let Some(kind) = Kind::of(&kind) else {
                    let why = format!("Kiln can't compare values of the kind {kind}");
                    copy.leave_out(&key, &why);
                    continue;
                };
                some.push((key, kind));
                held += bytes;
                copy.bytes += bytes;
                if held >= BYTES_AT_ONCE {
                    copy.load_some(from, to, &std::mem::take(&mut some))?;
                    held = 0;
                    progress(Step::Loading, copy.bytes.min(about), about);
                    stop()?;
                }
            }
            copy.load_some(from, to, &some)?;
            progress(Step::Loading, copy.bytes.min(about), about);
            Ok(())
        });
        copy.took = now().saturating_sub(began);
        match through {
            Ok(()) => Ok(copy),
            Err(why) => Err(Failure {
                left: copy.undo(to).is_err() || to.size().map_or(true, |n| n > 0),
                why,
            }),
        }
    }

    /// Says why a key isn't in the copy.
    fn leave_out(&mut self, key: &Key, why: &str) {
        self.differences
            .push(format!("{}: not copied, as {why}", shown(key)));
        self.left_out.insert(key.clone());
    }

    /// Looks at the source again, once every key is through. Keys are read one after the other, so
    /// what moved between two of them meanwhile, such as a job, can be in the copy twice or not at
    /// all, with every key as it was read. Only a source that is the same as the copy at one moment
    /// proves that it isn't.
    ///
    /// Connections of their own watch every key for as long as they are read, but for those that end
    /// soon: a key's end counts as a change. If one ended all the same, the next look leaves out
    /// more of them.
    ///
    /// # Errors
    /// The source doesn't answer, or a stop was asked for.
    pub fn settle(&mut self, from: &mut Server, stop: &Stop<'_>) -> Result<(), String> {
        const LOOKS: u32 = 4;
        let mut soon = SOON + 2 * self.took;
        let mut ended = false;
        for _ in 0..LOOKS {
            let began = now();
            let lasting: Vec<(&Key, Option<u64>)> = self
                .keys
                .iter()
                .map(|(key, (read, _))| (key, read.first_end()))
                .filter(|(_, end)| end.is_none_or(|end| end > began.saturating_add(soon)))
                .collect();
            let first_end = lasting.iter().filter_map(|(_, end)| *end).min();
            let keys: Vec<&Key> = lasting.into_iter().map(|(key, _)| key).collect();
            let Some(guards) = Guards::watch(from, &keys, stop)? else {
                self.differences.push(format!(
                    "it has {} keys, more than Kiln can watch at a time on that server, so it can't tell whether the copy is what it was at one moment",
                    self.keys.len()
                ));
                return Ok(());
            };
            let guards = RefCell::new(guards);
            let moved = self.moved(from, &|| {
                stop()?;
                guards.borrow_mut().stay()
            })?;
            if !moved.is_empty() {
                self.differences.push(moved.words());
                return Ok(());
            }
            if guards.into_inner().held_still()? {
                return Ok(());
            }
            // A field's time is by the source's clock.
            let over = now().saturating_add(SAME_CLOCK);
            ended = first_end.is_some_and(|end| end <= over);
            if ended {
                soon = soon.max(2 * now().saturating_sub(began)) + SOON;
            }
        }
        let why = if ended {
            "keys of the original ended each time Kiln looked at it again, so it can't tell whether the copy is what it was at one moment: copy it again"
        } else {
            "something writes to the original all the time, so Kiln can't tell whether the copy is what it was at one moment: stop that, and copy it again"
        };
        self.differences.push(why.to_owned());
        Ok(())
    }

    /// How the source differs from what was read from it.
    fn moved(&self, from: &mut Server, stop: &Stop<'_>) -> Result<Moved, String> {
        let mut moved = Moved::default();
        let mut seen: HashSet<Key> = HashSet::new();
        from.each(stop, &mut |_, keys| {
            for key in keys {
                if !self.keys.contains_key(&key) && !self.left_out.contains(&key) {
                    moved.new.push(key);
                } else {
                    seen.insert(key);
                }
            }
            Ok(())
        })?;
        for some in in_parts(&self.keys, |(_, (read, _))| read.size) {
            stop()?;
            let named: Vec<_> = some
                .iter()
                .map(|(k, (read, _))| ((*k).clone(), read.kind))
                .collect();
            for ((key, (was, _)), found) in some.iter().zip(from.read(&named, false)?) {
                // Written to at that moment, maybe with what it had.
                let found = if matches!(found, Found::Changed) {
                    from.read_again(key, false)?
                } else {
                    found
                };
                let same = match &found {
                    Found::There(is, _) => {
                        is.is_still(was, now())
                            && match (was.until, is.until) {
                                (None, None) => true,
                                (Some(a), Some(b)) => a.abs_diff(b) <= SAME_TIME,
                                _ => false,
                            }
                    }
                    Found::Gone if was.is_over(now()) => true,
                    Found::Gone => {
                        moved.gone.push((*key).clone());
                        continue;
                    }
                    Found::Changed | Found::Withheld => false,
                };
                if !same {
                    moved.changed.push((*key).clone());
                }
            }
        }
        // One that came and is over again, or came between two looks, is no part of it.
        let named: Vec<_> = moved
            .new
            .iter()
            .map(|k| (k.clone(), Kind::String))
            .collect();
        let kinds = from.kinds(&moved.new)?;
        moved.new = named
            .into_iter()
            .zip(kinds)
            .filter(|(_, (kind, _))| kind != "none")
            .map(|((key, _), _)| key)
            .collect();
        Ok(moved)
    }

    fn load_some(
        &mut self,
        from: &mut Server,
        to: &mut Server,
        keys: &[(Key, Kind)],
    ) -> Result<(), String> {
        let mut ready = Vec::with_capacity(keys.len());
        for ((key, _), found) in keys.iter().zip(from.read(keys, true)?) {
            let found = if matches!(found, Found::Changed) {
                from.read_again(key, true)?
            } else {
                found
            };
            match found {
                Found::There(_, value) if value.len() > BIGGEST => {
                    self.leave_out(key, "Redis takes no value of more than 512 MB");
                }
                Found::There(mut read, value) => {
                    if read.fields.iter().any(|f| f.until.is_some()) {
                        self.by_another_clock += u64::from(from.apart > SAME_CLOCK);
                    } else {
                        // Only wanted for what can go by itself.
                        read.fields = Vec::new();
                    }
                    read.size = value.len() as u64;
                    ready.push((key, read, value));
                }
                Found::Gone => {}
                Found::Changed => self.leave_out(key, "something kept changing it"),
                Found::Withheld => {
                    self.leave_out(key, "the server has it and doesn't give its value away");
                }
            }
        }
        for (key, read, value) in &ready {
            let until = read.until.unwrap_or(0).to_string();
            let mut restore: Vec<&[u8]> = vec![b"RESTORE", key, until.as_bytes(), value];
            if read.until.is_some() {
                restore.push(b"ABSTTL");
            }
            to.connection.add(&restore);
        }
        let mut refused = None;
        for ((key, read, _), answer) in ready.into_iter().zip(to.connection.answers()?) {
            let made = match answer {
                Reply::Error(e) if e.starts_with("BUSYKEY") => false,
                Reply::Error(e) => {
                    refused.get_or_insert_with(|| format!("{}: {e}", shown(key)));
                    continue;
                }
                _ => true,
            };
            self.keys.insert(key.clone(), (read, made));
        }
        refused.map_or(Ok(()), Err)
    }

    /// Takes away what this copy made and nobody changed since.
    fn undo(&self, to: &mut Server) -> Result<(), String> {
        let made: Vec<_> = self
            .keys
            .iter()
            .filter(|(_, (_, made))| *made)
            .collect::<Vec<_>>();
        for some in in_parts(made, |(_, (read, _))| read.size) {
            let some: Vec<_> = some
                .into_iter()
                .map(|(key, (read, _))| (key.clone(), read.kind, read.hash, read.until))
                .collect();
            to.take_away(&some)?;
        }
        Ok(())
    }

    /// Reads every key back from the database `to` is in, and compares it with what was read from
    /// the source.
    ///
    /// # Errors
    /// It couldn't be read back, or a stop was asked for.
    pub fn check(
        mut self,
        to: &mut Server,
        stop: &Stop<'_>,
        progress: &mut Progress<'_>,
    ) -> Result<Copied, String> {
        let mut copied = Copied {
            differences: std::mem::take(&mut self.differences),
            ..Copied::default()
        };
        if self.by_another_clock > 0 {
            copied.differences.push(format!(
                "{} hash(es) have fields that end by the clock of the server they come from, which is {} s apart from this PC's: Kiln can't tell whether those fields are right",
                self.by_another_clock,
                self.apart / 1_000
            ));
        }
        let mut done = 0;
        let mut there = 0;
        for some in in_parts(&self.keys, |(_, (read, _))| read.size) {
            stop()?;
            let named: Vec<_> = some
                .iter()
                .map(|(k, (read, _))| ((*k).clone(), read.kind))
                .collect();
            let found = to.read(&named, false)?;
            // To the millisecond, as it was given to the key.
            let ends = to.ends(&named)?;
            for (((key, (was, made)), found), ends) in some.iter().zip(found).zip(ends) {
                let found = if matches!(found, Found::Changed) {
                    to.read_again(key, false)?
                } else {
                    found
                };
                there += u64::from(!matches!(found, Found::Gone));
                let ends = if *made {
                    Ends::Made(ends)
                } else {
                    Ends::WasThere
                };
                match verdict(was, &found, now(), ends) {
                    Verdict::Same => copied.same += 1,
                    Verdict::Expired => copied.expired += 1,
                    Verdict::Not(why) => copied.differences.push(format!("{}: {why}", shown(key))),
                }
            }
            done += some.len();
            progress(Step::Checking, done as u64, self.keys.len() as u64);
        }
        // Against those that are there still: one that ended doesn't make room for another's.
        let more = to.size()?.saturating_sub(there);
        if more > 0 {
            copied.differences.push(format!(
                "{more} more key(s) are there than were copied: something else writes to it"
            ));
        }
        copied.differences.sort();
        Ok(copied)
    }
}

/// What is known of when a key of the copy goes.
#[derive(Debug, Clone, Copy)]
enum Ends {
    /// This copy made it, and it goes then, to the millisecond, or never.
    Made(Option<u64>),
    /// It was there: an earlier try gave it its time.
    WasThere,
}

enum Verdict {
    Same,
    Expired,
    Not(&'static str),
}

/// Whether a key of the copy is what was read from the source.
fn verdict(was: &Read, found: &Found, now: u64, ends: Ends) -> Verdict {
    match found {
        Found::There(is, _) if is.is_still(was, now) => {
            let same = match (was.until, ends) {
                // Its time was up between the two questions.
                (Some(until), Ends::Made(None)) => until <= now,
                (until, Ends::Made(ends)) => until == ends,
                (None, Ends::WasThere) => is.until.is_none(),
                (Some(a), Ends::WasThere) => is.until.is_some_and(|b| a.abs_diff(b) <= SAME_TIME),
            };
            if same {
                Verdict::Same
            } else {
                Verdict::Not("it goes at another time")
            }
        }
        Found::There(..) => Verdict::Not("its value differs"),
        Found::Gone if was.is_over(now) => Verdict::Expired,
        Found::Gone => Verdict::Not("it isn't there"),
        Found::Changed => Verdict::Not("something keeps changing it"),
        Found::Withheld => Verdict::Not("its value can't be read back"),
    }
}

/// What came of reading one key.
#[derive(Debug)]
enum Found {
    There(Read, Vec<u8>),
    Gone,
    Changed,
    /// It is there, and the server doesn't give its value away whole.
    Withheld,
}

fn next(answers: &mut dyn Iterator<Item = Reply>) -> Result<Reply, String> {
    answers.next().ok_or_else(|| "it didn't answer".to_owned())
}

/// The answers to what [`Server::read`] asks about one key.
fn take_key(
    answers: &mut dyn Iterator<Item = Reply>,
    kind: Kind,
    fields: &[Key],
    times: bool,
    asked: u64,
) -> Result<Found, String> {
    if let Reply::Error(e) = next(answers)? {
        return Err(e);
    }
    let state = take_state(answers, kind, fields, times, asked);
    let _multi = next(answers)?;
    let _queued = next(answers)?;
    let ended = next(answers)?;
    // Called off, as the key changed since `WATCH`: then nothing before it counts.
    let mut got = match ended {
        Reply::Nothing => return Ok(Found::Changed),
        ended => ended.many()?,
    };
    Ok(match (state?, got.pop()) {
        (_, Some(Reply::Error(e))) => return Err(e),
        (State::Is(read), Some(Reply::Bytes(value))) => Found::There(read, value),
        (State::Is(read), Some(Reply::Number(1))) => Found::There(read, Vec::new()),
        (State::Other, _) => Found::Changed,
        (State::Is(_), Some(Reply::Nothing)) => Found::Withheld,
        _ => Found::Gone,
    })
}

/// What the answers about a key's kind, time and value say.
enum State {
    Is(Read),
    Gone,
    /// It became another kind of value, or its fields others, since they were asked for.
    Other,
}

fn take_state(
    answers: &mut dyn Iterator<Item = Reply>,
    kind: Kind,
    fields: &[Key],
    times: bool,
    asked: u64,
) -> Result<State, String> {
    let is = next(answers)?.text();
    let left = next(answers)?.number();
    let value = take_value(answers, kind, fields, times);
    let is = is?;
    if is == "none" {
        return Ok(State::Gone);
    }
    if Kind::of(&is) != Some(kind) {
        return Ok(State::Other);
    }
    let until = match left? {
        -1 => None,
        // Its last millisecond counts as gone: `RESTORE` takes 0 for "never".
        left if left <= 0 => return Ok(State::Gone),
        left => Some(asked.saturating_add(left.unsigned_abs())),
    };
    Ok(value?.map_or(State::Other, |(hash, fields)| {
        State::Is(Read {
            kind,
            hash,
            until,
            fields,
            size: 0,
        })
    }))
}

/// A hash of parts that can't run into each other.
struct Parts(Sha256);

impl Parts {
    fn new() -> Self {
        Self(Sha256::new())
    }

    fn add(&mut self, part: &[u8]) {
        self.0.update((part.len() as u64).to_le_bytes());
        self.0.update(part);
    }

    fn end(self) -> [u8; 32] {
        self.0.finalize().into()
    }
}

/// The hash of a value from the answers to [`Server::add_reading`], the same for the same value on
/// every version, and a hash's fields where one can go by itself. None when its fields aren't the
/// `fields` whose times were asked for, where `times` says that a field can have one.
fn take_value(
    answers: &mut dyn Iterator<Item = Reply>,
    kind: Kind,
    fields: &[Key],
    times: bool,
) -> Result<Value, String> {
    let mut parts = Parts::new();
    let all_bytes = |reply: Reply| -> Result<Vec<Vec<u8>>, String> {
        reply.many()?.into_iter().map(Reply::bytes).collect()
    };
    match kind {
        Kind::String => parts.add(&next(answers)?.bytes()?),
        Kind::List => {
            for item in all_bytes(next(answers)?)? {
                parts.add(&item);
            }
        }
        Kind::Set => {
            let mut members = all_bytes(next(answers)?)?;
            members.sort_unstable();
            for member in members {
                parts.add(&member);
            }
        }
        Kind::Sorted => {
            // In the order of their scores, and of their names where those are the same.
            let all = all_bytes(next(answers)?)?;
            for pair in all.chunks(2) {
                let [member, score] = pair else {
                    return Err("it answered something else than Redis does".into());
                };
                parts.add(member);
                // Older versions write 0.1 as 0.10000000000000001.
                let score: f64 = String::from_utf8_lossy(score)
                    .parse()
                    .map_err(|_| "it answered something else than Redis does".to_owned())?;
                parts.add(&score.to_le_bytes());
            }
        }
        Kind::Hash => {
            let all = next(answers);
            // Both answers are taken before either is looked at.
            let ends = if fields.is_empty() {
                None
            } else {
                Some(next(answers)?)
            };
            return hash_of_fields(all_bytes(all?)?, times.then_some(fields), ends);
        }
        Kind::Stream => {
            let (entries, about, groups) = (next(answers)?, next(answers)?, next(answers)?);
            add_reply(&mut parts, &Reply::Many(entries.many()?));
            add_reply(&mut parts, &named(&about.many()?, "last-generated-id"));
            let mut all = groups
                .many()?
                .into_iter()
                .map(Reply::many)
                .collect::<Result<Vec<_>, _>>()?;
            all.sort_by_key(|g| format!("{:?}", named(g, "name")));
            for group in &all {
                for name in ["name", "consumers", "pending", "last-delivered-id"] {
                    add_reply(&mut parts, &named(group, name));
                }
            }
        }
    }
    Ok(Some((parts.end(), Vec::new())))
}

fn hash_of_fields(
    all: Vec<Vec<u8>>,
    fields: Option<&[Key]>,
    ends: Option<Reply>,
) -> Result<Value, String> {
    let mut until: HashMap<&[u8], i64> = HashMap::new();
    if let (Some(fields), Some(ends)) = (fields, ends) {
        for (field, time) in fields.iter().zip(ends.many()?) {
            let time = time.number()?;
            if time > 0 {
                until.insert(field, time);
            }
        }
    }
    let mut pairs: Vec<(Vec<u8>, Vec<u8>)> = Vec::with_capacity(all.len() / 2);
    let mut all = all.into_iter();
    while let (Some(field), Some(value)) = (all.next(), all.next()) {
        pairs.push((field, value));
    }
    pairs.sort_unstable();
    if let Some(fields) = fields {
        let mut asked: Vec<&Key> = fields.iter().collect();
        asked.sort_unstable();
        if !asked.into_iter().eq(pairs.iter().map(|(field, _)| field)) {
            return Ok(None);
        }
    }
    let mut parts = Parts::new();
    for (field, value) in &pairs {
        parts.add(field);
        parts.add(value);
        let time = until.get(field.as_slice()).copied().unwrap_or(0);
        parts.add(&time.to_le_bytes());
    }
    let hash = |bytes: &[u8]| -> [u8; 32] { Sha256::digest(bytes).into() };
    let each = pairs.iter().map(|(field, value)| Field {
        name: hash(field),
        value: hash(value),
        until: until.get(field.as_slice()).map(|t| t.unsigned_abs()),
    });
    let each = if fields.is_some() {
        each.collect()
    } else {
        Vec::new()
    };
    Ok(Some((parts.end(), each)))
}

/// The value after `name` in a list of names and values, as `XINFO` answers.
fn named(all: &[Reply], name: &str) -> Reply {
    all.chunks(2)
        .find_map(|pair| match pair {
            [key, value] => (key.clone().text().ok()? == name).then(|| value.clone()),
            _ => None,
        })
        .unwrap_or(Reply::Nothing)
}

fn add_reply(parts: &mut Parts, reply: &Reply) {
    match reply {
        Reply::Status(s) | Reply::Error(s) => parts.add(s.as_bytes()),
        Reply::Number(n) => parts.add(&n.to_le_bytes()),
        Reply::Bytes(b) => parts.add(b),
        Reply::Nothing => parts.add(b""),
        Reply::Many(all) => {
            parts.add(&(all.len() as u64).to_le_bytes());
            for one in all {
                add_reply(parts, one);
            }
        }
    }
}

/// The databases in `INFO keyspace`: `db0:keys=10,expires=0,avg_ttl=0`.
fn keyspace(text: &str) -> Vec<(u32, u64)> {
    text.lines()
        .filter_map(|line| {
            let (number, rest) = line.trim().strip_prefix("db")?.split_once(':')?;
            let keys = rest.split(',').find_map(|f| f.strip_prefix("keys="))?;
            Some((number.parse().ok()?, keys.parse().ok()?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(all: &[&str]) -> Reply {
        Reply::Many(
            all.iter()
                .map(|b| Reply::Bytes(b.as_bytes().to_vec()))
                .collect(),
        )
    }

    fn value(kind: Kind, answers: Vec<Reply>) -> Value {
        take_value(&mut answers.into_iter(), kind, &[], false).unwrap()
    }

    #[test]
    fn a_value_is_the_same_whatever_order_and_version_tell_it_in() {
        let same = |kind, a: &[&str], b: &[&str]| {
            value(kind, vec![bytes(a)]) == value(kind, vec![bytes(b)])
        };
        assert!(same(Kind::Set, &["a", "b"], &["b", "a"]));
        assert!(!same(Kind::Set, &["a", "b"], &["ab"]));
        assert!(same(
            Kind::Hash,
            &["a", "1", "b", "2"],
            &["b", "2", "a", "1"]
        ));
        assert!(!same(
            Kind::Hash,
            &["a", "1", "b", "2"],
            &["a", "2", "b", "1"]
        ));
        assert!(!same(Kind::List, &["a", "b"], &["b", "a"]));
        assert!(same(
            Kind::Sorted,
            &["a", "0.1"],
            &["a", "0.10000000000000001"]
        ));
        assert!(!same(Kind::Sorted, &["a", "0.1"], &["a", "0.2"]));
        assert!(same(Kind::Sorted, &["a", "inf"], &["a", "inf"]));
    }

    #[test]
    fn a_streams_groups_count_and_the_figures_only_some_versions_give_dont() {
        let stream = |about: &[(&str, i64)], pending: i64| {
            let about = about
                .iter()
                .flat_map(|(name, n)| [Reply::Bytes(name.as_bytes().to_vec()), Reply::Number(*n)])
                .collect();
            let group = vec![
                Reply::Bytes(b"name".to_vec()),
                Reply::Bytes(b"g".to_vec()),
                Reply::Bytes(b"pending".to_vec()),
                Reply::Number(pending),
            ];
            value(
                Kind::Stream,
                vec![
                    bytes(&["1-1"]),
                    Reply::Many(about),
                    Reply::Many(vec![Reply::Many(group)]),
                ],
            )
        };
        let old = stream(&[("last-generated-id", 7)], 1);
        assert_eq!(
            old,
            stream(&[("last-generated-id", 7), ("radix-tree-nodes", 2)], 1)
        );
        assert_ne!(old, stream(&[("last-generated-id", 8)], 1));
        assert_ne!(old, stream(&[("last-generated-id", 7)], 2));
    }

    #[test]
    fn a_hashs_fields_keep_their_times_and_others_than_asked_for_are_asked_again() {
        let key = |k: &str| k.as_bytes().to_vec();
        let read = |fields: &[Key], ends: &[i64]| {
            let ends = Reply::Many(ends.iter().map(|n| Reply::Number(*n)).collect());
            let answers = vec![bytes(&["a", "1", "b", "2"]), ends];
            take_value(&mut answers.into_iter(), Kind::Hash, fields, true).unwrap()
        };
        let (hash, fields) = read(&[key("b"), key("a")], &[-1, 9_000]).unwrap();
        let ends: Vec<_> = fields.iter().map(|f| f.until).collect();
        assert_eq!(ends, [Some(9_000), None]);
        assert_eq!(read(&[key("a"), key("b")], &[9_000, -1]).unwrap().0, hash);
        assert_ne!(read(&[key("a"), key("b")], &[-1, 9_000]).unwrap().0, hash);
        assert_eq!(read(&[key("a")], &[-1]), None);
    }

    fn state(kind: &str, left: i64) -> State {
        let answers = vec![
            Reply::Status(kind.into()),
            Reply::Number(left),
            Reply::Bytes(b"v".to_vec()),
        ];
        take_state(&mut answers.into_iter(), Kind::String, &[], false, 1_000).unwrap()
    }

    #[test]
    fn a_key_about_to_go_never_becomes_one_that_stays() {
        assert!(matches!(state("string", -1), State::Is(r) if r.until.is_none()));
        assert!(matches!(state("string", 5), State::Is(r) if r.until == Some(1_005)));
        assert!(matches!(state("string", 0), State::Gone));
        assert!(matches!(state("string", -2), State::Gone));
        assert!(matches!(state("none", -2), State::Gone));
        // It is there, as something else: not gone.
        assert!(matches!(state("list", -1), State::Other));
    }

    #[test]
    fn a_key_whose_value_isnt_given_away_is_never_taken_for_one_that_is_gone() {
        let queued = || Reply::Status("QUEUED".into());
        let found = |exec: Reply| {
            let answers = vec![
                Reply::Status("OK".into()),
                Reply::Status("string".into()),
                Reply::Number(-1),
                Reply::Bytes(b"v".to_vec()),
                Reply::Status("OK".into()),
                queued(),
                exec,
            ];
            take_key(&mut answers.into_iter(), Kind::String, &[], false, 1).unwrap()
        };
        assert!(matches!(
            found(Reply::Many(vec![Reply::Nothing])),
            Found::Withheld
        ));
        assert!(matches!(found(Reply::Nothing), Found::Changed));
        let value = Reply::Many(vec![Reply::Bytes(b"x".to_vec())]);
        assert!(matches!(found(value), Found::There(..)));
    }

    #[test]
    fn only_a_key_whose_time_was_up_may_be_missing() {
        let read = |until| Read {
            kind: Kind::String,
            hash: [1; 32],
            until,
            fields: Vec::new(),
            size: 1,
        };
        let told = |was: &Read, found: &Found, ends| match verdict(was, found, 1_000_000, ends) {
            Verdict::Same => "same",
            Verdict::Expired => "expired",
            Verdict::Not(why) => why,
        };
        // One that was there before this try.
        let word = |was: &Read, found: &Found| told(was, found, Ends::WasThere);
        let there = |is: Read| Found::There(is, Vec::new());
        let stays = read(None);
        assert_eq!(word(&stays, &there(stays.clone())), "same");
        assert_eq!(word(&stays, &Found::Gone), "it isn't there");
        assert_eq!(word(&read(Some(999_999)), &Found::Gone), "expired");
        assert_eq!(word(&read(Some(1_000_001)), &Found::Gone), "it isn't there");
        // One that should go and stays, or the other way round.
        let goes = read(Some(2_000_000));
        assert_eq!(
            word(&goes, &there(stays.clone())),
            "it goes at another time"
        );
        assert_eq!(
            word(&stays, &there(goes.clone())),
            "it goes at another time"
        );
        assert_eq!(word(&goes, &there(read(Some(2_000_900)))), "same");
        // One this copy made was given its time to the millisecond.
        let there_now = there(goes.clone());
        assert_eq!(told(&goes, &there_now, Ends::Made(Some(2_000_000))), "same");
        assert_eq!(
            told(&goes, &there_now, Ends::Made(Some(2_000_001))),
            "it goes at another time"
        );
        assert_eq!(
            told(&goes, &there_now, Ends::Made(None)),
            "it goes at another time"
        );
        assert_eq!(
            told(&stays, &there(stays.clone()), Ends::Made(None)),
            "same"
        );
        let other = Read {
            hash: [2; 32],
            ..stays.clone()
        };
        assert_eq!(word(&stays, &there(other)), "its value differs");
        assert_eq!(word(&stays, &Found::Changed), "something keeps changing it");
    }

    #[test]
    fn a_field_that_ended_hides_no_other_difference() {
        let field = |name: u8, value: u8, until| Field {
            name: [name; 32],
            value: [value; 32],
            until,
        };
        let hash = |hash: u8, fields: &[Field]| Read {
            kind: Kind::Hash,
            hash: [hash; 32],
            until: None,
            fields: fields.to_vec(),
            size: 1,
        };
        let (token, balance) = (field(1, 1, Some(500)), field(2, 1, None));
        let was = hash(1, &[token.clone(), balance.clone()]);
        assert!(hash(2, std::slice::from_ref(&balance)).is_still(&was, 1_000));
        assert!(
            !hash(2, std::slice::from_ref(&balance)).is_still(&was, 400),
            "too early"
        );
        assert!(
            !hash(2, &[field(2, 9, None)]).is_still(&was, 1_000),
            "another value"
        );
        assert!(
            !hash(2, std::slice::from_ref(&token)).is_still(&was, 1_000),
            "one that stays is gone"
        );
        assert!(
            !hash(2, &[balance.clone(), field(3, 1, None)]).is_still(&was, 1_000),
            "one more"
        );
        assert!(!hash(2, &[]).is_still(&was, 1_000));
        // The whole hash goes with its last field, and not before.
        assert!(!was.is_over(1_000));
        assert!(hash(1, &[token]).is_over(1_000));
        assert!(!hash(1, &[]).is_over(1_000));
    }

    #[test]
    fn what_is_read_at_once_is_bounded_by_its_size() {
        let sizes = |all: &[u64]| -> Vec<usize> {
            in_parts(all.iter(), |n| **n).iter().map(Vec::len).collect()
        };
        assert_eq!(sizes(&[BYTES_AT_ONCE, 1, BYTES_AT_ONCE, 1]), [1, 2, 1]);
        assert_eq!(sizes(&vec![1; KEYS_AT_ONCE + 1]), [KEYS_AT_ONCE, 1]);
        assert_eq!(sizes(&[]), [] as [usize; 0]);
    }

    #[test]
    fn the_keyspace_is_read_with_what_newer_versions_add() {
        let text = "# Keyspace\r\ndb0:keys=10,expires=1,avg_ttl=0,subexpiry=1\r\ndb11:keys=2,expires=0\r\ndbx:keys=1\r\n";
        assert_eq!(keyspace(text), [(0, 10), (11, 2)]);
        assert_eq!(info("a_b:1\r\na:2\r\n", "a"), Some("2"));
    }

    #[test]
    fn a_key_is_shown_without_what_a_terminal_would_do_with_it() {
        assert_eq!(shown(b"a\x1b[31m\nb"), "\"a·[31m·b\"");
    }
}
