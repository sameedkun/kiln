# Databases and services

Kiln runs the servers a project needs, each with its own data. They run as you, start again with Kiln,
and can only be reached from this PC.

![The Services page, with five services and the sites that use them](../images/services.png)

## Add one

On **Services**, press **Add a service** and pick one, or:

```powershell
kiln service add mysql
```

Kiln downloads it from its publisher, checks the file, and starts it.

| Service | For | Usual port |
|---|---|---|
| `mysql`, `mariadb` | Databases | 3306 |
| `postgres` | Database | 5432 |
| `mongodb` | Database | 27017 |
| `redis` | Cache, sessions, queues | 6379 |
| `mailpit` | Catching mail | 1025, and 8025 for its page |
| `meilisearch` | Search | 7700 |
| `opensearch`, `elasticsearch` | Search | 9200 |
| `rustfs` | S3 storage | 9000, and 9001 for its page |
| `reverb` | Laravel's WebSockets | 8080 |
| `pgadmin` | A page to look inside PostgreSQL | 5050 |

`kiln service catalog` lists the versions Kiln has, and each one's licence. You can have several versions side by
side: `kiln service add mysql --version 8.4` gives you `mysql-8.4` beside `mysql-9.7`.

**The port is taken?** Kiln uses the next free one, and tells you. `kiln service list` shows them all.

**OpenSearch and Elasticsearch** each need about 1 GB of memory.

## Connect a site

Open the site, press **Use a service…** and choose it. Or, in the project's folder:

```powershell
kiln env use mysql-9.7
```

For a database, Kiln makes one named after the project if it isn't there. It shows what it will change in `.env`
before it does:

![The change to .env, with each value before and after](../images/preview.png)

`kiln undo` puts the old values back.

- **Redis** can also take over Laravel's cache, sessions and queue: add `--cache`, `--session` or
  `--queue`.
- **WordPress** gets the same in `wp-config.php`, for a database or Redis.
- **OpenSearch and Elasticsearch** aren't written in `.env`: Laravel has no settings of its own for
  them.

To connect another program, use `127.0.0.1`, the port, and the login:

| Service | User | Password |
|---|---|---|
| MySQL, MariaDB | `root` | none |
| PostgreSQL | `postgres` | none |

## Look inside

```powershell
kiln tool add phpmyadmin
```

phpMyAdmin is then at `http://pma.test`, and Adminer (`kiln tool add adminer`) at `http://adminer.test`. Both know
the servers Kiln runs. pgAdmin is on a PostgreSQL service's page, under **Tools**. For a command line,
`kiln db mysql-9.7 shop` opens the database's own client.

## Mail

With Mailpit in use, everything the site sends lands there and nowhere else. Read it at
`http://mailpit.test`.

## A server you already have

Kiln can use a MySQL, MariaDB, PostgreSQL, Redis or MongoDB that it doesn't run, such as Herd's, XAMPP's or a Windows
service. On **Services**, choose **Add a service → Connect to a server…**, or:

```powershell
kiln service attach mysql --port 3306 --name old
```

Kiln never starts, stops or changes that server. You can connect sites to it, and dump, snapshot and copy its
databases. `kiln service detach old` forgets it. To move its databases into Kiln, see
[Move your databases](moving-databases.md).

## Settings of a service

MySQL, MariaDB and PostgreSQL have **Edit its settings** on their page, under **Tools**. Kiln restarts the service with the
new settings. If it doesn't start, the old ones go back.

**MySQL's binary log is off.** It keeps a copy of every change for 30 days, which fills the disk, and
few projects need it. If yours does, add `log_bin=binlog` there.

## Update a service

When there is a newer patch, the Services page offers **Update all…**, or:

```powershell
kiln service update mysql-9.7
```

The data stays. If a database service is running, Kiln takes a snapshot of its databases first, unless you
turned its own snapshots off. If the new one doesn't start, Kiln goes back
to the old one. `kiln service rollback mysql-9.7` goes back later. New versions arrive with a new Kiln.

This never moves you from one series to the next, such as MySQL 8.4 to 9.7. For that, add the new one
beside it and copy the databases over:

```powershell
kiln migrate databases mysql-8.4 mysql-9.7
```

## Remove a service

```powershell
kiln service remove mysql-9.7
```

Its data stays on disk. With `--delete-data` the data goes too, **and so do its snapshots**.

## What was tried

Kiln's tests run every service in the table on Windows, and connect a real Laravel project to the
databases, Redis, Mailpit, RustFS and Reverb. Two things have been tried less:

- **Updating a service** from one patch to the next hasn't been done with a real pair of versions in a test.
  Write a [dump](snapshots.md#write-a-dump) first if the data matters.
- **WordPress's `wp-config.php`** was tested on sample files, not with a whole WordPress.

[Snapshots and dumps](snapshots.md) covers keeping copies.

## Something Kiln doesn't have

A small file makes any Windows program a service: [Run a service of your own](your-own-service.md).
