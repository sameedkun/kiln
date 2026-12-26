//! What a server is asked for when a database is copied to or from it ([ADR 0097]): what it is,
//! what a database uses, whether it has that, and a dump another server can load. Every question
//! goes through the server's own client; nothing here changes a source.
//!
//! [ADR 0097]: ../../../docs/adr/0097-copying-databases.md

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::process::{Command, Stdio};

use kiln_migrate::Engine;
use kiln_migrate::plan::{Database, Server};

use crate::{InstanceDirs, Launch, ServiceProvider, tail};

/// A running server, as a copy sees it.
pub struct Endpoint<'a> {
    pub provider: &'a dyn ServiceProvider,
    pub dirs: &'a InstanceDirs,
    pub ports: &'a BTreeMap<String, u16>,
}

impl std::fmt::Debug for Endpoint<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Endpoint")
            .field("kind", &self.provider.kind())
            .field("ports", self.ports)
            .finish_non_exhaustive()
    }
}

/// Whether Kiln can name `database` to the servers' tools: not empty, not read as an option or,
/// by `PostgreSQL`'s, as a connection string.
///
/// # Errors
/// Why not.
pub fn check_source_name(database: &str) -> Result<(), String> {
    let ok = !database.is_empty()
        && !database.starts_with('-')
        && !database.contains("://")
        && !database
            .chars()
            .any(|c| c == '=' || c == '\\' || c.is_control());
    if ok {
        Ok(())
    } else {
        Err(format!("Kiln can't copy a database called {database:?}"))
    }
}

