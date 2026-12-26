//! What a dump holds, read as a stream: each table's rows, counted and hashed, and the names of
//! everything else (views, routines, triggers, …).
//!
//! A copy is verified by dumping it again and comparing the two [`Contents`] (ADR 0097 §4). The
//! dump that was loaded is the reference, not the source server, which may have changed since.
//!
//! A table's hash doesn't depend on the order of its rows, nor on how the dump tool groups them
//! into statements: servers return rows in different orders, and `mysqldump` and `mariadb-dump`
//! lay them out differently.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, Write};

use sha2::{Digest as _, Sha256};

use crate::Engine;

/// A table's rows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rows {
    pub count: u64,
    /// The sum of the rows' hashes: the same for the same rows in any order, and, unlike an
    /// exclusive or, different when a row is there twice.
    pub digest: u128,
}

impl Rows {
    /// Counts one more row, or whatever is kept in rows' place.
    pub fn add(&mut self, row: &[u8]) {
        let hash = Sha256::digest(row);
        let mut half = [0_u8; 16];
        half.copy_from_slice(&hash[..16]);
        self.count += 1;
        self.digest = self.digest.wrapping_add(u128::from_be_bytes(half));
    }
}

/// What a dump of one database holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Contents {
    pub tables: BTreeMap<String, Rows>,
    /// Everything else, as (what it is, its name): `("view", "active_users")`.
    pub objects: BTreeSet<(&'static str, String)>,
    /// The tool wrote its last line: the dump isn't cut short.
    pub complete: bool,
}

impl Contents {
    #[must_use]
    pub fn rows(&self) -> u64 {
        self.tables.values().map(|r| r.count).sum()
    }

    /// How many of `what` there are.
    #[must_use]
    pub fn count(&self, what: &str) -> usize {
        self.objects
            .iter()
            .filter(|(kind, _)| *kind == what)
            .count()
    }
}

/// How a copy differs from the dump it was loaded from, one line per difference, for people.
/// Empty when it holds the same.
#[must_use]
pub fn differences(loaded: &Contents, copy: &Contents) -> Vec<String> {
    let mut out = Vec::new();
    for (table, rows) in &loaded.tables {
        match copy.tables.get(table) {
            None => out.push(format!("the table {table} is missing")),
            Some(found) if found.count != rows.count => out.push(format!(
                "{table} has {} rows, not {}",
                found.count, rows.count
            )),
            Some(found) if found.digest != rows.digest => {
                out.push(format!(
                    "{table} has the right number of rows, but not the same values"
                ));
            }
            Some(_) => {}
        }
    }
    for table in copy
        .tables
        .keys()
        .filter(|t| !loaded.tables.contains_key(*t))
    {
        out.push(format!("the table {table} wasn't in the dump"));
    }
    for (what, name) in loaded.objects.difference(&copy.objects) {
        out.push(format!("the {what} {name} is missing"));
    }
    for (what, name) in copy.objects.difference(&loaded.objects) {
        out.push(format!("the {what} {name} wasn't in the dump"));
    }
    out
}

/// That a dump has fewer tables than the server it came from listed, if so.
#[must_use]
pub fn unseen(listed: &[String], loaded: &Contents) -> Option<String> {
    (loaded.tables.len() < listed.len()).then(|| {
        format!(
            "the server listed {} tables, and its dump has {}",
            listed.len(),
            loaded.tables.len()
        )
    })
}

/// Reads a dump of `engine`'s to its end.
///
/// # Errors
/// The dump can't be read.
pub fn read(engine: Engine, mut dump: impl BufRead) -> std::io::Result<Contents> {
    let mut reader = Reader::new(engine);
    let mut line = Vec::new();
    loop {
        line.clear();
        if dump.read_until(b'\n', &mut line)? == 0 {
            return Ok(reader.finish());
        }
        reader.line(&line);
    }
}

