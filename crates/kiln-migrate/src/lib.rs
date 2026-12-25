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
}

impl Engine {
    /// The engine of a Kiln service kind.
    #[must_use]
    pub fn of_kind(kind: &str) -> Option<Self> {
        match kind {
            "mysql" => Some(Self::Mysql),
            "mariadb" => Some(Self::Mariadb),
            "postgres" => Some(Self::Postgres),
            _ => None,
        }
    }

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Mysql => "MySQL",
            Self::Mariadb => "MariaDB",
            Self::Postgres => "PostgreSQL",
        }
    }

    /// Whether it writes and reads `MySQL`'s SQL.
    #[must_use]
    pub fn is_mysql_like(self) -> bool {
        matches!(self, Self::Mysql | Self::Mariadb)
    }
}