/// `text` as an SQL string; `\` is refused by [`check_source_name`].
fn literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// Whether `name` is one a server lists for a collation: it goes into SQL as it is.
fn is_word(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

impl Endpoint<'_> {
    fn engine(&self) -> Result<Engine, String> {
        Engine::of_kind(self.provider.kind())
            .filter(|e| e.is_sql())
            .ok_or_else(|| {
                format!(
                    "Kiln asks this of MySQL, MariaDB and PostgreSQL, not of {}",
                    self.provider.display_name()
                )
            })
    }

    /// Runs `sql` through the client, from its standard input: a long statement doesn't fit
    /// Windows' command line, and names keep their accents. Rows by line, columns by tab.
    fn ask(&self, sql: &str) -> Result<String, String> {
        let engine = self.engine()?;
        let database = (engine == Engine::Postgres).then_some("postgres");
        self.ask_in(database, sql)
    }

    fn ask_in(&self, database: Option<&str>, sql: &str) -> Result<String, String> {
        let engine = self.engine()?;
        let mut client = self
            .provider
            .client(self.dirs, self.ports, database)
            .ok_or("there is no client for this server")?;
        let extra: &[&str] = if engine == Engine::Postgres {
            &[
                "--no-psqlrc",
                "--no-password",
                "--quiet",
                "--tuples-only",
                "--no-align",
                "--field-separator=\t",
                "--set=ON_ERROR_STOP=1",
            ]
        } else {
            &[
                "--batch",
                "--skip-column-names",
                "--default-character-set=utf8mb4",
            ]
        };
        client.args.extend(extra.iter().map(|a| (*a).to_owned()));
        if engine == Engine::Postgres {
            client
                .env
                .insert("PGCLIENTENCODING".to_owned(), "UTF8".to_owned());
        }
        run_with_input(&client, sql)
    }

    /// What the server says it is.
    ///
    /// # Errors
    /// It doesn't answer, or not with a version.
    pub fn server(&self) -> Result<Server, String> {
        let engine = self.engine()?;
        let answer = self.ask(if engine == Engine::Postgres {
            "SHOW server_version;"
        } else {
            "SELECT VERSION();"
        })?;
        Server::read(engine, &answer)
            .ok_or_else(|| format!("it answered {:?} when asked its version", answer.trim()))
    }

    /// What `database` holds and uses.
    ///
    /// # Errors
    /// The server doesn't answer, or has no such database.
    pub fn database(&self, database: &str) -> Result<(Database, Defaults), String> {
        check_source_name(database)?;
        let postgres = self.engine()? == Engine::Postgres;
        let answer = if postgres {
            self.ask_in(Some(database), PG_FACTS)?
        } else {
            let name = literal(database);
            self.ask(&MYSQL_FACTS.replace("{name}", &name))?
        };
        let (found, defaults) = facts(database, &answer);
        // MySQL answers for a database that isn't there with no `default` row.
        if !postgres && defaults.collation.is_empty() {
            return Err(format!("the server has no database called {database}"));
        }
        Ok((found, defaults))
    }

    /// The `FLOAT` columns of `database` with values `mysqldump` doesn't write as they are, by
    /// `table.column`, and how many (I-180). The server writes a `FLOAT` as text with six digits,
    /// and one can hold more: `10000.78` comes out as `10000.8`. Two dumps are rounded alike, so
    /// comparing them never shows it. Empty for `PostgreSQL`, which writes all of them.
    ///
    /// # Errors
    /// The server doesn't answer.
    pub fn rounded(&self, database: &str) -> Result<BTreeMap<String, u64>, String> {
        check_source_name(database)?;
        if self.engine()? == Engine::Postgres {
            return Ok(BTreeMap::new());
        }
        let mut tables: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for row in rows(&self.ask(&FLOATS.replace("{name}", &literal(database)))?) {
            let [table, column] = row.as_slice() else {
                return Err(format!("it answered {row:?} when asked for its columns"));
            };
            let columns = tables.entry(unescaped(table)).or_default();
            columns.push(unescaped(column));
        }
        if tables.is_empty() {
            return Ok(BTreeMap::new());
        }
        // One look at each table, whatever it has of them.
        let asked: Vec<String> = tables
            .iter()
            .map(|(table, columns)| {
                let sums: Vec<String> = columns.iter().map(|c| is_rounded(c)).collect();
                format!(
                    "SELECT {} FROM {}.{};",
                    sums.join(", "),
                    quoted(database),
                    quoted(table)
                )
            })
            .collect();
        let counts = rows(&self.ask(&asked.join("\n"))?);
        if counts.len() != tables.len() {
            return Err(format!(
                "it answered for {} of {} tables",
                counts.len(),
                tables.len()
            ));
        }
        let mut found = BTreeMap::new();
        for ((table, columns), row) in tables.iter().zip(&counts) {
            if row.len() != columns.len() {
                return Err(format!("it answered {row:?} when asked to count"));
            }
            for (column, count) in columns.iter().zip(row) {
                match count.parse::<u64>() {
                    Ok(0) => {}
                    Ok(count) => {
                        found.insert(format!("{table}.{column}"), count);
                    }
                    Err(_) => {
                        return Err(format!("it answered {count:?} when asked to count"));
                    }
                }
            }
        }
        Ok(found)
    }

    /// What tells this server from another one, whatever the address it is reached at: the same
    /// answer twice is one server (I-181).
    ///
    /// # Errors
    /// It doesn't answer.
    pub fn identity(&self) -> Result<String, String> {
        let answer = self.ask(if self.engine()? == Engine::Postgres {
            "SELECT current_setting('port') || '|' || extract(epoch FROM pg_postmaster_start_time());"
        } else {
            "SELECT CONCAT_WS('|', @@hostname, @@port, @@datadir);"
        })?;
        let answer = answer.trim();
        if answer.is_empty() {
            return Err("it didn't say which server it is".into());
        }
        Ok(answer.to_owned())
    }

    /// Which of `needs` this server doesn't have.
    ///
    /// # Errors
    /// The server doesn't answer.
    pub fn lacks(
        &self,
        needs: &BTreeSet<(String, String)>,
    ) -> Result<BTreeSet<(String, String)>, String> {
        if needs.is_empty() {
            return Ok(BTreeSet::new());
        }
        let has = rows(&self.ask(if self.engine()? == Engine::Postgres {
            "SELECT 'extension', name FROM pg_available_extensions;"
        } else {
            "SELECT 'storage engine', LOWER(engine) FROM information_schema.engines \
             WHERE support IN ('YES', 'DEFAULT'); \
             SELECT 'collation', collation_name FROM information_schema.collations;"
        })?);
        let has: BTreeSet<(&str, &str)> = has
            .iter()
            .filter_map(|r| Some((r.first()?.as_str(), r.get(1)?.as_str())))
            .collect();
        Ok(needs
            .iter()
            .filter(|(what, name)| {
                if has.contains(&(what.as_str(), name.to_lowercase().as_str())) {
                    return false;
                }
                // MariaDB lists some collations under a shorter name, and takes some of
                // MySQL's it doesn't list: it is asked to use this one.
                !(what == "collation" && self.takes_collation(name))
            })
            .cloned()
            .collect())
    }

    /// Whether the server knows `collation`, asked by using it.
    #[must_use]
    pub fn takes_collation(&self, collation: &str) -> bool {
        let Some((charset, _)) = collation.split_once('_') else {
            return false;
        };
        is_word(collation)
            && self
                .ask(&format!(
                    "SELECT CONVERT('a' USING {charset}) COLLATE {collation};"
                ))
                .is_ok()
    }

    /// The tool that writes `database` as SQL another server can load: as for `kiln db dump`,
    /// with binary values in hexadecimal, and nothing that needs an administrator's rights.
    ///
    /// # Errors
    /// The server has no such tool, or the name can't be given to it.
    pub fn dump(&self, database: &str) -> Result<Launch, String> {
        check_source_name(database)?;
        let mut launch = self
            .provider
            .dump(self.dirs, self.ports, Some(database))
            .ok_or("there is no dump tool for this server")?;
        let extra: &[&str] = if self.engine()? == Engine::Postgres {
            // The copy is UTF-8 whatever the source is (DBngin's can be WIN1252): written so,
            // the two dumps compare.
            &["--no-password", "--encoding=UTF8"]
        } else {
            &[
                "--hex-blob",
                "--no-tablespaces",
                "--default-character-set=utf8mb4",
            ]
        };
        // Options before the database, which is the last argument.
        launch
            .args
            .splice(0..0, extra.iter().map(|a| (*a).to_owned()));
        Ok(launch)
    }

    /// The client that loads a dump into `database`, stopping at the first error.
    ///
    /// # Errors
    /// The server has no client.
    pub fn load(&self, database: &str) -> Result<Launch, String> {
        let mut launch = self
            .provider
            .restore(self.dirs, self.ports, Some(database))
            .ok_or("there is no client for this server")?;
        if self.engine()? == Engine::Postgres {
            launch
                .args
                .extend(["--no-psqlrc".to_owned(), "--no-password".to_owned()]);
        } else {
            launch
                .args
                .insert(0, "--default-character-set=utf8mb4".to_owned());
        }
        Ok(launch)
    }

    /// Makes the empty `database`. False if there already is one. [`Self::set_defaults`] comes
    /// next.
    ///
    /// # Errors
    /// The server refused: nothing was made.
    pub fn make(&self, database: &str) -> Result<bool, String> {
        self.provider
            .create_database(self.dirs, self.ports, database)
            .ok_or("this server has no databases")?
    }

    /// What tells `database` from one made later under its name: `PostgreSQL`'s number for it, or
    /// for `MySQL` and `MariaDB`, which keep none, the identity of its folder in `data`. None
    /// when that can't be found out, as for a server whose data Kiln doesn't have.
    #[must_use]
    pub fn mark(&self, database: &str, data: Option<&std::path::Path>) -> Option<String> {
        if self.engine().ok()? == Engine::Postgres {
            check_source_name(database).ok()?;
            let sql = format!(
                "SELECT oid FROM pg_database WHERE datname = {};",
                literal(database)
            );
            let oid = self.ask(&sql).ok()?.trim().to_owned();
            return (!oid.is_empty()).then_some(oid);
        }
        // A folder's name has only these as they are.
        let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let name: String = database
            .chars()
            .map(|c| {
                if plain(c) {
                    c.to_string()
                } else {
                    format!("@{:04x}", c as u32)
                }
            })
            .collect();
        kiln_sys::file_id(&data?.join(name)).ok()
    }

    /// Gives `database`, which Kiln has just made, the character set the source has for new tables,
    /// which a dump doesn't say.
    ///
    /// # Errors
    /// The server refused.
    pub fn set_defaults(&self, database: &str, defaults: &Defaults) -> Result<(), String> {
        if is_word(&defaults.charset) && is_word(&defaults.collation) {
            self.ask(&format!(
                "ALTER DATABASE `{database}` CHARACTER SET {} COLLATE {};",
                defaults.charset, defaults.collation
            ))?;
        }
        Ok(())
    }
}

