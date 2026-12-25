//! Which databases a Laravel app can reach ([ADR 0098]), asked of the app itself: whatever
//! decides it, `.env`, a URL, code, a cached config, it is the app's own answer. Every connection
//! counts, not only the default one: a migration or a test may name another.
//!
//! [ADR 0098]: ../../../docs/adr/0098-worktrees-ready-to-use.md

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use kiln_state::PhpRecord;
use serde_json::Value;

use crate::worktree_db::{Database, folder_key};

/// Prints every configured connection, and whether it leads to a database that is there. It
/// logs in, and does nothing more.
///
/// - Windows takes two seconds to refuse a closed port, so each is tried once.
/// - A port that refuses, a login that fails, a name the server doesn't have or a driver PHP
///   lacks is `none`: nothing the app runs now gets further.
/// - What takes too long, or is a kind this doesn't know, is `unsure`.
/// - The default connection's own server, asked in another engine's language, isn't tried: it
///   can only be the wrong one, and `MySQL`'s client waits a minute to find out.
const ASK: &str = r"
require 'vendor/autoload.php';
$app = require 'bootstrap/app.php';
$app->make('Illuminate\Contracts\Console\Kernel')->bootstrap();
$db = $app->make('db');
$default = $db->getDefaultConnection();
$family = fn ($d) => $d === 'mariadb' ? 'mysql' : $d;
$about = function ($name) use ($db) {
    $c = $db->connection($name)->getConfig();
    $host = $c['host'] ?? '';
    $host = is_array($host) ? (string) reset($host) : (string) $host;
    $driver = (string) ($c['driver'] ?? '');
    $usual = ['mysql' => 3306, 'mariadb' => 3306, 'pgsql' => 5432, 'sqlsrv' => 1433][$driver] ?? 0;
    return ['name' => (string) $name, 'driver' => $driver, 'host' => $host,
        'port' => (int) (($c['port'] ?? 0) ?: $usual), 'database' => (string) ($c['database'] ?? '')];
};
$first = $about($default);
$answers = [];
$answering = function ($host, $port) use (&$answers) {
    $at = $host.':'.$port;
    if (! isset($answers[$at])) {
        $began = microtime(true);
        $socket = @fsockopen($host, $port, $code, $why, 5);
        $took = microtime(true) - $began;
        if ($socket !== false) {
            fclose($socket);
        }
        $answers[$at] = $socket !== false ? 'there' : ($took > 4.5 ? 'unsure' : 'none');
    }
    return $answers[$at];
};
$all = [];
foreach (array_unique(array_merge([$default], array_keys($app->make('config')->get('database.connections', [])))) as $name) {
    $began = microtime(true);
    try {
        $c = $about($name);
        $c['default'] = $name === $default;
        if ($c['driver'] === 'sqlite') {
            $file = $c['database'];
            $c['state'] = 'none';
            foreach ([$file, base_path($file)] as $f) {
                if ($file !== '' && $file !== ':memory:' && is_file($f)) {
                    $c['database'] = $f;
                    $c['state'] = filesize($f) > 0 ? 'there' : 'none';
                    break;
                }
            }
        } elseif (! in_array($c['driver'], ['mysql', 'mariadb', 'pgsql', 'sqlsrv'], true)) {
            $c['state'] = 'unsure';
        } elseif ($c['default']) {
            $c['state'] = 'there';
        } elseif (! in_array($family($c['driver']), PDO::getAvailableDrivers(), true)) {
            $c['state'] = 'none';
        } elseif ([$c['host'], $c['port']] === [$first['host'], $first['port']] && $family($c['driver']) !== $family($first['driver'])) {
            $c['state'] = 'none';
        } else {
            $c['state'] = $answering($c['host'], $c['port']);
            $began = microtime(true);
            if ($c['state'] === 'there') {
                $db->connection($name)->getPdo();
            }
        }
    } catch (Throwable $e) {
        $c = ($c ?? []) + ['driver' => '', 'host' => '', 'port' => 0, 'database' => ''];
        $c['name'] = (string) $name;
        $c['default'] = $name === $default;
        $c['state'] = microtime(true) - $began > 3.5 ? 'unsure' : 'none';
    }
    $all[] = $c;
    unset($c);
}
echo PHP_EOL, 'KILN-DATABASES:', json_encode($all, JSON_INVALID_UTF8_SUBSTITUTE), PHP_EOL;
";

