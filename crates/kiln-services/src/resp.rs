//! A small client for Redis's protocol ([ADR 0113]), for copying keys: `redis-cli` prints values
//! with a line break after each and takes a password from its environment only since version 4.
//! Values are bytes here, from the socket to the socket.
//!
//! [ADR 0113]: ../../../docs/adr/0113-redis-mongodb-and-sqlite.md

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::time::Duration;

/// The longest string Redis has: more than this in an answer isn't Redis.
const LONGEST: u64 = 4 << 30;

/// One answer. An error is one too: in a row of commands, the others still have theirs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Status(String),
    Error(String),
    Number(i64),
    Bytes(Vec<u8>),
    /// Nothing there: a key that isn't, or a transaction that was called off.
    Nothing,
    Many(Vec<Reply>),
}

impl Reply {
    /// The bytes of a string or a status.
    ///
    /// # Errors
    /// It is something else; an error's own words.
    pub fn bytes(self) -> Result<Vec<u8>, String> {
        match self {
            Self::Bytes(b) => Ok(b),
            Self::Status(s) => Ok(s.into_bytes()),
            other => Err(other.unexpected()),
        }
    }

    /// # Errors
    /// It isn't text; an error's own words.
    pub fn text(self) -> Result<String, String> {
        Ok(String::from_utf8_lossy(&self.bytes()?).into_owned())
    }

    /// # Errors
    /// It isn't a number; an error's own words.
    pub fn number(self) -> Result<i64, String> {
        match self {
            Self::Number(n) => Ok(n),
            other => Err(other.unexpected()),
        }
    }

    /// # Errors
    /// It isn't a list; an error's own words.
    pub fn many(self) -> Result<Vec<Self>, String> {
        match self {
            Self::Many(all) => Ok(all),
            other => Err(other.unexpected()),
        }
    }

    fn unexpected(self) -> String {
        match self {
            Self::Error(e) => e,
            Self::Nothing => "it answered that there is nothing".to_owned(),
            _ => "it answered something else than Redis does".to_owned(),
        }
    }
}

/// A connection to a server on this PC.
#[derive(Debug)]
pub struct Connection {
    stream: BufReader<TcpStream>,
    /// Commands not sent yet, and how many answers are still to come.
    waiting: Vec<u8>,
    expected: usize,
    /// It broke, or an answer didn't come: what comes next could belong to an earlier command.
    broken: bool,
}

impl Connection {
    /// Connects to `port` on 127.0.0.1 and logs in, when there is a password. `user` is empty for
    /// the default one, the only one before Redis 6.
    ///
    /// # Errors
    /// Nothing answers, or it refuses the login.
    pub fn open(port: u16, user: &str, password: &str) -> Result<Self, String> {
        let stream =
            TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), Duration::from_secs(3))
                .map_err(|e| format!("nothing answers on 127.0.0.1:{port}: {e}"))?;
        let set = |e: std::io::Error| e.to_string();
        // A server that saves to a slow disk can take its time, but not for ever.
        let long = Some(Duration::from_secs(120));
        stream.set_read_timeout(long).map_err(set)?;
        stream.set_write_timeout(long).map_err(set)?;
        stream.set_nodelay(true).map_err(set)?;
        let mut connection = Self {
            stream: BufReader::with_capacity(1 << 16, stream),
            waiting: Vec::new(),
            expected: 0,
            broken: false,
        };
        let named = !user.is_empty() && user != "default";
        if !password.is_empty() || named {
            let answer = if named {
                connection.ask(&[b"AUTH", user.as_bytes(), password.as_bytes()])
            } else {
                connection.ask(&[b"AUTH", password.as_bytes()])
            };
            answer?;
        }
        // Also tells a server that isn't Redis, or that wants a password, from one that is ready.
        connection.ask(&[b"PING"])?;
        Ok(connection)
    }

    /// Adds a command to the row that [`Self::answers`] sends.
    pub fn add(&mut self, command: &[&[u8]]) {
        self.waiting
            .extend(format!("*{}\r\n", command.len()).into_bytes());
        for part in command {
            self.waiting
                .extend(format!("${}\r\n", part.len()).into_bytes());
            self.waiting.extend_from_slice(part);
            self.waiting.extend_from_slice(b"\r\n");
        }
        self.expected += 1;
    }

    /// Sends what was added, and reads an answer for each command, in order.
    ///
    /// # Errors
    /// The connection broke, or what came isn't Redis's protocol. A command's own error is its
    /// answer.
    pub fn answers(&mut self) -> Result<Vec<Reply>, String> {
        let commands = std::mem::take(&mut self.waiting);
        let expected = std::mem::take(&mut self.expected);
        if self.broken {
            return Err("the connection broke before".to_owned());
        }
        let sent = self
            .stream
            .get_mut()
            .write_all(&commands)
            .map_err(|e| format!("the connection broke: {e}"));
        let answers =
            sent.and_then(|()| (0..expected).map(|_| read(&mut self.stream, 0)).collect());
        self.broken = answers.is_err();
        answers
    }

    /// One command, and its answer.
    ///
    /// # Errors
    /// The connection broke, or the server refused the command.
    pub fn ask(&mut self, command: &[&[u8]]) -> Result<Reply, String> {
        self.add(command);
        match self.answers()?.pop() {
            Some(Reply::Error(e)) => Err(e),
            Some(reply) => Ok(reply),
            None => Err("it didn't answer".to_owned()),
        }
    }
}