/// Reads a dump as it is written to it, for a tool whose output isn't kept.
#[derive(Debug)]
pub struct Reader {
    engine: Engine,
    contents: Contents,
    /// The table whose rows are being read.
    table: Option<String>,
    tuples: Tuples,
    /// In a `DELIMITER ;;` block: whether in the body of an object that has been named. Events are
    /// in one block all together, a routine or trigger has its own.
    block: Option<bool>,
    /// Bytes after the last whole line, for [`Write`].
    rest: Vec<u8>,
}

impl Reader {
    #[must_use]
    pub fn new(engine: Engine) -> Self {
        Self {
            engine,
            contents: Contents::default(),
            table: None,
            tuples: Tuples::default(),
            block: None,
            rest: Vec::new(),
        }
    }

    #[must_use]
    pub fn finish(mut self) -> Contents {
        if !self.rest.is_empty() {
            let rest = std::mem::take(&mut self.rest);
            self.line(&rest);
        }
        // Rows still being read when the dump ended: it was cut short.
        if self.table.is_some() {
            self.contents.complete = false;
        }
        self.contents
    }

    /// One line, with or without its line end.
    fn line(&mut self, line: &[u8]) {
        if self.engine.is_mysql_like() {
            self.mysql(line);
        } else {
            self.postgres(line);
        }
    }

    fn mysql(&mut self, line: &[u8]) {
        if let Some(table) = &self.table {
            let rows = self.contents.tables.entry(table.clone()).or_default();
            if self.tuples.read(line, rows) {
                self.table = None;
            }
            return;
        }
        if let Some(in_body) = self.block {
            let ends = line.trim_ascii_end().ends_with(b";;");
            if in_body {
                self.block = Some(!ends);
            } else if line.starts_with(b"DELIMITER ;") && !line.starts_with(b"DELIMITER ;;") {
                self.block = None;
            } else if let Some(object) = routine(line) {
                self.contents.objects.insert(object);
                self.block = Some(!ends);
            }
            return;
        }
        if line.starts_with(b"DELIMITER ;;") {
            self.block = Some(false);
        } else if let Some(rest) = line.strip_prefix(b"INSERT INTO ") {
            if let Some((table, rest)) = quoted(rest, b'`')
                && let Some(values) = after_columns(rest)
            {
                let table = table.to_lowercase();
                let rows = self.contents.tables.entry(table.clone()).or_default();
                self.tuples = Tuples::default();
                if !self.tuples.read(values, rows) {
                    self.table = Some(table);
                }
            }
        } else if let Some(rest) = line.strip_prefix(b"CREATE TABLE ") {
            // Lower case: MySQL on Windows keeps table names that way, Linux as written.
            if let Some((table, _)) = quoted(rest, b'`') {
                self.contents
                    .tables
                    .entry(table.to_lowercase())
                    .or_default();
            }
        } else if let Some(rest) = line.strip_prefix(b"/*!50001 VIEW ")
            && let Some((view, _)) = quoted(rest, b'`')
        {
            self.contents.objects.insert(("view", view.to_lowercase()));
        } else if line.starts_with(b"-- Dump completed") {
            self.contents.complete = true;
        }
    }

