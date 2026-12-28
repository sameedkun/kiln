//! A dump of a whole `PostgreSQL` server, loaded into one that has roles and databases of its own
//! (I-197). `pg_dumpall` makes every role, and every server has `postgres`: Kiln stops at the first
//! error, so such a dump never loaded.

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Cursor, Read};
use std::path::Path;
use std::process::{Command, Stdio};

use kiln_services::InstanceDirs;

/// The name at the start of `text`, as `pg_dumpall` writes names, and what follows it.
fn name_in(text: &str) -> Option<(String, &str)> {
    if let Some(quoted) = text.strip_prefix('"') {
        let mut name = String::new();
        let mut rest = quoted;
        loop {
            let (part, after) = rest.split_once('"')?;
            name.push_str(part);
            match after.strip_prefix('"') {
                Some(more) => {
                    name.push('"');
                    rest = more;
                }
                None => return Some((name, after)),
            }
        }
    }
    let end = text
        .find(|c: char| c.is_whitespace() || c == ';')
        .unwrap_or(text.len());
    (end > 0).then(|| (text[..end].to_owned(), &text[end..]))
}

/// Whether `line` makes one of `roles`, which are there, or sets its password and rights: those are
/// the server's own. With the password of another server's `postgres`, nobody could log in to this one.
fn is_about_a_role(line: &[u8], roles: &BTreeSet<String>) -> bool {
    let Ok(line) = std::str::from_utf8(line) else {
        return false;
    };
    let made = line.strip_prefix("CREATE ROLE ").and_then(name_in);
    let set = line
        .strip_prefix("ALTER ROLE ")
        .and_then(name_in)
        .filter(|(_, rest)| rest.starts_with(" WITH "));
    made.or(set).is_some_and(|(name, _)| roles.contains(&name))
}

/// `dump` without the statements about roles that are there already. They come first in it: from the
/// first other thing that is made or filled on, everything is handed on as it is.
pub(crate) struct WithoutRoles<R> {
    dump: BufReader<R>,
    roles: BTreeSet<String>,
    line: Cursor<Vec<u8>>,
    first_part: bool,
}

impl<R: Read> WithoutRoles<R> {
    pub(crate) fn new(dump: R, roles: BTreeSet<String>) -> Self {
        Self {
            dump: BufReader::with_capacity(1 << 20, dump),
            roles,
            line: Cursor::default(),
            first_part: true,
        }
    }
}

impl<R: Read> Read for WithoutRoles<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            let read = self.line.read(buf)?;
            if read > 0 || buf.is_empty() {
                return Ok(read);
            }
            if !self.first_part {
                return self.dump.read(buf);
            }
            let mut line = Vec::new();
            if self.dump.read_until(b'\n', &mut line)? == 0 {
                return Ok(0);
            }
            let makes = line.starts_with(b"CREATE ") && !line.starts_with(b"CREATE ROLE ");
            self.first_part =
                !makes && !line.starts_with(b"COPY ") && !line.starts_with(b"INSERT ");
            if !is_about_a_role(&line, &self.roles) {
                self.line = Cursor::new(line);
            }
        }
    }
}

/// The roles the server has.
pub(crate) fn roles(
    dirs: &InstanceDirs,
    ports: &std::collections::BTreeMap<String, u16>,
) -> Result<BTreeSet<String>, String> {
    let client = kiln_services::provider("postgres")
        .and_then(|p| p.client(dirs, ports, Some("postgres")))
        .ok_or("PostgreSQL has no client in Kiln")?;
    let mut command = Command::new(&client.program);
    command
        .args(&client.args)
        .args(["--no-psqlrc", "--no-align", "--tuples-only"])
        .args(["--command", "SELECT rolname FROM pg_roles"])
        .envs(&client.env)
        .env("PGCLIENTENCODING", "UTF8")
        .stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let cannot = |e: &str| format!("Kiln can't tell which roles the server has: {e}");
    let out = command.output().map_err(|e| cannot(&e.to_string()))?;
    if !out.status.success() {
        return Err(cannot(String::from_utf8_lossy(&out.stderr).trim_end()));
    }
    let said = String::from_utf8_lossy(&out.stdout);
    Ok(said.lines().map(str::to_owned).collect())
}

