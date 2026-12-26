//! The lines of a `MySQL` or `MariaDB` dump that can't be loaded elsewhere as they are (ADR 0097
//! §3). Only these, and never inside a row:
//!
//! - `mariadb-dump`'s first line, which turns on a mode only `MariaDB`'s client has. `MySQL`'s
//!   client stops at it.
//! - `DEFINER=` accounts of views, triggers, routines and events. An account that doesn't exist
//!   on the destination leaves them there but failing when used (error 1449), so they become
//!   the account that loads them.
//! - The collation a view, trigger or routine was made under, when the destination lacks it: a
//!   newer `MariaDB` writes its own on every one, and `MySQL` stops at it.
//! - `NO_AUTO_CREATE_USER` in the mode a trigger or routine was made under, for `MySQL` 8 and later:
//!   they have it no more and stop at it, while 5.7 and `MariaDB` write it on every one. It only
//!   ever changed what `GRANT` does. `MariaDB` keeps it: without it, a routine's `GRANT` to an
//!   account that isn't there would make one (I-182).
//! - ``ALTER DATABASE `name` ``, around a trigger or routine made when its database had another
//!   collation: under another name, it would change the database that has the first (I-123).

use std::io::{BufRead, Read};

/// What was changed in a dump on its way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Changes {
    /// Views, triggers, routines and events whose account was replaced.
    pub definers: u64,
    /// How often a collation the destination lacks was replaced by its character set's Unicode one.
    pub collations: u64,
    /// How often a mode the destination lacks was left out.
    pub modes: u64,
}

/// Whether the destination has a collation.
type Has<'a> = Box<dyn FnMut(&str) -> bool + Send + 'a>;

/// A dump, read through the changes.
pub struct Portable<'a, R> {
    dump: R,
    /// For another server: its accounts and collations. None for a file loaded as it is, but
    /// under any name.
    has: Option<Has<'a>>,
    /// The destination has `NO_AUTO_CREATE_USER` no more.
    drop_old_mode: bool,
    /// What ends a statement now, as the client reading the dump sees it.
    delimiter: Vec<u8>,
    line: Vec<u8>,
    at: usize,
    first: bool,
    /// The last line ended inside a statement of rows, or a routine's body.
    skip: Skip,
    changes: Changes,
}

impl<R> std::fmt::Debug for Portable<'_, R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Portable")
            .field("changes", &self.changes)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Skip {
    No,
    /// In an `INSERT` whose rows go on over more lines (`mariadb-dump`).
    Rows,
    /// After a `CREATE` that ends in the `DELIMITER` of its block: the rest is the user's own code.
    Body,
}

impl<'a, R: BufRead> Portable<'a, R> {
    /// For a server that may lack the source's accounts, and the collations `has` denies.
    pub fn new(dump: R, has: impl FnMut(&str) -> bool + Send + 'a) -> Self {
        Self::with(dump, Some(Box::new(has)))
    }

    /// Only so that it can be loaded under another name: accounts and collations stay.
    pub fn renamed(dump: R) -> Self {
        Self::with(dump, None)
    }

    fn with(dump: R, has: Option<Has<'a>>) -> Self {
        Self {
            dump,
            has,
            drop_old_mode: false,
            delimiter: b";".to_vec(),
            line: Vec::new(),
            at: 0,
            first: true,
            skip: Skip::No,
            changes: Changes::default(),
        }
    }

    /// For a destination that is `MySQL` 8 or later.
    #[must_use]
    pub fn without_old_modes(mut self) -> Self {
        self.drop_old_mode = true;
        self
    }

    #[must_use]
    pub fn changes(&self) -> Changes {
        self.changes
    }

