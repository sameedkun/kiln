//! A throwaway `PostgreSQL` server run with somebody's programs: the machine's own, or another
//! tool's.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const EXE: &str = std::env::consts::EXE_SUFFIX;

pub struct Postgres {
    bin: PathBuf,
    data: PathBuf,
    pub port: u16,
}

impl Postgres {
    /// Sets up `data` with the programs in `<programs>/bin` and `init`'s options, and serves it on
    /// a free port of 127.0.0.1.
    pub fn serve(programs: &Path, data: &Path, init: &[&str]) -> Self {
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let server = Self {
            bin: programs.join("bin"),
            data: data.to_owned(),
            port,
        };
        std::fs::create_dir_all(data.parent().unwrap()).unwrap();
        server.run(
            "initdb",
            &[&["--username=postgres", "--auth=trust"], init].concat(),
        );
        let sockets = if cfg!(unix) {
            " -c unix_socket_directories="
        } else {
            ""
        };
        let options = format!("-p {port} -c listen_addresses=127.0.0.1{sockets}");
        let log = data.with_extension("log");
        server.run(
            "pg_ctl",
            &["-w", "-l", log.to_str().unwrap(), "-o", &options, "start"],
        );
        server
    }

    /// Records it as the service `name` that a `kiln` with these folders runs itself, with links
    /// to its programs where Kiln's own would be.
    pub fn for_kiln(self, state: &Path, services: &Path, name: &str) -> Self {
        let bin = services.join("bin/postgres/test/bin");
        std::fs::create_dir_all(&bin).unwrap();
        for (program, link) in [
            ("postgres", "kiln-postgres"),
            ("psql", "psql"),
            ("pg_dump", "pg_dump"),
        ] {
            link_to(
                &self.bin.join(format!("{program}{EXE}")),
                &bin.join(format!("{link}{EXE}")),
            );
        }
        let (mut store, _) = kiln_state::StateStore::open_dir(state).unwrap();
        store
            .put_service(&kiln_state::ServiceRecord {
                name: name.to_owned(),
                kind: "postgres".to_owned(),
                version: "test".to_owned(),
                ports: [("postgres".to_owned(), self.port)].into(),
                enabled: true,
                project: None,
                data_root: None,
            })
            .unwrap();
        self
    }

    fn run(&self, program: &str, args: &[&str]) {
        let status = Command::new(self.bin.join(format!("{program}{EXE}")))
            .arg("-D")
            .arg(&self.data)
            .args(args)
            // The server keeps what it is given open: a pipe would never end.
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "{program} {args:?}: {status}");
    }

    /// Runs statements in `database`; the answer, rows by line and columns by `|`.
    #[allow(dead_code)] // the containers have a client of their own
    pub fn sql(&self, database: &str, sql: &str) -> String {
        let mut client = Command::new(self.bin.join(format!("psql{EXE}")))
            .args([
                "--host=127.0.0.1",
                "--username=postgres",
                "--no-psqlrc",
                "--quiet",
                "--no-align",
                "--tuples-only",
                "--set=ON_ERROR_STOP=1",
            ])
            .arg(format!("--port={}", self.port))
            .arg(format!("--dbname={database}"))
            .env("PGCLIENTENCODING", "UTF8")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // Not as an argument, which Windows would hand on in its own character set.
        let mut input = client.stdin.take().unwrap();
        std::io::Write::write_all(&mut input, sql.as_bytes()).unwrap();
        drop(input);
        let output = client.wait_with_output().unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{sql}:\n{errors}");
        String::from_utf8_lossy(&output.stdout)
            .replace('\r', "")
            .trim_end()
            .to_owned()
    }
}

impl Drop for Postgres {
    fn drop(&mut self) {
        let _ = Command::new(self.bin.join(format!("pg_ctl{EXE}")))
            .arg("-D")
            .arg(&self.data)
            .args(["-m", "immediate", "-w", "stop"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

#[cfg(unix)]
fn link_to(program: &Path, link: &Path) {
    std::os::unix::fs::symlink(program, link).unwrap();
}

/// Windows looks for a program's libraries beside it: they come along.
#[cfg(windows)]
fn link_to(program: &Path, link: &Path) {
    std::fs::copy(program, link).unwrap();
    for file in std::fs::read_dir(program.parent().unwrap()).unwrap() {
        let file = file.unwrap().path();
        let to = link.with_file_name(file.file_name().unwrap());
        if file.extension().is_some_and(|e| e == "dll") && !to.exists() {
            std::fs::copy(&file, &to).unwrap();
        }
    }
}