    fn postgres(&mut self, line: &[u8]) {
        let line = line.trim_ascii_end_of_line();
        if let Some(table) = &self.table {
            if line == b"\\." {
                self.table = None;
            } else {
                self.contents
                    .tables
                    .entry(table.clone())
                    .or_default()
                    .add(line);
            }
            return;
        }
        if let Some(rest) = line.strip_prefix(b"COPY ") {
            if line.ends_with(b" FROM stdin;") {
                let table = pg_name(rest);
                self.contents.tables.entry(table.clone()).or_default();
                self.table = Some(table);
            }
        } else if line.starts_with(b"-- PostgreSQL database dump complete") {
            self.contents.complete = true;
        } else if let Some(value) = line.strip_prefix(b"SELECT pg_catalog.setval(") {
            self.contents.objects.insert((
                "sequence value",
                text(value).trim_end_matches(");").to_owned(),
            ));
        } else if let Some(rest) = line.strip_prefix(b"CREATE ") {
            if let Some(rest) = [&b"TABLE "[..], b"UNLOGGED TABLE ", b"FOREIGN TABLE "]
                .iter()
                .find_map(|t| rest.strip_prefix(*t))
            {
                self.contents.tables.entry(pg_name(rest)).or_default();
            } else if let Some((what, rest)) = PG_OBJECTS
                .iter()
                .find_map(|(prefix, what)| Some((*what, rest.strip_prefix(prefix.as_bytes())?)))
            {
                self.contents.objects.insert((what, pg_name(rest)));
            }
        }
    }
}

