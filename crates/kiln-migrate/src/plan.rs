//! Whether a database fits where it is going, found out before anything is made there (ADR 0097
//! §2). What the destination supports is asked of the destination itself, never looked up in a
//! table of versions kept here: a table would be wrong with the next release.

use std::collections::{BTreeMap, BTreeSet};

use crate::Engine;

/// A server, from what it says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub engine: Engine,
    pub major: u32,
    pub minor: u32,
}

impl Server {
    /// From the answer to `SELECT VERSION()` (`8.0.36`, `11.8.9-MariaDB`) or `SHOW
    /// server_version` (`16.4 (Debian …)`). The answer decides between `MySQL` and `MariaDB`,
    /// whichever of the two the user said it is.
    #[must_use]
    pub fn read(engine: Engine, version: &str) -> Option<Self> {
        let version = version.trim();
        let engine = if engine == Engine::Postgres {
            engine
        } else if version.to_ascii_lowercase().contains("mariadb") {
            Engine::Mariadb
        } else {
            Engine::Mysql
        };
        // An old MariaDB may put `5.5.5-` before its own version, for old clients.
        let version = match version.strip_prefix("5.5.5-") {
            Some(rest) if engine == Engine::Mariadb => rest,
            _ => version,
        };
        let mut numbers = version
            .split(|c: char| !c.is_ascii_digit())
            .map(str::parse::<u32>);
        let major = numbers.next()?.ok()?;
        let minor = numbers.next().and_then(Result::ok).unwrap_or(0);
        Some(Self {
            engine,
            major,
            minor,
        })
    }

    /// `MySQL 8.4`, `PostgreSQL 18`.
    #[must_use]
    pub fn name(&self) -> String {
        if self.engine == Engine::Postgres {
            format!("{} {}", self.engine.name(), self.major)
        } else {
            format!("{} {}.{}", self.engine.name(), self.major, self.minor)
        }
    }
}

/// What stands in the way, and what doesn't but should be known.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fit {
    /// Each a reason it can't be copied.
    pub blockers: Vec<String>,
    pub notes: Vec<String>,
}

/// Whether databases can go from one server to another at all.
#[must_use]
pub fn servers(from: &Server, to: &Server) -> Fit {
    let mut fit = Fit::default();
    let older = (to.major, to.minor) < (from.major, from.minor);
    match (from.engine, to.engine) {
        (Engine::Postgres, Engine::Postgres) => {
            // pg_dump refuses a server newer than itself, and a newer pg_dump's file isn't
            // promised to load into an older server.
            if to.major < from.major {
                fit.blockers.push(format!(
                    "{} is older than {}: PostgreSQL's tools only copy to the same version or a newer one",
                    to.name(),
                    from.name()
                ));
            }
        }
        (Engine::Postgres, _) | (_, Engine::Postgres) => fit.blockers.push(format!(
            "{} and {} don't read each other's databases",
            from.name(),
            to.name()
        )),
        (a, b) if a != b => fit.notes.push(format!(
            "{} and {} are close, not the same: Kiln checks the copy, but test your project on it before you rely on it",
            from.name(),
            to.name()
        )),
        _ if older => fit.notes.push(format!(
            "{} is older than {}: a database that uses something newer won't load, and then nothing is kept of the copy",
            to.name(),
            from.name()
        )),
        _ => {}
    }
    fit
}

/// What the source says about one database.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Database {
    pub name: String,
    pub bytes: u64,
    pub tables: Vec<String>,
    /// `MySQL` and `MariaDB`: tables whose storage engine has no transactions (`MyISAM`).
    pub unsafe_tables: Vec<String>,
    /// Scheduled events (`MySQL`, `MariaDB`).
    pub events: u64,
    /// `FLOAT` columns with values the dump tool rounds, and how many (I-180).
    pub rounded: BTreeMap<String, u64>,
    /// What it uses that the destination may not have: `("collation", "utf8mb4_uca1400_ai_ci")`,
    /// `("storage engine", "Aria")`, `("extension", "postgis")`.
    pub needs: BTreeSet<(String, String)>,
}

/// Whether `database` can go to a server that has everything but `missing`.
#[must_use]
pub fn database(database: &Database, missing: &BTreeSet<(String, String)>, to: &Server) -> Fit {
    let mut fit = Fit::default();
    for (what, name) in database.needs.intersection(missing) {
        fit.blockers.push(format!(
            "it uses the {what} {name}, which {} lacks",
            to.name()
        ));
    }
    if to.engine.is_mysql_like() {
        // MySQL on Windows keeps table names in lower case, so the second would replace the first.
        let mut seen = BTreeSet::new();
        for table in &database.tables {
            if !seen.insert(table.to_lowercase()) {
                fit.blockers.push(format!(
                    "it has two tables called {} that differ only in capitals, which can't both be kept here",
                    table.to_lowercase()
                ));
            }
        }
    }
    if !database.unsafe_tables.is_empty() {
        fit.notes.push(format!(
            "{} no transactions, so stop what writes to {} while copying",
            match database.unsafe_tables.as_slice() {
                [one] => format!("the table {one} has"),
                many => format!("{} tables have", many.len()),
            },
            if database.unsafe_tables.len() == 1 {
                "it"
            } else {
                "them"
            },
        ));
    }
    if database.events > 0 {
        fit.notes.push(format!(
            "its {} scheduled event(s) come along, and run on each server whose event scheduler is on: MySQL's is from version 8 on, unless you turned it off",
            database.events
        ));
    }
    if let Some(what) = rounded(&database.rounded) {
        fit.notes
            .push(format!("{what} will be rounded in the copy"));
    }
    fit
}