/// Longer than every try together may take.
const PATIENCE: Duration = Duration::from_secs(90);

/// Where a connection leads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// A database that is there.
    There,
    /// Nowhere.
    None,
    /// The app couldn't say.
    Unsure,
}

/// One of an app's configured connections.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    pub name: String,
    pub default: bool,
    pub driver: String,
    pub host: String,
    pub port: u16,
    /// The database's name, or the file.
    pub database: String,
    pub state: State,
}

impl Connection {
    fn from_json(v: &Value) -> Option<Self> {
        let text = |key: &str| v[key].as_str().map(str::to_owned);
        Some(Self {
            name: text("name")?,
            default: v["default"].as_bool()?,
            driver: text("driver")?,
            host: text("host")?,
            port: u16::try_from(v["port"].as_u64()?).ok()?,
            database: text("database")?,
            state: match v["state"].as_str()? {
                "there" => State::There,
                "none" => State::None,
                _ => State::Unsure,
            },
        })
    }

    /// Whether both lead to one database.
    pub fn same_as(&self, other: &Self) -> bool {
        let family = |c: &Self| match c.driver.as_str() {
            "mariadb" => "mysql".to_owned(),
            d => d.to_owned(),
        };
        let host = |c: &Self| match c.host.as_str() {
            "localhost" | "::1" | "" => "127.0.0.1".to_owned(),
            h => h.to_ascii_lowercase(),
        };
        if family(self) != family(other) {
            return false;
        }
        if self.driver == "sqlite" {
            return self.database == other.database
                || folder_key(Path::new(&self.database)) == folder_key(Path::new(&other.database));
        }
        host(self) == host(other)
            && self.port == other.port
            && self.database.eq_ignore_ascii_case(&other.database)
    }
}

impl std::fmt::Display for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let database = if self.database.is_empty() {
            "a server"
        } else {
            &self.database
        };
        match self.driver.as_str() {
            "sqlite" => write!(f, "{database}"),
            _ if self.host.is_empty() => write!(f, "{database}"),
            _ => write!(f, "{database} on {}:{}", self.host, self.port),
        }?;
        write!(f, " (its connection `{}`)", self.name)
    }
}

/// Every connection of the Laravel app in `folder`, with `env` in its environment: what
/// `phpunit.xml` sets for a test run, or nothing.
///
/// # Errors
/// The app doesn't start, with the last it said, or doesn't answer.
pub fn of(
    folder: &Path,
    php: &PhpRecord,
    env: &[(String, String)],
) -> Result<Vec<Connection>, String> {
    let line = ask(folder, php, ASK, env, "KILN-DATABASES:")?;
    read_answer(&line).ok_or_else(|| "the app didn't say which databases it uses".into())
}