impl Write for Reader {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let mut left = bytes;
        while let Some(at) = left.iter().position(|b| *b == b'\n') {
            let (line, after) = left.split_at(at + 1);
            if self.rest.is_empty() {
                self.line(line);
            } else {
                self.rest.extend_from_slice(line);
                let whole = std::mem::take(&mut self.rest);
                self.line(&whole);
            }
            left = after;
        }
        self.rest.extend_from_slice(left);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What `pg_dump` creates besides tables.
const PG_OBJECTS: &[(&str, &str)] = &[
    ("VIEW ", "view"),
    ("MATERIALIZED VIEW ", "materialized view"),
    ("FUNCTION ", "function"),
    ("PROCEDURE ", "procedure"),
    ("AGGREGATE ", "aggregate"),
    ("TRIGGER ", "trigger"),
    ("CONSTRAINT TRIGGER ", "trigger"),
    ("SEQUENCE ", "sequence"),
    ("TYPE ", "type"),
    ("DOMAIN ", "domain"),
    ("INDEX ", "index"),
    ("UNIQUE INDEX ", "index"),
    ("SCHEMA ", "schema"),
    ("EXTENSION IF NOT EXISTS ", "extension"),
];

trait LineEnd {
    fn trim_ascii_end_of_line(&self) -> &[u8];
}

impl LineEnd for [u8] {
    /// Without `\n` or `\r\n`, and nothing else: a row may end in spaces.
    fn trim_ascii_end_of_line(&self) -> &[u8] {
        let line = self.strip_suffix(b"\n").unwrap_or(self);
        line.strip_suffix(b"\r").unwrap_or(line)
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The quoted name `bytes` starts with (a doubled quote stands for one), and what follows it.
fn quoted(bytes: &[u8], quote: u8) -> Option<(String, &[u8])> {
    let inner = bytes.strip_prefix(&[quote])?;
    let mut name = Vec::new();
    let mut i = 0;
    while i < inner.len() {
        if inner[i] == quote {
            if inner.get(i + 1) == Some(&quote) {
                i += 1;
            } else {
                return Some((text(&name), &inner[i + 1..]));
            }
        }
        name.push(inner[i]);
        i += 1;
    }
    None
}

/// The first `PostgreSQL` name in `bytes`, with its schema, as the dump writes it:
/// `public."Users"`.
fn pg_name(bytes: &[u8]) -> String {
    let mut in_quotes = false;
    let end = bytes
        .iter()
        .position(|b| {
            in_quotes ^= *b == b'"';
            !in_quotes && matches!(b, b' ' | b'(' | b';')
        })
        .unwrap_or(bytes.len());
    text(&bytes[..end])
}

/// What follows `VALUES` in an `INSERT INTO` whose table name was read, past a column list.
fn after_columns(rest: &[u8]) -> Option<&[u8]> {
    let mut rest = rest.trim_ascii_start();
    if let Some(columns) = rest.strip_prefix(b"(") {
        rest = columns;
        loop {
            rest = quoted(rest.trim_ascii_start(), b'`')?.1;
            rest = rest.trim_ascii_start();
            if let Some(after) = rest.strip_prefix(b")") {
                rest = after.trim_ascii_start();
                break;
            }
            rest = rest.strip_prefix(b",")?;
        }
    }
    rest.strip_prefix(b"VALUES")
}

/// The routine, trigger or event a line in a `DELIMITER` block creates.
fn routine(line: &[u8]) -> Option<(&'static str, String)> {
    let line = text(line);
    if !line.starts_with("CREATE ") && !line.starts_with("/*!50") {
        return None;
    }
    if !line.contains("CREATE") {
        return None;
    }
    let (_, after_create) = line.split_once("CREATE")?;
    // `MariaDB` keeps the words of a trigger as they were typed: `trigger tr before insert`.
    let words = after_create.to_ascii_uppercase();
    [
        (" PROCEDURE", "procedure"),
        (" FUNCTION", "function"),
        (" TRIGGER", "trigger"),
        (" EVENT", "event"),
    ]
    .iter()
    .filter_map(|(word, what)| {
        let (at, rest) = words.match_indices(word).find_map(|(at, _)| {
            let rest = &after_create[at + word.len()..];
            rest.starts_with(char::is_whitespace).then_some((at, rest))
        })?;
        Some((at, *what, rest.trim_start()))
    })
    // `CREATE TRIGGER event …`: the first of these words is what it is.
    .min_by_key(|(at, ..)| *at)
    .map(|(_, what, rest)| {
        let mut rest = rest;
        for word in ["IF", "NOT", "EXISTS"] {
            let (first, after) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            if !first.eq_ignore_ascii_case(word) {
                break;
            }
            rest = after.trim_start();
        }
        let name = quoted(rest.as_bytes(), b'`').map_or_else(
            || {
                rest.split(|c: char| c.is_whitespace() || c == '(')
                    .next()
                    .unwrap_or_default()
                    .to_owned()
            },
            |(name, _)| name,
        );
        (what, name)
    })
}

/// The rows of an `INSERT … VALUES (…),(…);`, over as many lines as it takes.
#[derive(Debug, Default)]
struct Tuples {
    row: Vec<u8>,
    in_row: bool,
    in_text: bool,
    escaped: bool,
}

impl Tuples {
    /// Reads on; true once the statement ended.
    fn read(&mut self, bytes: &[u8], rows: &mut Rows) -> bool {
        for &b in bytes {
            if !self.in_row {
                match b {
                    b'(' => self.in_row = true,
                    b';' => return true,
                    _ => {}
                }
                continue;
            }
            if self.in_text {
                if self.escaped {
                    self.escaped = false;
                } else if b == b'\\' {
                    self.escaped = true;
                } else if b == b'\'' {
                    self.in_text = false;
                }
            } else if b == b'\'' {
                self.in_text = true;
            } else if b == b')' {
                rows.add(&self.row);
                self.row.clear();
                self.in_row = false;
                continue;
            }
            self.row.push(b);
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MYSQL: &str = r"-- MySQL dump 10.13
DROP TABLE IF EXISTS `Users`;
CREATE TABLE `Users` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT
) ENGINE=InnoDB;
INSERT INTO `Users` VALUES (1,'O\'Hara; (admin)',NULL),(2,'a),(b\\',0x00FF);
CREATE TABLE `empty` (
INSERT INTO `gen` (`a`, `b``c)`) VALUES (1,2);
/*!50001 VIEW `active` AS select 1 AS `1` */;
DELIMITER ;;
/*!50003 CREATE*/ /*!50017 DEFINER=`root`@`localhost`*/ /*!50003 TRIGGER `event` BEFORE INSERT ON `Users` FOR EACH ROW BEGIN
CREATE TABLE `not_this` (id int);
END */;;
DELIMITER ;
DELIMITER ;;
CREATE DEFINER=`app`@`%` PROCEDURE `tidy`()
END ;;
DELIMITER ;
-- Dump completed on 2026-12-24
";

    fn contents(engine: Engine, dump: &str) -> Contents {
        read(engine, dump.as_bytes()).unwrap()
    }

    #[test]
    fn a_mysql_dump_is_read_into_tables_and_objects() {
        let c = contents(Engine::Mysql, MYSQL);
        let counts: Vec<_> = c
            .tables
            .iter()
            .map(|(t, r)| (t.as_str(), r.count))
            .collect();
        assert_eq!(counts, [("empty", 0), ("gen", 1), ("users", 2)]);
        let objects: Vec<_> = c.objects.iter().map(|(k, n)| (*k, n.as_str())).collect();
        assert_eq!(
            objects,
            [
                ("procedure", "tidy"),
                ("trigger", "event"),
                ("view", "active")
            ]
        );
        assert!(c.complete);
        assert_eq!(c.rows(), 3);
    }

    /// All events are in one block (`mysqldump` 8.4, 9.7), and `MariaDB` keeps how a trigger was typed.
    #[test]
    fn each_of_several_events_is_seen_and_a_trigger_typed_small() {
        let event = |name: &str, end: &str| {
            format!(
                "/*!50106 DROP EVENT IF EXISTS `{name}` */;;\nDELIMITER ;;\n\
                 /*!50106 CREATE*/ /*!50117 DEFINER=`a`@`%`*/ /*!50106 EVENT `{name}` ON SCHEDULE EVERY 1 DAY DO BEGIN\n\
                 -- CREATE EVENT `no` ON\nDELETE FROM t; END{end};;\n"
            )
        };
        let dump = format!(
            "DELIMITER ;;\n{}{}{}DELIMITER ;\n\
             DELIMITER ;;\n/*!50003 CREATE*/ /*!50017 DEFINER=`a`@`%`*/ /*!50003 trigger tr before insert on u for each row begin set new.d = 1; end\n*/;;\nDELIMITER ;\n\
             CREATE TABLE `after` (\n",
            event("a", " */ "),
            event("b", "\n*/ "),
            event("c", " */")
        );
        for typed in ["trigger if not exists tr before", "Trigger\ttr\tbefore"] {
            let seen = contents(Engine::Mariadb, &dump.replace("trigger tr before", typed));
            assert!(
                seen.objects.contains(&("trigger", "tr".to_owned())),
                "{typed}: {seen:?}"
            );
        }
        let seen = contents(Engine::Mariadb, &dump);
        assert_eq!(
            (seen.count("event"), seen.count("trigger")),
            (3, 1),
            "{seen:?}"
        );
        assert!(seen.objects.contains(&("trigger", "tr".to_owned())));
        assert!(seen.tables.contains_key("after"));
        let two = dump.replace(&event("b", "\n*/ "), "");
        let differences = differences(&seen, &contents(Engine::Mysql, &two));
        assert_eq!(differences, ["the event b is missing"]);
    }

    #[test]
    fn the_same_rows_match_in_any_order_and_layout() {
        let one = "CREATE TABLE `t` (\nINSERT INTO `t` VALUES (1,'a'),(2,'b'),(2,'b');\n";
        // As mariadb-dump writes them, and over two statements.
        let other = "CREATE TABLE `t` (\nINSERT INTO `t` VALUES\n(2,'b'),\n(1,'a');\nINSERT INTO `t` VALUES\n(2,'b');\n";
        let (one, other) = (
            contents(Engine::Mysql, one),
            contents(Engine::Mariadb, other),
        );
        assert_eq!(differences(&one, &other), Vec::<String>::new());
    }

    #[test]
    fn every_kind_of_difference_is_named() {
        let was = contents(
            Engine::Mysql,
            "CREATE TABLE `a` (\nINSERT INTO `a` VALUES (1),(1);\nCREATE TABLE `b` (\nINSERT INTO `b` VALUES (1);\nCREATE TABLE `c` (\n/*!50001 VIEW `v` AS select 1 */;\n",
        );
        let is = contents(
            Engine::Mysql,
            "CREATE TABLE `a` (\nINSERT INTO `a` VALUES (1);\nCREATE TABLE `b` (\nINSERT INTO `b` VALUES (2);\nCREATE TABLE `d` (\n",
        );
        assert_eq!(
            differences(&was, &is),
            [
                "a has 1 rows, not 2",
                "b has the right number of rows, but not the same values",
                "the table c is missing",
                "the table d wasn't in the dump",
                "the view v is missing",
            ]
        );
        // A row twice in place of another isn't the same.
        let twice = contents(Engine::Mysql, "INSERT INTO `a` VALUES (1),(1),(3),(3);\n");
        let other = contents(Engine::Mysql, "INSERT INTO `a` VALUES (1),(1),(1),(1);\n");
        assert_eq!(differences(&twice, &other).len(), 1);
    }

    const POSTGRES: &str = "--\n-- PostgreSQL database dump\n\\restrict abc\n\
        CREATE FUNCTION public.f(a integer) RETURNS integer\n\
        CREATE TABLE public.\"My Table\" (\n    id bigint\n);\n\
        CREATE SEQUENCE public.users_id_seq\n\
        CREATE UNIQUE INDEX users_email ON public.users USING btree (email);\n\
        COPY public.\"My Table\" (id, name) FROM stdin;\n1\ta \nCREATE TABLE x (\n\\N\t\\\\.\n\\.\n\
        SELECT pg_catalog.setval('public.users_id_seq', 5, true);\n\
        -- PostgreSQL database dump complete\n";

    #[test]
    fn a_postgres_dump_is_read_into_tables_and_objects() {
        let c = contents(Engine::Postgres, POSTGRES);
        assert_eq!(c.tables.len(), 1);
        assert_eq!(c.tables["public.\"My Table\""].count, 3);
        let objects: Vec<_> = c.objects.iter().map(|(k, n)| (*k, n.as_str())).collect();
        assert_eq!(
            objects,
            [
                ("function", "public.f"),
                ("index", "users_email"),
                ("sequence", "public.users_id_seq"),
                ("sequence value", "'public.users_id_seq', 5, true"),
            ]
        );
        assert!(c.complete);
        // A row's trailing space counts, Windows line ends don't.
        let windows = contents(Engine::Postgres, &POSTGRES.replace('\n', "\r\n"));
        assert_eq!(differences(&c, &windows), Vec::<String>::new());
        let trimmed = contents(Engine::Postgres, &POSTGRES.replace("a \n", "a\n"));
        assert_eq!(differences(&c, &trimmed).len(), 1);
    }

    #[test]
    fn a_table_the_dump_lacks_is_noticed() {
        let c = contents(Engine::Mysql, MYSQL);
        let listed = |n: usize| (0..n).map(|i| i.to_string()).collect::<Vec<_>>();
        assert_eq!(unseen(&listed(3), &c), None);
        assert!(unseen(&listed(4), &c).is_some());
    }

    #[test]
    fn a_dump_cut_short_isnt_complete() {
        let cut = &MYSQL[..MYSQL.find("0x00FF").unwrap()];
        assert!(!contents(Engine::Mysql, cut).complete);
        let cut = &POSTGRES[..POSTGRES.find("\\N").unwrap()];
        assert!(!contents(Engine::Postgres, cut).complete);
    }

    #[test]
    fn bytes_in_any_pieces_read_the_same() {
        for (engine, dump) in [(Engine::Mysql, MYSQL), (Engine::Postgres, POSTGRES)] {
            for size in [1, 7, 64] {
                let mut reader = Reader::new(engine);
                for piece in dump.as_bytes().chunks(size) {
                    reader.write_all(piece).unwrap();
                }
                assert_eq!(reader.finish(), contents(engine, dump), "{size}");
            }
        }
    }
}