/// A `MySQL` or `MariaDB` database's character set for new tables; empty for `PostgreSQL`,
/// where Kiln's instances are UTF-8.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Defaults {
    pub charset: String,
    pub collation: String,
}

const MYSQL_FACTS: &str = "\
SELECT 'default', default_character_set_name, default_collation_name FROM information_schema.schemata WHERE schema_name = {name};
SELECT 'bytes', CAST(COALESCE(SUM(data_length + index_length), 0) AS UNSIGNED) FROM information_schema.tables WHERE table_schema = {name};
SELECT 'table', table_name, COALESCE(engine, ''), COALESCE(table_collation, '') FROM information_schema.tables WHERE table_schema = {name} AND table_type NOT LIKE '%VIEW%' AND table_type <> 'SEQUENCE';
SELECT DISTINCT 'collation', collation_name FROM information_schema.columns WHERE table_schema = {name} AND collation_name IS NOT NULL;
SELECT 'events', COUNT(*) FROM information_schema.events WHERE event_schema = {name};
";

/// Every `FLOAT` column a dump writes: a generated one is computed again. `DEFAULT_GENERATED` is
/// something else, a default that is an expression.
const FLOATS: &str = "\
SELECT c.table_name, c.column_name FROM information_schema.columns c JOIN information_schema.tables t ON t.table_schema = c.table_schema AND t.table_name = c.table_name WHERE c.table_schema = {name} AND c.data_type = 'float' AND c.extra NOT LIKE '%VIRTUAL GENERATED%' AND c.extra NOT LIKE '%STORED GENERATED%' AND c.extra NOT IN ('VIRTUAL', 'PERSISTENT') AND t.table_type NOT LIKE '%VIEW%' AND t.table_type <> 'SEQUENCE';
";

