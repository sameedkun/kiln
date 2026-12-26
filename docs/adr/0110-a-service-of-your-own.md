# 0110. A service of your own

- **Status:** accepted
- **Date:** 2026-12-26
- **Task:** milestone 7 of the [roadmap](../internal/ROADMAP.md), services as definitions ·
  Adds to [ADR 0035](0035-services.md) §2 and [0036](0036-service-framework.md)

## Context

Kiln's kinds of service are compiled in. Someone who needs NATS, Qdrant or a tool of their company's starts it by
hand beside Kiln. Several well-known ones (Valkey, Memcached, Typesense, RabbitMQ without Erlang) have no build for
Windows from their own publisher, so Kiln can't offer them natively whatever it does.

## Decision

1. **A kind can be a file,** `%APPDATA%\Kiln\services\<kind>.toml`: a name, a program, its arguments, its ports,
   and what a project's `.env` gets. It becomes a `ServiceProvider` like the others, so everything else (ports,
   starting, crashes, logs, the pages, wiring) is the code that is there.
2. **The program is on the PC, or a download with its SHA-256,** which goes through the same installer as
   Kiln's pinned ones: only `https`, only with that checksum, and no path out of its folder.
3. **`kiln service define <file>`** checks the file, shows what it would run, asks, and keeps a copy. Again for a
   changed one, with what was before. `undefine` forgets it, once no instance is left.
4. **The user's, never a project's.** `kiln.toml` can ask for a kind by name and can't define one. The app can add an
   instance; defining was only in the terminal, until [ADR 0115](0115-defining-a-service-in-the-app.md) on the same day.
5. **A file that is wrong is only its own trouble:** its service isn't started, with the reason, and the others are.
6. **Whose program it is** was told by its folder. One from outside Kiln's folder is Kiln's when the services
   supervisor started it.

## Consequences

- Kiln knows of such a service what the file says: no snapshots, no updates, no check that it only listens on
  this PC.
- Without `stop`, it is ended after the usual ten seconds. A `stop` begins with `{program}` or a whole path; one
  that can't be started is said in the service's log ([I-161](../issues.md#i-161)).
- Its page takes no name a site or a proxy has, a parked site's included. Kiln keeps where the page's proxy leads, and
  moves it or takes it away when the file says something else, at the next start or when the service is removed
  ([I-160](../issues.md#i-160)).
- An instance keeps the version it was added with, and Kiln knows only the version the file has. So another one is
  refused while an instance is there ([I-155](../issues.md#i-155)); this said first that it is for the next
  instance. `kiln service update` leaves it alone.
- A running instance goes on as it was started until it is started again, whatever becomes of its file. It then
  gets a port for each the file names.
- Another download under the version an instance has is refused too: the two would be one folder.
- The definition's texts are kept in memory for as long as the program runs, once for each change.
- Checked with NATS 2.15.4 as a download, and with a Mailpit from another folder.

## Alternatives considered

- **Plugins,** as programs or WebAssembly. Rejected for now: a file covers what was asked for, and can't do more
  than start a program.
- **A list of definitions online.** Later, if people share theirs: it needs somebody to vouch for each.
- **Containers.** A container may be a source to copy from ([ADR 0108](0108-databases-in-containers.md)); running them is
  another product's work.
