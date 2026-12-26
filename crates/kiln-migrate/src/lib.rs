//! Copying databases from one server to another ([ADR 0097]), whoever runs the source: Herd,
//! `DBngin`, XAMPP, a container, a Windows service or Kiln itself.
//!
//! This crate is the part that needs no server, so that all of it is tested without one:
//!
//! - [`plan`]: whether a source fits a destination, and what the user should know first.
//! - [`containers`]: the servers `docker ps` and `podman ps` list.
//! - [`contents`]: what a dump holds, table by table, read as a stream.
//! - [`rewrite`]: the few lines of a dump that can't be loaded elsewhere as they are.
//!
//! Running the servers' own tools is `kiln-cli`'s business.
//!
//! [ADR 0097]: ../../../docs/adr/0097-copying-databases.md

pub mod containers;
pub mod contents;
pub mod plan;
pub mod rewrite;

/// Which dialect a server speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Mysql,
    Mariadb,
    Postgres,
    /// Redis, and Valkey, which reads and writes as it does.
    Redis,
    Mongodb,
}

impl Engine {
    /// The engine of a Kiln service kind.
    #[must_use]
    pub fn of_kind(kind: &str) -> Option<Self> {
        match kind {
            "mysql" => Some(Self::Mysql),
            "mariadb" => Some(Self::Mariadb),
            "postgres" => Some(Self::Postgres),
            "redis" => Some(Self::Redis),
            "mongodb" => Some(Self::Mongodb),
            _ => None,
        }
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Mysql => "MySQL",
            Self::Mariadb => "MariaDB",
            Self::Postgres => "PostgreSQL",
            Self::Redis => "Redis",
            Self::Mongodb => "MongoDB",
        }
    }

    /// The Kiln service kind that is this engine.
    #[must_use]
    pub fn kind(self) -> &'static str {
        match self {
            Self::Mysql => "mysql",
            Self::Mariadb => "mariadb",
            Self::Postgres => "postgres",
            Self::Redis => "redis",
            Self::Mongodb => "mongodb",
        }
    }

    /// The port it usually listens on.
    #[must_use]
    pub fn port(self) -> u16 {
        match self {
            Self::Mysql | Self::Mariadb => 3306,
            Self::Postgres => 5432,
            Self::Redis => 6379,
            Self::Mongodb => 27017,
        }
    }

    /// Whether its databases are copied as SQL.
    #[must_use]
    pub fn is_sql(self) -> bool {
        self.is_mysql_like() || self == Self::Postgres
    }

    /// Whether it writes and reads `MySQL`'s SQL.
    #[must_use]
    pub fn is_mysql_like(self) -> bool {
        matches!(self, Self::Mysql | Self::Mariadb)
    }
}