/// `3 value(s) with more than six digits in FLOAT columns (prices.amount)`: what a dump by the
/// server's own tool doesn't keep as it is. None when there are none.
#[must_use]
pub fn rounded(columns: &BTreeMap<String, u64>) -> Option<String> {
    let names: Vec<&str> = columns.keys().map(String::as_str).collect();
    let shown = match names.as_slice() {
        [] => return None,
        [first, second, third, _, ..] => {
            format!("{first}, {second}, {third} and {} more", names.len() - 3)
        }
        few => few.join(", "),
    };
    Some(format!(
        "{} value(s) with more than six digits in FLOAT columns ({shown})",
        columns.values().sum::<u64>()
    ))
}

/// What a copy's name on the destination means for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// Nothing there has that name.
    Free,
    /// Kiln made it for a copy that never finished: it can be made again.
    Unfinished,
    /// It's someone's database. Never replaced.
    Taken,
}

/// Whether the name is free, given what's there and what Kiln noted before it started a copy.
#[must_use]
pub fn target(exists: bool, noted_unfinished: bool) -> Target {
    match (exists, noted_unfinished) {
        (false, _) => Target::Free,
        (true, true) => Target::Unfinished,
        (true, false) => Target::Taken,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(engine: Engine, version: &str) -> Server {
        Server::read(engine, version).unwrap()
    }

    #[test]
    fn a_server_is_what_it_says_it_is() {
        assert_eq!(server(Engine::Mysql, "8.0.36\r\n").name(), "MySQL 8.0");
        assert_eq!(
            server(Engine::Mysql, "10.4.32-MariaDB").name(),
            "MariaDB 10.4"
        );
        assert_eq!(
            server(Engine::Mariadb, "5.5.5-10.6.12-MariaDB-log").name(),
            "MariaDB 10.6"
        );
        assert_eq!(server(Engine::Mariadb, "9.7.4").name(), "MySQL 9.7");
        assert_eq!(
            server(Engine::Postgres, "16.4 (Debian 16.4-1)").name(),
            "PostgreSQL 16"
        );
        assert_eq!(server(Engine::Postgres, "18beta1").major, 18);
        assert_eq!(Server::read(Engine::Mysql, "nonsense"), None);
    }

    #[test]
    fn postgres_goes_to_the_same_version_or_newer() {
        let (old, new) = (
            server(Engine::Postgres, "16.4"),
            server(Engine::Postgres, "18.6"),
        );
        assert_eq!(servers(&old, &new), Fit::default());
        assert_eq!(servers(&new, &new), Fit::default());
        assert_eq!(servers(&new, &old).blockers.len(), 1);
    }

    #[test]
    fn mysql_and_mariadb_may_mix_with_a_warning_but_not_with_postgres() {
        let mysql = server(Engine::Mysql, "8.4.13");
        let newer = server(Engine::Mysql, "9.7.4");
        let mariadb = server(Engine::Mariadb, "11.8.9-MariaDB");
        let postgres = server(Engine::Postgres, "18.6");
        assert_eq!(servers(&mysql, &newer), Fit::default());
        for (from, to) in [(&newer, &mysql), (&mariadb, &mysql), (&mysql, &mariadb)] {
            let fit = servers(from, to);
            assert!(fit.blockers.is_empty() && fit.notes.len() == 1, "{fit:?}");
        }
        assert_eq!(servers(&mysql, &postgres).blockers.len(), 1);
        assert_eq!(servers(&postgres, &mariadb).blockers.len(), 1);
    }

    #[test]
    fn what_the_destination_lacks_stops_only_a_database_that_uses_it() {
        let need = |what: &str, name: &str| (what.to_owned(), name.to_owned());
        let missing = BTreeSet::from([need("collation", "utf8mb4_uca1400_ai_ci")]);
        let to = server(Engine::Mysql, "9.7.4");
        let mut shop = Database {
            name: "shop".into(),
            needs: BTreeSet::from([need("collation", "utf8mb4_unicode_ci")]),
            ..Database::default()
        };
        assert_eq!(database(&shop, &missing, &to), Fit::default());
        shop.needs
            .insert(need("collation", "utf8mb4_uca1400_ai_ci"));
        assert_eq!(
            database(&shop, &missing, &to).blockers,
            ["it uses the collation utf8mb4_uca1400_ai_ci, which MySQL 9.7 lacks"]
        );
    }

    #[test]
    fn tables_that_differ_only_in_capitals_are_refused() {
        let db = Database {
            tables: vec!["Users".into(), "users".into()],
            ..Database::default()
        };
        let none = BTreeSet::new();
        let fit = database(&db, &none, &server(Engine::Mysql, "9.7.4"));
        assert_eq!(fit.blockers.len(), 1);
        let fit = database(&db, &none, &server(Engine::Postgres, "18.6"));
        assert_eq!(fit, Fit::default());
    }

    #[test]
    fn a_database_that_isnt_kilns_unfinished_copy_is_never_replaced() {
        assert_eq!(target(false, false), Target::Free);
        assert_eq!(target(false, true), Target::Free);
        assert_eq!(target(true, true), Target::Unfinished);
        assert_eq!(target(true, false), Target::Taken);
    }
}