const PG_FACTS: &str = "\
SELECT 'bytes', pg_database_size(current_database());
SELECT 'table', n.nspname || '.' || c.relname FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace WHERE c.relkind IN ('r', 'p') AND c.relpersistence <> 't' AND n.nspname NOT IN ('pg_catalog', 'information_schema') AND NOT EXISTS (SELECT 1 FROM pg_depend d WHERE d.classid = 'pg_class'::regclass AND d.objid = c.oid AND d.deptype = 'e');
SELECT 'extension', extname FROM pg_extension WHERE extname <> 'plpgsql';
";

fn quoted(name: &str) -> String {
    format!("`{}`", name.replace('`', "``"))
}

/// What the client's `--batch` writes for a backslash, a tab, a line's end and a zero, undone.
fn unescaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '\\' => match chars.next() {
                Some('t') => '\t',
                Some('n') => '\n',
                Some('0') => '\0',
                Some(other) => other,
                None => '\\',
            },
            c => c,
        });
    }
    out
}

/// SQL that counts the values of a `FLOAT` column whose text is another `FLOAT` (I-180). `+0e0` is
/// all of a number's digits, on every version. The text reads back as the same number when it is
/// nearer than half a step to it; exactly half a step away, when the number is the even one of
/// the two; and below a power of two the step is half as wide.
fn is_rounded(column: &str) -> String {
    let column = quoted(column);
    let v = format!("({column}+0e0)");
    let apart = format!("ABS({v} - (CONCAT({column}, '')+0e0))");
    let step = format!("POW(2, GREATEST(-126, FLOOR(LOG2(ABS({v})))) - 23)");
    let power = format!("ROUND(LOG2(ABS({v})))");
    format!(
        "COALESCE(SUM(CASE WHEN ABS({v}) = POW(2, {power}) AND {power} > -126 AND ABS(CONCAT({column}, '')+0e0) < ABS({v}) \
         THEN {apart} > POW(2, {power} - 25) \
         ELSE {apart} > {step} / 2 OR ({apart} = {step} / 2 AND MOD(ABS({v}) / {step}, 2) = 1) END), 0)"
    )
}

/// Storage engines whose tables a consistent dump covers.
const TRANSACTIONAL: &[&str] = &["innodb", "rocksdb", "ndbcluster", "ndb"];

fn rows(answer: &str) -> Vec<Vec<String>> {
    answer
        .lines()
        .map(|l| {
            l.trim_end_matches('\r')
                .split('\t')
                .map(str::to_owned)
                .collect()
        })
        .collect()
}

/// Reads the answer to [`MYSQL_FACTS`] or [`PG_FACTS`].
fn facts(name: &str, answer: &str) -> (Database, Defaults) {
    let mut found = Database {
        name: name.to_owned(),
        ..Database::default()
    };
    let mut defaults = Defaults::default();
    let mut need = |what: &str, name: &str| {
        if !name.is_empty() {
            found.needs.insert((what.to_owned(), name.to_owned()));
        }
    };
    let (mut tables, mut unsafe_tables) = (Vec::new(), Vec::new());
    let (mut bytes, mut events) = (0, 0);
    for row in rows(answer) {
        let at = |i: usize| row.get(i).map(String::as_str).unwrap_or_default();
        match at(0) {
            "default" => {
                defaults = Defaults {
                    charset: at(1).to_owned(),
                    collation: at(2).to_owned(),
                };
                need("collation", at(2));
            }
            "bytes" => bytes = at(1).parse().unwrap_or(0),
            "events" => events = at(1).parse().unwrap_or(0),
            "table" => {
                tables.push(at(1).to_owned());
                need("storage engine", at(2));
                need("collation", at(3));
                if !at(2).is_empty() && !TRANSACTIONAL.contains(&at(2).to_lowercase().as_str()) {
                    unsafe_tables.push(at(1).to_owned());
                }
            }
            "collation" => need("collation", at(1)),
            "extension" => need("extension", at(1)),
            _ => {}
        }
    }
    found.tables = tables;
    found.unsafe_tables = unsafe_tables;
    found.bytes = bytes;
    found.events = events;
    (found, defaults)
}