    /// The next line, changed if it must be; false at the end.
    fn next_line(&mut self) -> std::io::Result<bool> {
        self.at = 0;
        loop {
            self.line.clear();
            if self.dump.read_until(b'\n', &mut self.line)? == 0 {
                return Ok(false);
            }
            let first = std::mem::take(&mut self.first);
            if first && is_sandbox(&self.line) {
                continue;
            }
            break;
        }
        match self.skip {
            // A row's line ends in `,` until the statement's last, which ends in `;`: a line
            // break inside a value is written as \n.
            Skip::Rows => {
                if self.line.trim_ascii_end().ends_with(b";") {
                    self.skip = Skip::No;
                }
            }
            Skip::Body => {
                // Where the client ends it too. Between events there is no `DELIMITER ;`, and a line
                // like it can be in a comment of the user's.
                if self.ends_statement() {
                    self.skip = Skip::No;
                }
            }
            Skip::No if self.line.starts_with(DELIMITER) => {
                let word = self.line[DELIMITER.len()..].trim_ascii();
                if !word.is_empty() {
                    self.delimiter = word.to_vec();
                }
            }
            Skip::No if self.line.starts_with(b"INSERT INTO ") => {
                if !self.line.trim_ascii_end().ends_with(b";") {
                    self.skip = Skip::Rows;
                }
            }
            Skip::No if self.line.starts_with(ALTER_DATABASE) => {
                // Without a name, it is the database being loaded into.
                if let Some(rest) = after_quoted(&self.line[ALTER_DATABASE.len()..]) {
                    let mut line = ALTER_DATABASE.trim_ascii_end().to_vec();
                    line.extend_from_slice(rest);
                    self.line = line;
                }
                self.known_collation(b" COLLATE ");
            }
            Skip::No if is_collation_connection(&self.line) => self.known_collation(b"= "),
            Skip::No if self.drop_old_mode && self.line.starts_with(SQL_MODE) => {
                if let Some(changed) = without_old_mode(&self.line) {
                    self.line = changed;
                    self.changes.modes += 1;
                }
            }
            Skip::No => {
                if self.has.is_some()
                    && has_definer(&self.line)
                    && let Some(changed) = without_definer(&self.line)
                {
                    self.line = changed;
                    self.changes.definers += 1;
                }
                // Past the block's CREATE line, whether it named an account or not.
                let begins = self.line.starts_with(b"CREATE DEFINER=")
                    || self.line.starts_with(b"CREATE PROCEDURE ")
                    || self.line.starts_with(b"CREATE FUNCTION ")
                    || self.line.starts_with(b"/*!50003 CREATE*/")
                    || self.line.starts_with(b"/*!50106 CREATE*/");
                if begins && !self.ends_statement() {
                    self.skip = Skip::Body;
                }
            }
        }
        Ok(true)
    }
}

impl<R: BufRead> Portable<'_, R> {
    fn ends_statement(&self) -> bool {
        self.line.trim_ascii_end().ends_with(&self.delimiter)
    }

    /// The collation after `mark` replaced, if the destination lacks it.
    fn known_collation(&mut self, mark: &[u8]) {
        let Some(has) = &mut self.has else {
            return;
        };
        let Some(at) = self.line.windows(mark.len()).position(|w| w == mark) else {
            return;
        };
        let start = at + mark.len();
        let len = self.line[start..]
            .iter()
            .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_')
            .count();
        let Ok(name) = std::str::from_utf8(&self.line[start..start + len]) else {
            return;
        };
        // Only Unicode's character sets have collations one of the two servers lacks, and all of
        // them have this one on both. `@saved_col_connection` has no character set, nor has `binary`.
        let Some((charset, _)) = name.split_once('_') else {
            return;
        };
        if has(name) {
            return;
        }
        let known = format!("{charset}_unicode_ci");
        self.line.splice(start..start + len, known.into_bytes());
        self.changes.collations += 1;
    }
}