/// Those of `there` that `dump` makes without having dropped them: it would stop at the first one.
pub(crate) fn made_again(
    dump: impl Read,
    there: &BTreeSet<String>,
) -> std::io::Result<Vec<String>> {
    let mut dump = BufReader::with_capacity(1 << 20, dump);
    let mut line = Vec::new();
    let mut dropped = BTreeSet::new();
    let mut again = BTreeSet::new();
    let mut in_data = false;
    while {
        line.clear();
        dump.read_until(b'\n', &mut line)? > 0
    } {
        if in_data {
            in_data = line.trim_ascii_end() != b"\\.";
            continue;
        }
        if line.starts_with(b"COPY ") {
            in_data = line.trim_ascii_end().ends_with(b"FROM stdin;");
            continue;
        }
        let Ok(text) = std::str::from_utf8(&line) else {
            continue;
        };
        if let Some(name) = text.strip_prefix("DROP DATABASE ") {
            let name = name.strip_prefix("IF EXISTS ").unwrap_or(name);
            dropped.extend(name_in(name).map(|(name, _)| name));
        } else if let Some((name, _)) = text.strip_prefix("CREATE DATABASE ").and_then(name_in)
            && there.contains(&name)
            && !dropped.contains(&name)
        {
            again.insert(name);
        }
    }
    Ok(again.into_iter().collect())
}

/// Refuses `file` while the server has a database that it makes.
pub(crate) fn refuse_existing(name: &str, file: &Path) -> Result<(), String> {
    let (record, provider, dirs) = crate::dump::running(name)?;
    if record.kind != "postgres" {
        return Ok(());
    }
    let there = provider
        .list_databases(&dirs, &record.ports)
        .unwrap_or(Ok(Vec::new()))?
        .into_iter()
        .map(|(db, _)| db)
        .collect();
    crate::out::step("Looking at the databases in the file");
    let again = std::fs::File::open(file)
        .and_then(|dump| made_again(dump, &there))
        .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let Some(first) = again.first() else {
        return Ok(());
    };
    Err(format!(
        "{name} has {} already, and a dump of a whole PostgreSQL replaces no database. Nothing was loaded. Delete it first (`kiln db drop {name} {first}`, which keeps a snapshot), or load the file into a server without it",
        again.join(", "),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|n| (*n).to_owned()).collect()
    }

    #[test]
    fn a_servers_own_roles_stay_as_they_are_and_the_others_are_made() {
        let dump = "SET x = 1;\r\n\
            CREATE ROLE app;\r\nALTER ROLE app WITH LOGIN PASSWORD 'a';\r\n\
            CREATE ROLE new;\r\nALTER ROLE new WITH LOGIN PASSWORD 'n';\r\n\
            CREATE ROLE postgres;\r\nALTER ROLE postgres WITH SUPERUSER PASSWORD 'theirs';\r\n\
            ALTER ROLE postgres SET search_path TO x;\r\n\
            CREATE ROLE \"my \"\"own\"\"\";\r\n\
            \\connect shop\r\n\
            COPY public.t (v) FROM stdin;\r\nCREATE ROLE postgres;\r\n\\.\r\n";
        let mut out = String::new();
        WithoutRoles::new(dump.as_bytes(), set(&["postgres", "app", "my \"own\""]))
            .read_to_string(&mut out)
            .unwrap();
        assert_eq!(
            out,
            "SET x = 1;\r\n\
            CREATE ROLE new;\r\nALTER ROLE new WITH LOGIN PASSWORD 'n';\r\n\
            ALTER ROLE postgres SET search_path TO x;\r\n\
            \\connect shop\r\n\
            COPY public.t (v) FROM stdin;\r\nCREATE ROLE postgres;\r\n\\.\r\n"
        );
    }

    #[test]
    fn a_dump_that_makes_a_database_the_server_has_is_told_from_one_that_replaces_it() {
        let there = set(&["shop", "my-blog"]);
        let again = |dump: &str| made_again(dump.as_bytes(), &there).unwrap();
        assert_eq!(
            again(
                "CREATE DATABASE shop WITH TEMPLATE = template0;\nCREATE DATABASE \"my-blog\" WITH X;\nCREATE DATABASE shop2 WITH X;\n"
            ),
            ["my-blog", "shop"]
        );
        for fine in [
            "CREATE DATABASE news WITH X;\n",
            "DROP DATABASE shop;\nCREATE DATABASE shop WITH X;\n",
            "DROP DATABASE IF EXISTS \"my-blog\";\nCREATE DATABASE \"my-blog\";\n",
            "COPY t (v) FROM stdin;\nCREATE DATABASE shop is what a text says\n\\.\n",
        ] {
            assert_eq!(again(fine), Vec::<String>::new(), "{fine}");
        }
    }
}
