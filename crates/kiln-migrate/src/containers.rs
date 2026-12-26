//! Database servers in containers, from what `docker ps` and `podman ps` list: which images are
//! databases, and the port on this PC that leads to each.

use crate::Engine;

/// What to ask both programs for: a line per container, its fields between tabs.
pub const FORMAT: &str = "{{.Names}}\t{{.Image}}\t{{.State}}\t{{.Ports}}";

/// A container whose image is a database server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Container {
    pub name: String,
    pub image: String,
    pub engine: Engine,
    pub running: bool,
    /// Held still: it is there, and answers nobody.
    pub paused: bool,
    /// The port on this PC that leads to the server; `None` when none is published here.
    pub port: Option<u16>,
}

/// Which server an image is, by its name without registry, owner and tag. Only names that are
/// servers: `mysql-exporter` or `postgres-backup` isn't one.
fn engine_of(image: &str) -> Option<Engine> {
    let name = image.rsplit('/').next()?;
    let name = name.split(['@', ':']).next()?.to_ascii_lowercase();
    match name.as_str() {
        "mysql" | "mysql-server" | "percona" | "percona-server" => Some(Engine::Mysql),
        "mariadb" | "mariadb-server" => Some(Engine::Mariadb),
        "postgres" | "postgresql" | "postgis" | "pgvector" | "timescaledb" | "timescaledb-ha" => {
            Some(Engine::Postgres)
        }
        "redis" | "valkey" => Some(Engine::Redis),
        "mongo" | "mongodb" | "mongodb-community-server" => Some(Engine::Mongodb),
        _ => None,
    }
}

/// The port of this PC that leads to `inside`, from a list such as
/// `0.0.0.0:3307->3306/tcp, [::]:3307->3306/tcp, 33060/tcp`. Ranges are `3306-3307->3306-3307/tcp`.
fn published(ports: &str, inside: u16) -> Option<u16> {
    let range = |text: &str| -> Option<(u16, u16)> {
        let (first, last) = text.split_once('-').unwrap_or((text, text));
        Some((first.parse().ok()?, last.parse().ok()?))
    };
    ports.split(',').find_map(|entry| {
        let (here, there) = entry.trim().split_once("->")?;
        let (first, last) = range(there.strip_suffix("/tcp")?)?;
        // Only what a program on this PC reaches as 127.0.0.1.
        let (address, here) = here.rsplit_once(':').unwrap_or(("", here));
        let near = ["", "0.0.0.0", "127.0.0.1", "[::]", "::", "*"].contains(&address);
        if !near || !(first..=last).contains(&inside) {
            return None;
        }
        range(here)?.0.checked_add(inside - first)
    })
}

/// The database servers in what `ps --all --format FORMAT` printed; a line that isn't one is
/// passed over.
#[must_use]
pub fn read(text: &str) -> Vec<Container> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.trim_end_matches('\r').split('\t');
            let (name, image) = (fields.next()?.trim(), fields.next()?.trim());
            let state = fields.next()?.trim();
            let engine = engine_of(image)?;
            Some(Container {
                name: name.to_owned(),
                image: image.to_owned(),
                engine,
                running: state.eq_ignore_ascii_case("running"),
                paused: state.eq_ignore_ascii_case("paused"),
                port: published(fields.next().unwrap_or_default(), engine.port()),
            })
        })
        .filter(|c| !c.name.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_images_that_are_database_servers_count() {
        for (image, engine) in [
            ("mysql:8.4", Some(Engine::Mysql)),
            ("docker.io/library/mysql:8.0", Some(Engine::Mysql)),
            ("bitnami/mariadb@sha256:0123", Some(Engine::Mariadb)),
            (
                "localhost:5000/team/postgres:17-alpine",
                Some(Engine::Postgres),
            ),
            ("pgvector/pgvector:pg17", Some(Engine::Postgres)),
            ("mysql", Some(Engine::Mysql)),
            ("prom/mysqld-exporter:v0.15", None),
            ("prodrigestivill/postgres-backup-local", None),
            ("redis:8", Some(Engine::Redis)),
            ("docker.io/valkey/valkey:8-alpine", Some(Engine::Redis)),
            ("mongo:7", Some(Engine::Mongodb)),
            ("mongo-express", None),
            ("oliver006/redis_exporter", None),
            ("redis/redisinsight:2.60", None),
            ("3f2a9b", None),
            ("", None),
        ] {
            assert_eq!(engine_of(image), engine, "{image}");
        }
    }

    #[test]
    fn the_port_is_the_one_on_this_pc() {
        for (ports, inside, port) in [
            (
                "0.0.0.0:3307->3306/tcp, [::]:3307->3306/tcp, 33060/tcp",
                3306,
                Some(3307),
            ),
            (":::5433->5432/tcp", 5432, Some(5433)),
            ("127.0.0.1:3306->3306/tcp", 3306, Some(3306)),
            (
                "33060/tcp, 0.0.0.0:13306-13307->3305-3306/tcp",
                3306,
                Some(13307),
            ),
            ("3306/tcp, 33060/tcp", 3306, None),
            // Only another address of this PC, another port, or UDP.
            ("192.168.1.5:3307->3306/tcp", 3306, None),
            ("0.0.0.0:33060->33060/tcp", 3306, None),
            ("0.0.0.0:3307->3306/udp", 3306, None),
            ("0.0.0.0:x->3306/tcp", 3306, None),
            ("", 3306, None),
        ] {
            assert_eq!(published(ports, inside), port, "{ports}");
        }
    }

    #[test]
    fn a_list_is_read_line_by_line() {
        let text = "shop-db-1\tmysql:8.4\trunning\t0.0.0.0:3307->3306/tcp\r\n\
                    old\tpostgres:15\texited\t\n\
                    still\tmariadb:11\tpaused\t0.0.0.0:3308->3306/tcp\n\
                    cache\tredis:8\trunning\t0.0.0.0:6379->6379/tcp\n\
                    WARNING: something else\n";
        let all = read(text);
        assert_eq!(all.len(), 4);
        assert_eq!((all[3].engine, all[3].port), (Engine::Redis, Some(6379)));
        assert_eq!((all[2].running, all[2].paused), (false, true));
        assert_eq!(
            (all[0].name.as_str(), all[0].running, all[0].port),
            ("shop-db-1", true, Some(3307))
        );
        assert_eq!(
            (all[1].name.as_str(), all[1].running, all[1].port),
            ("old", false, None)
        );
    }
}
