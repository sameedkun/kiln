# 0108. Finding databases in Docker and Podman

- **Status:** accepted
- **Date:** 2026-12-26
- **Task:** milestone 2 of the [roadmap](../internal/ROADMAP.md) · Adds to
  [ADR 0097](0097-copying-databases.md) §2 and [0099](0099-moving-databases-in-the-app.md)

## Context

Kiln copies from any server with a port on this PC. It finds those by who listens on the port, and for a
container that is Docker or WSL, on whatever port. So only 3306 and 5432 were taken for databases, with no word
about which project's they are, and a second project's database on 3307 wasn't seen.

## Decision

1. **Ask `docker ps --all` and `podman ps --all`,** when they are on the PATH, for each container's name,
   image, state and ports, as text with a format both know. It changes nothing, starts no engine, and is given
   up after six seconds.
2. **By the image's own name:** `mysql`, `mariadb`, `postgres`, `percona`, `postgis`, `pgvector`,
   `timescaledb`, from any registry and owner. Since [ADR 0113](0113-redis-mongodb-and-sqlite.md) also `redis`,
   `valkey` and `mongo`. `mysqld-exporter` isn't one.
3. **A container with a port here** is a server like any other, by its own name, and is copied the same way: its
   login, then its data through the port. Kiln runs nothing inside it.
4. **One that is stopped, or without a port here,** is listed with what to do. Kiln doesn't start containers.

## Consequences

- An image with another name, such as a project's own, is only found on the usual ports, as before.
- A container in a WSL system's own Docker is only found by its port, unless that `docker` is on Windows' PATH.
- Checked on CI with real Docker and Podman: what they list. Since 2026-12-26 also copies out of real
  containers of MySQL 8.4 and 5.7, MariaDB 11.4 and PostgreSQL 17, found by name and logged in to with the
  password they were started with (`crates/kiln-cli/tests/containers.rs`).
- A container has none of its tools on this PC, so Kiln's own are used. MySQL 9's can't log in to 5.7: each
  version Kiln has is tried, and the one that could is kept for that server.

## Alternatives considered

- **Docker's API over its pipe.** Rejected: another protocol and version to keep up with, and Podman's
  pipe has another name on every PC.
- **Reading a volume's files.** Rejected, as in ADR 0097: only a server reads its own files safely.
