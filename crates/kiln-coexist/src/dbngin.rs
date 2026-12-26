//! The database servers `DBngin` manages on Windows, from the list it keeps ([ADR 0097] §1).
//!
//! The file and its keys are as `DBngin` 3.2 writes them; it documents neither, so anything that
//! doesn't read is left out rather than guessed at. Its `Status` isn't used: it says "stopping"
//! long after a server has gone. Whether one runs is for its port to say.
//!
//! [ADR 0097]: ../../../docs/adr/0097-copying-databases.md

use std::path::{Path, PathBuf};

/// `%LOCALAPPDATA%\com.tinyapp.DBngin`.
pub const FOLDER: &str = "com.tinyapp.DBngin";

/// One of its servers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub name: String,
    /// As `DBngin` calls it: `mysql`, `mariadb`, `postgresql`, `redis`, …
    pub engine: String,
    pub version: String,
    pub port: u16,
    /// Its programs' folder, with `bin` in it.
    pub programs: PathBuf,
}

impl Server {
    /// The Kiln service that reads it, for the engines Kiln copies databases from.
    #[must_use]
    pub fn kind(&self) -> Option<&'static str> {
        match self.engine.to_ascii_lowercase().as_str() {
            "mysql" => Some("mysql"),
            "mariadb" => Some("mariadb"),
            "postgresql" | "postgres" => Some("postgres"),
            "redis" => Some("redis"),
            "mongodb" => Some("mongodb"),
            _ => None,
        }
    }
}

/// The servers in the text of `Data\DBEngines.json`.
///
/// # Errors
/// It isn't the list this reads.
pub fn parse(text: &str) -> Result<Vec<Server>, String> {
    let list: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("its list of servers doesn't read: {e}"))?;
    let entries = list
        .as_array()
        .ok_or("its list of servers isn't written as Kiln knows it")?;
    Ok(entries
        .iter()
        .filter_map(|e| {
            let word = |key: &str| e[key].as_str().filter(|v| !v.is_empty());
            // The port is a string.
            let port = word("Port")
                .and_then(|p| p.parse().ok())
                .or_else(|| u16::try_from(e["Port"].as_u64()?).ok())?;
            Some(Server {
                name: word("Name")?.to_owned(),
                engine: word("Type")?.to_owned(),
                version: word("Version").unwrap_or_default().to_owned(),
                port,
                programs: PathBuf::from(word("BinPath").unwrap_or_default()),
            })
        })
        .collect())
}

/// The servers `DBngin` in `folder` (see [`FOLDER`]) manages; none if it has no list yet.
///
/// # Errors
/// The list can't be read.
pub fn servers(folder: &Path) -> Result<Vec<Server>, String> {
    let file = folder.join("Data").join("DBEngines.json");
    match std::fs::read_to_string(&file) {
        Ok(text) => parse(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("cannot read {}: {e}", file.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_servers_are_read_and_a_broken_entry_left_out() {
        let text = r#"[
            {"ID":"1","Name":"Main","Type":"mysql","Version":"8.4.2","Port":"3306","SocketPath":"",
             "DBPath":"E:\\data","BinPath":"C:\\x\\Binaries\\mysql\\8.4.2","Status":"stopping"},
            {"Name":"Cache","Type":"redis","Version":"8.8.0","Port":"6379","BinPath":""},
            {"Name":"Pg","Type":"postgresql","Version":"17.6","Port":5433},
            {"Name":"No port","Type":"mysql","Port":""},
            "nonsense"
        ]"#;
        let servers = parse(text).unwrap();
        let found: Vec<_> = servers
            .iter()
            .map(|s| (s.name.as_str(), s.kind(), s.port))
            .collect();
        assert_eq!(
            found,
            [
                ("Main", Some("mysql"), 3306),
                ("Cache", Some("redis"), 6379),
                ("Pg", Some("postgres"), 5433),
            ]
        );
        assert_eq!(
            servers[0].programs,
            PathBuf::from(r"C:\x\Binaries\mysql\8.4.2")
        );
    }

    #[test]
    fn a_list_written_another_way_is_an_error_and_a_missing_one_isnt() {
        assert!(parse("{}").is_err());
        assert!(parse("not json").is_err());
        assert_eq!(parse("[]"), Ok(Vec::new()));
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(servers(dir.path()), Ok(Vec::new()));
    }
}