fn read(from: &mut impl BufRead, depth: u8) -> Result<Reply, String> {
    let broke = |e: std::io::Error| format!("the connection broke: {e}");
    let mut line = Vec::new();
    // No line of the protocol itself is long.
    let mut limited = from.by_ref().take(1 << 16);
    limited.read_until(b'\n', &mut line).map_err(broke)?;
    let not_redis = || "it doesn't speak Redis's protocol".to_owned();
    let Some(line) = line.strip_suffix(b"\r\n") else {
        return Err(if line.is_empty() {
            "it closed the connection".to_owned()
        } else {
            not_redis()
        });
    };
    let (kind, rest) = line.split_first().ok_or_else(not_redis)?;
    let text = String::from_utf8_lossy(rest).into_owned();
    let number = || text.parse::<i64>().map_err(|_| not_redis());
    match kind {
        b'+' => Ok(Reply::Status(text)),
        b'-' => Ok(Reply::Error(text)),
        b':' => Ok(Reply::Number(number()?)),
        b'$' => {
            let Ok(length) = u64::try_from(number()?) else {
                return Ok(Reply::Nothing);
            };
            if length > LONGEST {
                return Err(not_redis());
            }
            // Grows with what comes, not with what is announced.
            let mut bytes = Vec::new();
            from.by_ref()
                .take(length + 2)
                .read_to_end(&mut bytes)
                .map_err(broke)?;
            if bytes.len() as u64 != length + 2 || !bytes.ends_with(b"\r\n") {
                return Err("the connection broke in the middle of a value".to_owned());
            }
            bytes.truncate(bytes.len() - 2);
            Ok(Reply::Bytes(bytes))
        }
        b'*' => {
            let Ok(length) = usize::try_from(number()?) else {
                return Ok(Reply::Nothing);
            };
            if depth > 8 {
                return Err(not_redis());
            }
            (0..length)
                .map(|_| read(from, depth + 1))
                .collect::<Result<_, _>>()
                .map(Reply::Many)
        }
        _ => Err(not_redis()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(bytes: &[u8]) -> Result<Reply, String> {
        read(&mut &*bytes, 0)
    }

    #[test]
    fn answers_are_read_as_bytes() {
        assert_eq!(of(b"+OK\r\n"), Ok(Reply::Status("OK".into())));
        assert_eq!(of(b"-ERR no\r\n"), Ok(Reply::Error("ERR no".into())));
        assert_eq!(of(b":-1\r\n"), Ok(Reply::Number(-1)));
        assert_eq!(of(b"$-1\r\n"), Ok(Reply::Nothing));
        assert_eq!(of(b"*-1\r\n"), Ok(Reply::Nothing));
        // A value that looks like the protocol, with bytes that are no text.
        assert_eq!(
            of(b"*2\r\n$7\r\n\r\n$1\xff\x00\r\r\n$0\r\n\r\n"),
            Ok(Reply::Many(vec![
                Reply::Bytes(b"\r\n$1\xff\x00\r".to_vec()),
                Reply::Bytes(Vec::new())
            ]))
        );
    }

    #[test]
    fn what_isnt_redis_or_ends_early_is_an_error_and_never_a_value() {
        for bytes in [
            &b""[..],
            b"$5\r\nab",
            b"$2\r\nabcd",
            b"*2\r\n:1\r\n",
            b"HTTP/1.1 400 Bad Request\r\n",
            b"$99999999999\r\n",
            b"$x\r\n",
            // MySQL's greeting.
            b"J\x00\x00\x00\x0a8.4.2\x00",
        ] {
            assert!(of(bytes).is_err(), "{bytes:?}");
        }
        let deep = b"*1\r\n".repeat(50);
        assert!(of(&deep).is_err());
    }

    #[test]
    fn an_answers_kind_is_checked_before_it_is_used() {
        assert_eq!(
            Reply::Error("WRONGTYPE".into()).number(),
            Err("WRONGTYPE".into())
        );
        assert!(Reply::Nothing.bytes().is_err());
        assert_eq!(Reply::Status("list".into()).text(), Ok("list".into()));
    }
}