impl<R: BufRead> Read for Portable<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.at == self.line.len() && !self.next_line()? {
            self.line.clear();
            return Ok(0);
        }
        let n = buf.len().min(self.line.len() - self.at);
        buf[..n].copy_from_slice(&self.line[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

/// `/*!999999\- enable the sandbox mode */` or `/*M!999999\- …`, as newer versions write it.
fn is_sandbox(line: &[u8]) -> bool {
    line.starts_with(b"/*!999999\\-") || line.starts_with(b"/*M!999999\\-")
}

const ALTER_DATABASE: &[u8] = b"ALTER DATABASE ";

const DELIMITER: &[u8] = b"DELIMITER ";

/// `/*!50001 SET collation_connection      = utf8mb4_unicode_ci */;`, for a view, or with 50003
/// for the rest.
fn is_collation_connection(line: &[u8]) -> bool {
    line.starts_with(b"/*!50001 SET collation_connection ")
        || line.starts_with(b"/*!50003 SET collation_connection ")
}

/// `/*!50003 SET sql_mode              = 'STRICT_TRANS_TABLES,NO_AUTO_CREATE_USER' */ ;`
const SQL_MODE: &[u8] = b"/*!50003 SET sql_mode ";

/// The line without `NO_AUTO_CREATE_USER` in its list; `None` if it isn't there.
fn without_old_mode(line: &[u8]) -> Option<Vec<u8>> {
    const OLD: &[u8] = b"NO_AUTO_CREATE_USER";
    let at = line.windows(OLD.len()).position(|w| w == OLD)?;
    let (mut before, mut after) = (&line[..at], &line[at + OLD.len()..]);
    // With one of the commas beside it.
    if let Some(rest) = after.strip_prefix(b",") {
        after = rest;
    } else if let Some(rest) = before.strip_suffix(b",") {
        before = rest;
    }
    Some([before, after].concat())
}

/// Whether the dump tool itself wrote a `DEFINER=` on this line: these are how its statements
/// start.
fn has_definer(line: &[u8]) -> bool {
    line.starts_with(b"/*!50013 DEFINER=")
        || line.starts_with(b"CREATE DEFINER=")
        || line.starts_with(b"/*!50003 CREATE*/ /*!50017 DEFINER=")
        || line.starts_with(b"/*!50003 CREATE*/ /*!50020 DEFINER=")
        || line.starts_with(b"/*!50106 CREATE*/ /*!50117 DEFINER=")
}

/// The line with its first ``DEFINER=`user`@`host` `` as `DEFINER=CURRENT_USER`; `None` if it
/// isn't written like that.
fn without_definer(line: &[u8]) -> Option<Vec<u8>> {
    const WORD: &[u8] = b"DEFINER=";
    let start = line.windows(WORD.len()).position(|w| w == WORD)? + WORD.len();
    let user = after_quoted(&line[start..])?;
    let host = after_quoted(user.strip_prefix(b"@")?)?;
    let mut out = line[..start].to_vec();
    out.extend_from_slice(b"CURRENT_USER");
    out.extend_from_slice(host);
    Some(out)
}

/// What follows the backquoted name `bytes` starts with.
fn after_quoted(bytes: &[u8]) -> Option<&[u8]> {
    let mut rest = bytes.strip_prefix(b"`")?;
    loop {
        let at = rest.iter().position(|b| *b == b'`')?;
        rest = &rest[at + 1..];
        match rest.strip_prefix(b"`") {
            Some(after) => rest = after,
            None => return Some(rest),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn portable(dump: &str) -> (String, u64) {
        let mut reader = Portable::new(dump.as_bytes(), |c| !c.contains("uca1400"));
        let mut out = String::new();
        reader.read_to_string(&mut out).unwrap();
        (out, reader.changes().definers)
    }

    #[test]
    fn mariadbs_sandbox_line_goes_and_the_rest_stays() {
        let rest = "-- MariaDB dump\nCREATE TABLE `t` (\n";
        for first in [
            "/*!999999\\- enable the sandbox mode */ \n",
            "/*M!999999\\- enable the sandbox mode */ \r\n",
        ] {
            assert_eq!(portable(&format!("{first}{rest}")), (rest.to_owned(), 0));
        }
        assert_eq!(portable(rest), (rest.to_owned(), 0));
        assert_eq!(portable(""), (String::new(), 0));
    }

    #[test]
    fn accounts_become_the_one_that_loads() {
        let (out, changed) = portable(
            "/*!50013 DEFINER=`app`@`%` SQL SECURITY DEFINER */\n\
             DELIMITER ;;\n\
             /*!50003 CREATE*/ /*!50017 DEFINER=`a``b`@`localhost`*/ /*!50003 TRIGGER `t` BEFORE INSERT ON `u` FOR EACH ROW BEGIN\n\
             /*!50013 DEFINER=`mine`@`x` SQL SECURITY DEFINER */\n\
             END */;;\n\
             DELIMITER ;\n\
             DELIMITER ;;\n\
             CREATE DEFINER=`app`@`%` PROCEDURE `p`()\n\
             END ;;\n",
        );
        assert_eq!(changed, 3);
        assert_eq!(
            out,
            "/*!50013 DEFINER=CURRENT_USER SQL SECURITY DEFINER */\n\
             DELIMITER ;;\n\
             /*!50003 CREATE*/ /*!50017 DEFINER=CURRENT_USER*/ /*!50003 TRIGGER `t` BEFORE INSERT ON `u` FOR EACH ROW BEGIN\n\
             /*!50013 DEFINER=`mine`@`x` SQL SECURITY DEFINER */\n\
             END */;;\n\
             DELIMITER ;\n\
             DELIMITER ;;\n\
             CREATE DEFINER=CURRENT_USER PROCEDURE `p`()\n\
             END ;;\n"
        );
    }

    #[test]
    fn a_mode_that_mysql_8_has_no_more_goes_from_triggers_and_from_nothing_else() {
        let set = |modes: &str| format!("/*!50003 SET sql_mode              = '{modes}' */ ;\n");
        for (modes, left) in [
            ("NO_AUTO_CREATE_USER", ""),
            ("ANSI,NO_AUTO_CREATE_USER", "ANSI"),
            ("NO_AUTO_CREATE_USER,ANSI", "ANSI"),
            (
                "ANSI,NO_AUTO_CREATE_USER,STRICT_ALL_TABLES",
                "ANSI,STRICT_ALL_TABLES",
            ),
            ("ANSI", "ANSI"),
        ] {
            let dumped = set(modes);
            let mut to_mysql_8 = Portable::new(dumped.as_bytes(), |_| true).without_old_modes();
            let mut out = String::new();
            to_mysql_8.read_to_string(&mut out).unwrap();
            assert_eq!(out, set(left));
            assert_eq!(to_mysql_8.changes().modes, u64::from(modes != left));
            // MariaDB has it still, and a routine's GRANT would make an account without it (I-182).
            assert_eq!(portable(&dumped).0, dumped);
            // A file loaded back into the server it came from stays as it is.
            let mut out = String::new();
            Portable::renamed(set(modes).as_bytes())
                .read_to_string(&mut out)
                .unwrap();
            assert_eq!(out, set(modes));
        }
        // In a row, or in the user's own code, after a comment that looks like its end.
        for text in [
            "INSERT INTO `t` VALUES ('NO_AUTO_CREATE_USER');\n",
            "DELIMITER ;;\nCREATE DEFINER=CURRENT_USER PROCEDURE `p`()\nBEGIN\n/*\nDELIMITER ;\n\
             /*!50003 SET sql_mode              = 'NO_AUTO_CREATE_USER' */ ;\nEND ;;\nDELIMITER ;\n",
        ] {
            let mut out = String::new();
            Portable::new(text.as_bytes(), |_| true)
                .without_old_modes()
                .read_to_string(&mut out)
                .unwrap();
            assert_eq!(out, text);
        }
    }

    /// As `mysqldump` 8.4 and 9.7 write them: `DELIMITER ;` comes once, after the last one.
    #[test]
    fn every_event_of_several_is_changed_and_the_databases_name_goes_from_each() {
        let event = |name: &str| {
            format!(
                "DELIMITER ;;\n\
                 ALTER DATABASE `shop` CHARACTER SET utf8mb4 COLLATE utf8mb4_bin ;;\n\
                 /*!50003 SET sql_mode              = 'NO_AUTO_CREATE_USER' */ ;;\n\
                 /*!50003 SET collation_connection  = utf8mb4_uca1400_ai_ci */ ;;\n\
                 /*!50106 CREATE*/ /*!50117 DEFINER=`app`@`%`*/ /*!50106 EVENT `{name}` ON SCHEDULE EVERY 1 DAY DO BEGIN\n\
                 DELETE FROM t; -- DELIMITER ;\n\
                 END */ ;;\n\
                 /*!50003 SET sql_mode              = @saved_sql_mode */ ;;\n\
                 ALTER DATABASE `shop` CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci ;;\n"
            )
        };
        let dump = format!("{}{}{}DELIMITER ;\n", event("a"), event("b"), event("c"));
        let mut reader =
            Portable::new(dump.as_bytes(), |c| !c.contains("uca1400")).without_old_modes();
        let mut out = String::new();
        reader.read_to_string(&mut out).unwrap();
        let changes = reader.changes();
        assert_eq!(
            (changes.definers, changes.collations, changes.modes),
            (3, 3, 3),
            "{out}"
        );
        for gone in ["`app`", "`shop`", "uca1400", "NO_AUTO_CREATE_USER"] {
            assert!(!out.contains(gone), "{gone} in {out}");
        }
        assert_eq!(out.matches("DELETE FROM t; -- DELIMITER ;").count(), 3);

        let mut renamed = String::new();
        Portable::renamed(dump.as_bytes())
            .read_to_string(&mut renamed)
            .unwrap();
        assert!(
            !renamed.contains("`shop`") && renamed.matches("`app`").count() == 3,
            "{renamed}"
        );
    }

    #[test]
    fn a_collation_the_destination_lacks_gives_way_and_others_stay() {
        let dump = "/*!50001 SET collation_connection      = utf8mb4_uca1400_ai_ci */;\n\
             /*!50003 SET collation_connection  = utf8mb4_general_ci */ ;\n\
             /*!50003 SET collation_connection  = @saved_col_connection */ ;\n\
             ALTER DATABASE `shop` CHARACTER SET utf8mb4 COLLATE utf8mb4_uca1400_ai_ci ;\n\
             CREATE TABLE `t` (`a` text COLLATE utf8mb4_uca1400_ai_ci);\n";
        let mut reader = Portable::new(dump.as_bytes(), |c| !c.contains("uca1400"));
        let mut out = String::new();
        reader.read_to_string(&mut out).unwrap();
        assert_eq!(
            out,
            "/*!50001 SET collation_connection      = utf8mb4_unicode_ci */;\n\
             /*!50003 SET collation_connection  = utf8mb4_general_ci */ ;\n\
             /*!50003 SET collation_connection  = @saved_col_connection */ ;\n\
             ALTER DATABASE CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci ;\n\
             CREATE TABLE `t` (`a` text COLLATE utf8mb4_uca1400_ai_ci);\n",
            "a table's own is refused before the copy, not changed"
        );
        assert_eq!(reader.changes().collations, 2);
    }

    #[test]
    fn a_file_loaded_under_another_name_changes_only_the_name() {
        let dump = "ALTER DATABASE `my``shop` CHARACTER SET utf8mb4 COLLATE utf8mb4_uca1400_ai_ci ;\n\
             /*!50013 DEFINER=`app`@`%` SQL SECURITY DEFINER */\n";
        let mut out = String::new();
        Portable::renamed(dump.as_bytes())
            .read_to_string(&mut out)
            .unwrap();
        assert_eq!(out, dump.replace(" `my``shop`", ""));
    }

    #[test]
    fn rows_are_never_touched() {
        // As mariadb-dump lays them out, with a value that looks like the tool's own line: a
        // text value can't really start a line, but nothing here may depend on that.
        let rows = "INSERT INTO `t` VALUES\n(1,'x'),\nCREATE DEFINER=`a`@`b` PROCEDURE,\n(2,'DEFINER=`a`@`b`');\n";
        assert_eq!(portable(rows), (rows.to_owned(), 0));
        let one = "INSERT INTO `t` VALUES (1,'CREATE DEFINER=`a`@`b`');\n";
        assert_eq!(portable(one), (one.to_owned(), 0));
    }
}
