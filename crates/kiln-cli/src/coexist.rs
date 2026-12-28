//! Living next to other local PHP tools ([ADR 0019]): free ports for `kiln web start`, notes
//! when a site name is also another tool's, and the facts `kiln doctor` reports.
//!
//! Read-only towards other tools: nothing here stops, edits or reconfigures them.
//!
//! [ADR 0019]: ../../../docs/adr/0019-coexistence.md

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener};
use std::path::PathBuf;

use kiln_coexist::{Claim, Holder};
use kiln_state::StateStore;

use crate::web;

/// One of the web server's two ports.
#[derive(Debug)]
pub(crate) struct PortKind {
    pub purpose: &'static str,
    pub key: &'static str,
    /// "1": Kiln picks this port; "0": the user chose it. Unset: picked, unless a port was
    /// saved before automatic ports existed (that one was the user's choice).
    auto_key: &'static str,
    flag: &'static str,
    pub preferred: &'static [u16],
}

pub(crate) const HTTP: PortKind = PortKind {
    purpose: "HTTP",
    key: web::HTTP_PORT_KEY,
    auto_key: "web.http_port_auto",
    flag: "--http-port",
    preferred: &kiln_coexist::HTTP_PORTS,
};

pub(crate) const HTTPS: PortKind = PortKind {
    purpose: "HTTPS",
    key: web::HTTPS_PORT_KEY,
    auto_key: "web.https_port_auto",
    flag: "--https-port",
    preferred: &kiln_coexist::HTTPS_PORTS,
};

/// The TCP listeners on this computer, with their PIDs.
#[derive(Debug, Default)]
pub(crate) struct Listeners(Vec<(SocketAddr, u32)>);

impl Listeners {
    #[cfg(windows)]
    pub fn now() -> Self {
        Self(kiln_sys::win::tcp_listeners().unwrap_or_default())
    }

    /// From `/proc/net/tcp{,6}`; a socket's PID comes from the `/proc/<pid>/fd` link that
    /// names its inode. Sockets of processes this user can't inspect (root's, other users')
    /// get PID 0, "a program Kiln can't inspect".
    #[cfg(target_os = "linux")]
    pub fn now() -> Self {
        let sockets: Vec<(SocketAddr, u64)> = ["/proc/net/tcp", "/proc/net/tcp6"]
            .iter()
            .filter_map(|file| std::fs::read_to_string(file).ok())
            .flat_map(|text| kiln_coexist::parse_proc_net_tcp(&text))
            .collect();
        let mut owners = std::collections::HashMap::new();
        for process in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
            let Some(pid) = process
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u32>().ok())
            else {
                continue;
            };
            for fd in std::fs::read_dir(process.path().join("fd"))
                .into_iter()
                .flatten()
                .flatten()
            {
                let inode = std::fs::read_link(fd.path()).ok().and_then(|target| {
                    target
                        .to_str()?
                        .strip_prefix("socket:[")?
                        .strip_suffix(']')?
                        .parse::<u64>()
                        .ok()
                });
                if let Some(inode) = inode {
                    owners.entry(inode).or_insert(pid);
                }
            }
        }
        Self(
            sockets
                .into_iter()
                .map(|(addr, inode)| (addr, owners.get(&inode).copied().unwrap_or(0)))
                .collect(),
        )
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    pub fn now() -> Self {
        Self::default()
    }

    pub fn all(&self) -> &[(SocketAddr, u32)] {
        &self.0
    }

    /// Who listens on `port` on a loopback or wildcard address, if anyone does. Windows lets one
    /// program have every address (Docker) and another 127.0.0.1, where Kiln's clients connect: the
    /// one they reach (I-181).
    pub fn holder(&self, port: u16) -> Option<Holder> {
        self.reached(port).map(holder)
    }

    fn reached(&self, port: u16) -> Option<u32> {
        let at = |ip: std::net::IpAddr| {
            let found = self.0.iter().find(|(addr, _)| *addr == (ip, port).into());
            found.map(|(_, pid)| *pid)
        };
        [
            Ipv4Addr::LOCALHOST.into(),
            Ipv4Addr::UNSPECIFIED.into(),
            Ipv6Addr::UNSPECIFIED.into(),
            Ipv6Addr::LOCALHOST.into(),
        ]
        .into_iter()
        .find_map(at)
        .or_else(|| {
            let other = |(addr, _): &&(_, _)| {
                let addr: &std::net::SocketAddr = addr;
                addr.port() == port && addr.ip().is_loopback()
            };
            self.0.iter().find(other).map(|(_, pid)| *pid)
        })
    }
}

