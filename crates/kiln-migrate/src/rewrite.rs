//! The lines of a `MySQL` or `MariaDB` dump that can't be loaded elsewhere as they are (ADR 0097
//! §3). Only two, and never inside a row:
//!
//! - `mariadb-dump`'s first line, which turns on a mode only `MariaDB`'s client has. `MySQL`'s
//!   client stops at it.
//! - `DEFINER=` accounts of views, triggers, routines and events. An account that doesn't exist
//!   on the destination leaves them there but failing when used (error 1449), so they become
//!   the account that loads them.

use std::io::{BufRead, Read};

/// What was changed in a dump on its way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Changes {
    /// Views, triggers, routines and events whose account was replaced.
    pub definers: u64,
}

/// A dump, read through the changes.
#[derive(Debug)]
pub struct Portable<R> {
    dump: R,
    line: Vec<u8>,
    at: usize,
    first: bool,
    /// The last line ended inside a statement of rows, or a routine's body.
    skip: Skip,
    changes: Changes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Skip {
    No,
    /// In an `INSERT` whose rows go on over more lines (`mariadb-dump`).
    Rows,
    /// In a `DELIMITER ;;` block, its `CREATE` seen: the rest is the user's own code.
    Body,
}

impl<R: BufRead> Portable<R> {
    pub fn new(dump: R) -> Self {
        Self {
            dump,
            line: Vec::new(),
            at: 0,
            first: true,
            skip: Skip::No,
            changes: Changes::default(),
        }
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
                if self.line.starts_with(b"DELIMITER ") {
                    self.skip = Skip::No;
                }
            }
            Skip::No if self.line.starts_with(b"INSERT INTO ") => {
                if !self.line.trim_ascii_end().ends_with(b";") {
                    self.skip = Skip::Rows;
                }
            }
            Skip::No => {
                if has_definer(&self.line)
                    && let Some(changed) = without_definer(&self.line)
                {
                    self.line = changed;
                    self.changes.definers += 1;
                }
                // Past the block's CREATE line, whether it named an account or not.
                if self.line.starts_with(b"CREATE DEFINER=")
                    || self.line.starts_with(b"CREATE PROCEDURE ")
                    || self.line.starts_with(b"CREATE FUNCTION ")
                    || self.line.starts_with(b"/*!50003 CREATE*/")
                    || self.line.starts_with(b"/*!50106 CREATE*/")
                {
                    self.skip = Skip::Body;
                }
            }
        }
        Ok(true)
    }
}

impl<R: BufRead> Read for Portable<R> {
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
        let mut reader = Portable::new(dump.as_bytes());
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
    fn rows_are_never_touched() {
        // As mariadb-dump lays them out, with a value that looks like the tool's own line: a
        // text value can't really start a line, but nothing here may depend on that.
        let rows = "INSERT INTO `t` VALUES\n(1,'x'),\nCREATE DEFINER=`a`@`b` PROCEDURE,\n(2,'DEFINER=`a`@`b`');\n";
        assert_eq!(portable(rows), (rows.to_owned(), 0));
        let one = "INSERT INTO `t` VALUES (1,'CREATE DEFINER=`a`@`b`');\n";
        assert_eq!(portable(one), (one.to_owned(), 0));
    }
}
