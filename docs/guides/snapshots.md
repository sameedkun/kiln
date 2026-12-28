# Snapshots and dumps

A **snapshot** is a copy of a database that Kiln keeps, to go back to. A **dump** is a `.sql` file that
is yours: to keep elsewhere, or give to someone. Both work with MySQL, MariaDB and PostgreSQL.

> **Snapshots aren't a backup.** They are on the same disk as the database. For databases you care
> about, keep dumps somewhere else.

## Take a snapshot, and go back to it

On a database service's page, open **Snapshots**. In a terminal:

```powershell
kiln db snapshot mysql-9.7 shop
kiln db snapshots mysql-9.7
```

The second lists them by file name. To go back to one:

```powershell
kiln db rollback mysql-9.7 shop--20261226-101500.sql
```

Going back replaces what is in the database now. Kiln asks first, and keeps a snapshot of the database as it is
at that moment.

## The ones Kiln takes itself

Before a step that could lose data, Kiln takes a snapshot of the database:

| Before | If the snapshot can't be made |
|---|---|
| Switching a site's Git branch with Kiln | Kiln warns, and goes on |
| `kiln run shop artisan migrate`, and also `db:wipe` and `db:seed` | Kiln warns, and goes on |
| Deleting a database with Kiln | Nothing is deleted |
| Going back to a snapshot | Nothing is changed |
| Loading a dump over a database that has data | Nothing is loaded |
| Updating a database service that is running | It isn't updated |

**This covers what you do through Kiln.** If you run `php artisan migrate:fresh` in a terminal
yourself, Kiln doesn't see it and there is no snapshot.

Kiln keeps the newest ten of its own per database and deletes older ones. It never deletes a snapshot you took.
To keep one of Kiln's, press **Keep** beside it.

**Settings → Data** can turn these off, change how many are kept, and turn on a daily one for each database
a site uses. In a terminal:

```powershell
kiln db snapshot-settings --daily on --keep 20
```

Kiln doesn't take snapshots by itself of a [server it doesn't run](services.md#a-server-you-already-have).

## If a rollback was cut off

Going back to a snapshot, or loading a dump, empties the database and fills it again. If the PC goes off in the middle,
only a part of it is there. Kiln then says so on the service's page, in `kiln db list` and in `kiln doctor`, and has kept a
snapshot of what the database held before:

- **Put it back…** on the service's **Databases** goes back to that one. In a terminal, `kiln db list mysql-9.7` shows the
  command.
- **It's right as it is** keeps that snapshot and ends the message. In a terminal: `kiln db accept mysql-9.7 shop`.

Updating Kiln, `kiln shutdown` and stopping the service wait for a rollback or a load to finish. So does a snapshot or a dump
of it.

## Write a dump

```powershell
kiln db dump mysql-9.7 shop
```

This writes a `.sql` file in the current folder, and never over an existing one. Add `--output` to choose the
file. Leave the database out to dump all of them.

## Load a dump

```powershell
kiln db restore mysql-9.7 shop.sql shop
```

The database is made if it isn't there. If it is, Kiln asks, and keeps a snapshot first. If the file
doesn't load, the database is put back.

Loading a dump of a whole server, without naming a database, asks first but takes **no** snapshots. A PostgreSQL one
replaces no database: Kiln refuses it while the server has one of the databases in it. Users the server has keep their
password and rights.

## Other services

MongoDB, Redis, RustFS and the search servers have no snapshots or dumps in Kiln. Use their own tools.

## What a snapshot doesn't keep

MySQL's and MariaDB's own dump tools write a `FLOAT` with six digits: `10000.78` comes back as `10000.8`. Kiln
says so when it takes a snapshot or a dump of a database with such values, and before it rolls one back.
`DOUBLE` and `DECIMAL` are exact.

MySQL's tool also can't write a scheduled event with `;;` in it, and leaves out that one and those after it. Kiln
warns when that happens.