/// A process, with its program path where it can be inspected.
#[cfg(windows)]
pub(crate) fn holder(pid: u32) -> Holder {
    let image = kiln_sys::win::Process::open_for_query(pid)
        .ok()
        .flatten()
        .and_then(|p| p.image_path().ok());
    Holder::new(pid, image)
}

#[cfg(not(windows))]
pub(crate) fn holder(pid: u32) -> Holder {
    // Linux names a process's program in `/proc`; elsewhere it isn't inspected yet.
    let image = (pid != 0)
        .then(|| std::fs::read_link(format!("/proc/{pid}/exe")).ok())
        .flatten();
    Holder::new(pid, image)
}

/// Whether Kiln could listen on `port`: on `127.0.0.1` and, where IPv6 works, on `::1`.
pub(crate) fn is_free(port: u16) -> bool {
    let ipv6 = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).is_ok();
    TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok()
        && (!ipv6 || TcpListener::bind((Ipv6Addr::LOCALHOST, port)).is_ok())
}

/// The database, cache and mail services the system has ([ADR 0037] §5): Windows services
/// from `sc.exe query`, systemd units from `systemctl list-units`. Empty where neither
/// answers. Read-only.
///
/// [ADR 0037]: ../../../docs/adr/0037-service-ports-and-coexistence.md
pub(crate) fn system_services() -> Vec<kiln_coexist::SystemService> {
    let output = if cfg!(windows) {
        std::process::Command::new("sc.exe")
            .args(["query", "type=", "service", "state=", "all"])
            .output()
    } else {
        std::process::Command::new("systemctl")
            .args([
                "list-units",
                "--type=service",
                "--all",
                "--plain",
                "--no-legend",
                "--no-pager",
            ])
            .output()
    };
    let Ok(output) = output else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    if cfg!(windows) {
        kiln_coexist::parse_sc_query(&text)
    } else {
        kiln_coexist::parse_systemctl_units(&text)
    }
}

/// Why a service's port can't be used ([ADR 0037] §2): who holds it. When that program
/// can't be inspected (on Linux, a system service running as another user), a running
/// system service of a kind that uses this port is named instead.
///
/// [ADR 0037]: ../../../docs/adr/0037-service-ports-and-coexistence.md
pub(crate) fn why_busy_service(
    listeners: &Listeners,
    port: u16,
    services: &[kiln_coexist::SystemService],
) -> String {
    let inspected = listeners.holder(port).is_some_and(|h| h.image.is_some());
    if !inspected
        && let Some(usual) = kiln_coexist::service_port(port)
        && let Some(service) = services
            .iter()
            .find(|s| s.running && usual.kinds.contains(&s.kind))
    {
        return format!(
            "probably used by the system's {} service ({})",
            service.kind, service.name
        );
    }
    why_busy(listeners, port)
}

/// "used by Laravel Herd (nginx.exe)", or why else it can't be used.
pub(crate) fn why_busy(listeners: &Listeners, port: u16) -> String {
    match listeners.holder(port) {
        Some(holder) => format!("used by {}", holder.describe()),
        None => match first_unprivileged_port() {
            Some(first) if port < first => {
                format!("only for root on this system (ports below {first})")
            }
            // Nobody listens, but binding fails: e.g. a range Windows reserves (Hyper-V, WSL).
            _ => "not available (reserved, or used by another program)".to_owned(),
        },
    }
}

