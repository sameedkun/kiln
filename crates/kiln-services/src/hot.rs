//! Laravel's `public/hot`: the address of the project's Vite dev server, written while it runs.
//! As long as the file is there, every page asks that address for its CSS and scripts. Vite
//! removes it when it exits by itself; ended from outside (always, on Windows) it can't, and
//! the site has no styles until someone deletes it (I-110).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long a server on this PC may take to accept a connection.
const ANSWER: Duration = Duration::from_millis(300);

#[must_use]
pub fn file(project: &Path) -> PathBuf {
    project.join("public").join("hot")
}

/// The address in the project's `public/hot`, if it has one.
#[must_use]
pub fn address(project: &Path) -> Option<String> {
    let text = std::fs::read_to_string(file(project)).ok()?;
    let url = text.trim();
    (!url.is_empty()).then(|| url.to_owned())
}

/// The host and port of an `http(s)` address.
#[must_use]
pub fn host_and_port(url: &str) -> Option<(String, u16)> {
    let (rest, usual) = match url.strip_prefix("https://") {
        Some(rest) => (rest, 443),
        None => (url.strip_prefix("http://")?, 80),
    };
    let authority = rest.split('/').next()?;
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        (host, after.strip_prefix(':'))
    } else {
        match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        }
    };
    let port = match port {
        Some(port) => port.parse().ok()?,
        None => usual,
    };
    (!host.is_empty()).then(|| (host.to_owned(), port))
}

/// Whether something accepts connections at `url`: on this PC's own addresses first (a dev
/// server named `shop.test` listens there), then wherever its name points.
#[must_use]
pub fn answers(url: &str) -> bool {
    let Some((host, port)) = host_and_port(url) else {
        return false;
    };
    let up = |ip: IpAddr| TcpStream::connect_timeout(&SocketAddr::new(ip, port), ANSWER).is_ok();
    up(Ipv4Addr::LOCALHOST.into())
        || up(Ipv6Addr::LOCALHOST.into())
        || (host.as_str(), port).to_socket_addrs().is_ok_and(|found| {
            found
                .map(|a| a.ip())
                .filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
                .any(up)
        })
}

/// The address in `public/hot` where nothing answers: the site's pages have no styles.
#[must_use]
pub fn dead(project: &Path) -> Option<String> {
    address(project).filter(|url| !answers(url))
}

/// Removes `public/hot` if its dev server is gone, giving one that is just ending up to
/// `patience`. Returns the address it named.
#[must_use]
pub fn remove_if_dead(project: &Path, patience: Duration) -> Option<String> {
    let url = address(project)?;
    let gone = kiln_sys::background::wait_until(|| !answers(&url), patience);
    (gone && std::fs::remove_file(file(project)).is_ok()).then_some(url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn project(hot: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("public")).unwrap();
        std::fs::write(file(dir.path()), hot).unwrap();
        dir
    }

    #[test]
    fn addresses_as_vite_writes_them() {
        let read = |url| host_and_port(url).map(|(host, port)| format!("{host} {port}"));
        assert_eq!(
            read("http://127.0.0.1:5173").as_deref(),
            Some("127.0.0.1 5173")
        );
        assert_eq!(read("http://[::1]:5174").as_deref(), Some("::1 5174"));
        assert_eq!(
            read("https://shop.test:5173/").as_deref(),
            Some("shop.test 5173")
        );
        assert_eq!(
            read("https://vite.shop.test").as_deref(),
            Some("vite.shop.test 443")
        );
        assert_eq!(read("shop.test:5173"), None);
        assert_eq!(read("http://:5173"), None);
    }

    #[test]
    fn a_file_goes_only_once_its_server_is_gone() {
        let server = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = server.local_addr().unwrap().port();
        // Named by the site, as with a certificate; it listens on this PC.
        let dir = project(&format!("https://localhost:{port}\n"));
        assert_eq!(dead(dir.path()), None);
        assert_eq!(remove_if_dead(dir.path(), Duration::ZERO), None);
        assert!(file(dir.path()).exists());
        // Gone: on port 1, which is never handed out. Another test can have been given the
        // port just closed.
        let url = "https://localhost:1".to_owned();
        std::fs::write(file(dir.path()), &url).unwrap();
        assert_eq!(dead(dir.path()), Some(url.clone()));
        assert_eq!(remove_if_dead(dir.path(), Duration::ZERO), Some(url));
        assert!(!file(dir.path()).exists());
        assert_eq!(remove_if_dead(dir.path(), Duration::ZERO), None);
    }
}