/// Runs a client with `input` on its standard input: its output, or on failure the last lines
/// of its errors. What it warns about on success isn't part of the answer.
fn run_with_input(launch: &Launch, input: &str) -> Result<String, String> {
    let cannot = |e: std::io::Error| format!("cannot run {}: {e}", launch.program.display());
    let mut command = Command::new(&launch.program);
    command
        .args(&launch.args)
        .envs(&launch.env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().map_err(cannot)?;
    let feeding = child.stdin.take().map(|mut to| {
        let input = input.to_owned();
        // A client that can't log in exits without reading: its own error says why.
        std::thread::spawn(move || to.write_all(input.as_bytes()))
    });
    let output = child.wait_with_output().map_err(cannot)?;
    if let Some(feeding) = feeding {
        let _ = feeding.join();
    }
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(tail(&String::from_utf8_lossy(&output.stderr), 4))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mysql_databases_facts_are_read() {
        let (db, defaults) = facts(
            "shop",
            "default\tutf8mb4\tutf8mb4_unicode_ci\r\nbytes\t49152\r\n\
             table\tusers\tInnoDB\tutf8mb4_unicode_ci\r\ntable\told\tMyISAM\tlatin1_swedish_ci\r\n\
             collation\tutf8mb4_bin\r\nevents\t2\r\n",
        );
        assert_eq!((db.bytes, db.events), (49152, 2));
        assert_eq!(db.tables, ["users", "old"]);
        assert_eq!(db.unsafe_tables, ["old"]);
        assert_eq!(defaults.charset, "utf8mb4");
        let needs: Vec<_> = db
            .needs
            .iter()
            .map(|(w, n)| (w.as_str(), n.as_str()))
            .collect();
        assert_eq!(
            needs,
            [
                ("collation", "latin1_swedish_ci"),
                ("collation", "utf8mb4_bin"),
                ("collation", "utf8mb4_unicode_ci"),
                ("storage engine", "InnoDB"),
                ("storage engine", "MyISAM"),
            ]
        );
    }

    #[test]
    fn a_postgres_databases_facts_are_read() {
        let (db, defaults) = facts(
            "shop",
            "bytes\t7520771\ntable\tpublic.users\nextension\tpg_trgm\n",
        );
        assert_eq!(db.bytes, 7_520_771);
        assert_eq!(db.tables, ["public.users"]);
        assert_eq!(db.needs.len(), 1);
        assert_eq!(defaults, Defaults::default());
    }

    #[test]
    fn a_name_that_would_be_read_as_something_else_is_refused() {
        for fine in ["shop", "my shop", "shop.test", "café", "it's"] {
            assert_eq!(check_source_name(fine), Ok(()), "{fine}");
        }
        for bad in ["", "--all", "a=b", "postgres://x", "a\\b", "a\nb"] {
            assert!(check_source_name(bad).is_err(), "{bad}");
        }
        assert_eq!(literal("it's"), "'it''s'");
    }

    #[test]
    fn a_dump_for_another_server_has_its_options_before_the_database() {
        let dirs = InstanceDirs::new(std::path::Path::new("/k"), "mysql", "9.7.4", "mysql-9.7");
        for kind in ["mysql", "mariadb", "postgres"] {
            let provider = crate::provider(kind).unwrap();
            let ports = BTreeMap::from([(provider.ports()[0].role.to_owned(), 3307)]);
            let dump = Endpoint {
                provider,
                dirs: &dirs,
                ports: &ports,
            }
            .dump("shop")
            .unwrap();
            assert!(dump.args.last().unwrap().ends_with("shop"), "{dump:?}");
            assert!(dump.args.contains(&"--port=3307".to_owned()));
        }
    }
}