/// The lowest port a normal user may listen on: Linux reserves those below it for root
/// (1024 unless changed). `None` where every port is open to users (Windows, macOS).
fn first_unprivileged_port() -> Option<u16> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    std::fs::read_to_string("/proc/sys/net/ipv4/ip_unprivileged_port_start")
        .ok()
        .and_then(|text| text.trim().parse().ok())
        .or(Some(1024))
        .filter(|&first| first > 0)
}

/// Decides the port `kind` uses for this start and saves it ([ADR 0019] §3). `chosen` is the
/// command-line port; `needed` is false for HTTPS without secure sites, where a busy port is
/// no reason to fail.
///
/// [ADR 0019]: ../../../docs/adr/0019-coexistence.md
pub(crate) fn choose_port(
    store: &mut StateStore,
    kind: &PortKind,
    chosen: Option<u16>,
    auto_ports: bool,
    needed: bool,
    listeners: &Listeners,
) -> Result<u16, String> {
    let auto = match chosen {
        Some(_) => false,
        None if auto_ports => true,
        None => is_auto(store, kind)?,
    };
    let current = match chosen {
        Some(port) => port,
        None => web::port_setting(store, kind.key, kind.preferred[0])?,
    };
    // The port and who picked it, saved together (I-53); nothing is saved when the start is
    // refused, so a busy port given by mistake isn't remembered.
    let save = |store: &mut StateStore, port: u16| -> Result<u16, String> {
        store
            .set_setting(kind.key, &port.to_string())
            .and_then(|()| store.set_setting(kind.auto_key, if auto { "1" } else { "0" }))
            .map_err(|e| e.to_string())?;
        Ok(port)
    };
    // A port Kiln picked moves back to a better one that is free again (I-93): once Herd
    // has quit, port 80 rather than 8080 for good. A port the user chose never moves.
    if auto
        && let Some(&better) = kind
            .preferred
            .iter()
            .take_while(|&&p| p != current)
            .find(|&&p| is_free(p))
    {
        say!(
            "{} port {better} is free again; Kiln uses it instead of {current}.",
            kind.purpose
        );
        return save(store, better);
    }
    if is_free(current) {
        return save(store, current);
    }
    let alternative = kiln_coexist::pick(kind.preferred, |p| p != current && is_free(p));
    if !auto {
        if !needed {
            return save(store, current);
        }
        let suggestion = alternative.map_or_else(
            || format!("kiln web start {} <port>", kind.flag),
            |p| format!("kiln web start {} {p}", kind.flag),
        );
        return Err(format!(
            "{} port {current} (your choice) is {}. Kiln doesn't move a port you chose; pick another ({suggestion}) or let Kiln choose (kiln web start --auto-ports).",
            kind.purpose,
            why_busy(listeners, current),
        ));
    }
    match alternative {
        Some(port) => {
            say!(
                "{} port {current} is {}; Kiln uses {port}.",
                kind.purpose,
                why_busy(listeners, current)
            );
            save(store, port)
        }
        None if !needed => save(store, current),
        None => Err(format!(
            "no free {} port: {current} is {}, and {} are all busy; choose one with kiln web start {} <port>",
            kind.purpose,
            why_busy(listeners, current),
            kind.preferred
                .iter()
                .filter(|&&p| p != current)
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", "),
            kind.flag
        )),
    }
}

/// Names other programs put in the hosts file (empty if it can't be read).
pub(crate) fn hosts_claims() -> Vec<Claim> {
    std::fs::read(crate::system_hosts_path())
        .map(|bytes| kiln_coexist::hosts_claims(&bytes))
        .unwrap_or_default()
}

/// Of `names`, those another program also claims in the hosts file, with its claim.
pub(crate) fn shared_names(names: &[String], claims: &[Claim]) -> Vec<(String, Claim)> {
    names
        .iter()
        .filter_map(|name| {
            claims
                .iter()
                .find(|c| c.name.eq_ignore_ascii_case(name))
                .map(|c| (name.clone(), c.clone()))
        })
        .collect()
}