/// Runs `script` in the Laravel app in `folder`, and gives what it says after `mark`: whatever
/// else the app prints isn't the answer.
///
/// # Errors
/// The app doesn't start, with the last it said, or doesn't answer in time.
pub fn ask(
    folder: &Path,
    php: &PhpRecord,
    script: &str,
    env: &[(String, String)],
    mark: &str,
) -> Result<String, String> {
    let mut command = Command::new(php.dir.join(kiln_php::PHP_EXE));
    command
        .args(["-d", "default_socket_timeout=4"])
        .args(["-d", "mysqlnd.net_read_timeout=4"])
        .args(["-r", script])
        .current_dir(folder)
        .envs(env.iter().map(|(k, v)| (k, v)))
        .env("PATH", crate::new::path_with(&php.dir)?)
        .env("PGCONNECT_TIMEOUT", "4")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("cannot run PHP: {e}"))?;
    let read = |from: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut from) = from {
                let _ = from.read_to_end(&mut bytes);
            }
            String::from_utf8_lossy(&bytes).into_owned()
        })
    };
    let out = read(child.stdout.take().map(|o| Box::new(o) as _));
    let err = read(child.stderr.take().map(|e| Box::new(e) as _));
    let began = Instant::now();
    while child.try_wait().map_err(|e| e.to_string())?.is_none() {
        if began.elapsed() > PATIENCE {
            let _ = child.kill();
            let _ = child.wait();
            return Err("the app didn't answer in time".into());
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    let (out, err) = (
        out.join().unwrap_or_default(),
        err.join().unwrap_or_default(),
    );
    let answer = out.lines().find_map(|l| l.strip_prefix(mark));
    answer.map(str::to_owned).ok_or_else(|| {
        let said: Vec<&str> = out
            .lines()
            .chain(err.lines())
            .filter(|l| !l.trim().is_empty())
            .collect();
        format!(
            "the app doesn't start: {}",
            said[said.len().saturating_sub(4)..].join(" ")
        )
    })
}

fn read_answer(line: &str) -> Option<Vec<Connection>> {
    let all = serde_json::from_str::<Value>(line).ok()?;
    // One that doesn't read is a connection nobody knows about: no answer at all.
    let all: Vec<Connection> = all
        .as_array()?
        .iter()
        .map(Connection::from_json)
        .collect::<Option<_>>()?;
    all.iter().any(|c| c.default).then_some(all)
}

/// Whether `own`, a worktree's, is where `default`, its app's connection, leads.
#[must_use]
pub fn is_own(own: &Database, default: &Connection) -> bool {
    match own.file() {
        Some(file) => {
            default.driver == "sqlite"
                && folder_key(Path::new(&default.database)) == folder_key(file)
        }
        None => default.database.eq_ignore_ascii_case(&own.name),
    }
}

/// Whether an app with these connections can reach no database but `own`, a worktree's.
///
/// # Errors
/// Why not, as a sentence about the project.
pub fn only(own: &Database, all: &[Connection]) -> Result<(), String> {
    let default = all
        .iter()
        .find(|c| c.default)
        .ok_or("it has no default database connection")?;
    if !is_own(own, default) {
        return Err(format!(
            "it chooses its database in another way than DB_DATABASE in .env, and would still use {default}"
        ));
    }
    let mut others = all.iter().filter(|c| !c.default && !c.same_as(default));
    if let Some(c) = others.clone().find(|c| c.state == State::There) {
        return Err(format!(
            "it also reaches {c}. The worktree would share that one, and its migrations and tests could change it"
        ));
    }
    if let Some(c) = others.find(|c| c.state == State::Unsure) {
        return Err(format!(
            "it may also reach {c}, and Kiln can't tell. The worktree would share that one"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connection(name: &str, driver: &str, port: u16, database: &str, state: State) -> Connection {
        Connection {
            name: name.into(),
            default: name == "mysql",
            driver: driver.into(),
            host: "127.0.0.1".into(),
            port,
            database: database.into(),
            state,
        }
    }

    #[test]
    fn a_worktree_is_on_its_own_only_when_no_connection_leads_elsewhere() {
        let own = Database {
            on: "mysql-9.7".into(),
            name: "shop_x".into(),
        };
        let first = connection("mysql", "mysql", 3307, "shop_x", State::There);
        // As Laravel ships: every connection takes DB_DATABASE.
        let mut all = vec![
            first.clone(),
            connection("mariadb", "mariadb", 3307, "SHOP_X", State::There),
            connection("pgsql", "pgsql", 3307, "shop_x", State::None),
            connection("sqlite", "sqlite", 0, "shop_x", State::None),
        ];
        assert_eq!(only(&own, &all), Ok(()));
        all.push(connection("crm", "mysql", 3307, "crm", State::There));
        let said = only(&own, &all).unwrap_err();
        assert!(said.contains("crm on 127.0.0.1:3307"), "{said}");
        // The same name on another server is another database.
        all[4] = connection("old", "mysql", 3306, "shop_x", State::There);
        assert!(only(&own, &all).is_err());
        all[4] = connection("mongodb", "mongodb", 0, "events", State::Unsure);
        assert!(only(&own, &all).unwrap_err().contains("can't tell"));
        all[4].state = State::None;
        assert_eq!(only(&own, &all), Ok(()));
        // A default that isn't its own.
        all[0].database = "shop".into();
        assert!(only(&own, &all).unwrap_err().contains("another way"));
    }

    #[test]
    fn an_answer_that_leaves_something_out_is_none() {
        let line = str::to_owned;
        let good = r#"{"name":"mysql","default":true,"driver":"mysql","host":"h","port":1,"database":"d","state":"there"}"#;
        assert_eq!(read_answer(&line(&format!("[{good}]"))).unwrap().len(), 1);
        assert_eq!(
            read_answer(&line(&format!(r#"[{good},{{"name":"x"}}]"#))),
            None
        );
        assert_eq!(read_answer(&line("[]")), None);
        assert_eq!(read_answer("Fatal error"), None);
    }
}