/// After `kiln link` / `kiln park`: says which of `names` another tool also uses, and which
/// URL opens Kiln's site ([ADR 0019] §4).
///
/// [ADR 0019]: ../../../docs/adr/0019-coexistence.md
pub(crate) fn note_shared_names(store: &StateStore, names: &[String]) {
    let shared = shared_names(names, &hosts_claims());
    if shared.is_empty() {
        return;
    }
    let urls = web::site_urls(store);
    for (name, claim) in shared {
        let url = urls.get(&name).map_or("", String::as_str);
        say!(
            "Note: {name} is also in the hosts file for {}. Both point to this computer, so the port decides which server answers; Kiln's is {url}",
            claim.owner()
        );
    }
}

/// `php` on `PATH`, if it belongs to another tool.
pub(crate) fn php_from_tool(
    php_on_path: Option<&PathBuf>,
) -> Option<(kiln_coexist::Tool, PathBuf)> {
    let php = php_on_path?;
    kiln_coexist::tool_of(php).map(|tool| (tool, php.clone()))
}

/// The port `kind` uses: the saved one or, before the first `kiln web start`, the one it would
/// pick now, so URLs printed before that start are the ones it will serve.
pub(crate) fn planned_port(store: &StateStore, kind: &PortKind) -> Result<u16, String> {
    if store
        .setting(kind.key)
        .map_err(|e| e.to_string())?
        .is_some()
    {
        return web::port_setting(store, kind.key, kind.preferred[0]);
    }
    Ok(kiln_coexist::pick(kind.preferred, is_free).unwrap_or(kind.preferred[0]))
}

/// Whether Kiln picks `kind`'s port itself (see [`PortKind`]'s `auto_key`).
pub(crate) fn is_auto(store: &StateStore, kind: &PortKind) -> Result<bool, String> {
    Ok(
        match store.setting(kind.auto_key).map_err(|e| e.to_string())? {
            Some(flag) => flag == "1",
            None => store
                .setting(kind.key)
                .map_err(|e| e.to_string())?
                .is_none(),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Docker publishes a port on every address, and Windows still gives 127.0.0.1's to Kiln's.
    #[test]
    fn of_two_programs_on_a_port_the_one_clients_reach_is_meant() {
        let at = |ip: &str, port, pid| (SocketAddr::new(ip.parse().unwrap(), port), pid);
        let docker = [at("0.0.0.0", 3306, 1), at("::", 3306, 1)];
        let both =
            Listeners([&docker[..], &[at("::1", 3306, 3), at("127.0.0.1", 3306, 2)]].concat());
        assert_eq!(both.reached(3306), Some(2));
        assert_eq!(Listeners(docker.to_vec()).reached(3306), Some(1));
        assert_eq!(Listeners(vec![at("::1", 3306, 3)]).reached(3306), Some(3));
        assert_eq!(
            Listeners(vec![at("127.0.0.53", 53, 4)]).reached(53),
            Some(4)
        );
        assert_eq!(
            Listeners(vec![at("192.168.1.5", 3306, 5)]).reached(3306),
            None
        );
    }

    /// A port something else holds, and a kind that prefers it over a free one.
    fn setup() -> (
        tempfile::TempDir,
        StateStore,
        TcpListener,
        PortKind,
        u16,
        u16,
    ) {
        // Below what systems hand out, and each test's own: another test beside this one can't get it.
        static NEXT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(21_000);
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = StateStore::open_dir(dir.path()).unwrap();
        let held = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let busy = held.local_addr().unwrap().port();
        let free = (0..200)
            .map(|_| NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
            .find(|&p| is_free(p))
            .expect("a free port");
        let preferred: &'static [u16] = Box::leak(vec![busy, free].into_boxed_slice());
        let kind = PortKind { preferred, ..HTTP };
        (dir, store, held, kind, busy, free)
    }

    #[test]
    fn a_busy_port_is_replaced_by_the_next_free_one_and_remembered() {
        let (_dir, mut store, _held, kind, _busy, free) = setup();
        let none = Listeners::default();
        assert_eq!(
            choose_port(&mut store, &kind, None, false, true, &none),
            Ok(free)
        );
        assert_eq!(store.setting(kind.key).unwrap(), Some(free.to_string()));
        assert!(is_auto(&store, &kind).unwrap());
        // Still free next time: the same port, so URLs don't change.
        assert_eq!(
            choose_port(&mut store, &kind, None, false, true, &none),
            Ok(free)
        );
    }

    #[test]
    fn a_picked_port_moves_back_once_the_better_one_is_free_again() {
        let (_dir, mut store, held, kind, busy, free) = setup();
        let none = Listeners::default();
        assert_eq!(
            choose_port(&mut store, &kind, None, false, true, &none),
            Ok(free)
        );
        // The other program goes away (Herd quits): Kiln takes its first choice again.
        drop(held);
        assert_eq!(
            choose_port(&mut store, &kind, None, false, true, &none),
            Ok(busy)
        );
        assert_eq!(store.setting(kind.key).unwrap(), Some(busy.to_string()));
    }

    #[test]
    fn a_chosen_port_is_never_moved_back() {
        let (_dir, mut store, held, kind, busy, free) = setup();
        let none = Listeners::default();
        assert_eq!(
            choose_port(&mut store, &kind, Some(free), false, true, &none),
            Ok(free)
        );
        drop(held);
        assert_eq!(
            choose_port(&mut store, &kind, None, false, true, &none),
            Ok(free),
            "the user's choice stays, even with {busy} free"
        );
    }

    #[test]
    fn a_chosen_port_is_kept_and_a_conflict_suggests_a_free_one() {
        let (_dir, mut store, _held, kind, busy, free) = setup();
        let none = Listeners::default();
        let err = choose_port(&mut store, &kind, Some(busy), false, true, &none).unwrap_err();
        assert!(err.contains("doesn't move a port you chose"), "{err}");
        assert!(err.contains(&format!("--http-port {free}")), "{err}");
        assert!(err.contains("--auto-ports"), "{err}");
        assert_eq!(
            store.setting(kind.key).unwrap(),
            None,
            "refused: nothing saved"
        );
        // Not needed (HTTPS without secure sites): no reason to fail, and it is remembered.
        assert_eq!(
            choose_port(&mut store, &kind, Some(busy), false, false, &none),
            Ok(busy)
        );
        assert!(!is_auto(&store, &kind).unwrap());
        assert!(choose_port(&mut store, &kind, None, false, true, &none).is_err());
        // --auto-ports hands the port back to Kiln.
        assert_eq!(
            choose_port(&mut store, &kind, None, true, true, &none),
            Ok(free)
        );
    }

    #[test]
    fn a_port_saved_before_automatic_ports_counts_as_chosen() {
        let (_dir, mut store, _held, kind, busy, _free) = setup();
        store.set_setting(kind.key, &busy.to_string()).unwrap();
        assert!(!is_auto(&store, &kind).unwrap());
        assert!(choose_port(&mut store, &kind, None, false, true, &Listeners::default()).is_err());
    }

    #[test]
    fn urls_before_the_first_start_use_the_port_it_will_pick() {
        let (_dir, mut store, _held, kind, busy, free) = setup();
        assert_eq!(
            planned_port(&store, &kind),
            Ok(free),
            "nothing saved: the pick"
        );
        store.set_setting(kind.key, &busy.to_string()).unwrap();
        assert_eq!(planned_port(&store, &kind), Ok(busy), "saved: that one");
    }

    #[test]
    fn shared_names_match_without_case() {
        let claims = kiln_coexist::hosts_claims(
            b"# Herd generated Hosts. Do not change.\n127.0.0.1 blog.test\n# End Herd generated Hosts\n",
        );
        let shared = shared_names(&["Blog.test".into(), "shop.test".into()], &claims);
        assert_eq!(shared.len(), 1);
        assert_eq!(shared[0].0, "Blog.test");
        assert_eq!(shared[0].1.owner(), "Laravel Herd");
    }
}
