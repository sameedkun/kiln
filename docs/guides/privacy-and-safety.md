# Privacy and safety

## What Kiln sends

There is no account and no telemetry. Kiln goes online for what you ask of it:

| When you | Kiln contacts |
|---|---|
| Install PHP, Node, Composer or a service, or look at which versions there are | That publisher's own site |
| Start a new project, or set up a clone | Composer's and npm's package sites, as Composer and npm do |
| Share a site publicly | Cloudflare, for as long as you share |
| Check for a new Kiln, or let Kiln check | GitHub |
| Run Stripe webhooks | Stripe, with your project's test key |

Checking for a new Kiln is off until you turn it on.

The programs you run through Kiln, and your own projects, can go online by themselves. Kiln doesn't stop
them.

## Who can reach your sites

Only your own PC. The web server, databases and other services listen on this PC's internal address, `127.0.0.1`. The one
exception is a site you [share](sharing.md), while you share it.

**Databases have no password.** Any program that runs on your PC can open them. That is usual for local
development, but don't put real customers' data in them without thinking about that.

## What runs with more rights

Kiln runs as you. The few changes that need an administrator go through a small helper program. It has
a fixed list of things it can do, such as writing Kiln's part of the hosts file. Windows asks you each time.

## Downloads

Every download is checked before it is used:

- **PHP, services and tools:** against a checksum that is built into Kiln, or that the publisher lists.
- **Node:** against the signature of Node's release team.
- **A new Kiln:** against the signature of Kiln's own key.

## Every change can be undone

![History, with Undo on a change to a .env file](../images/history.png)

**History** lists what Kiln changed outside its own folders: your PATH, certificates, site names, `.env` files. Each can
be undone. Kiln shows what it will put back first. If you edited that file since, Kiln doesn't
overwrite your edit unless you say so.

Some things can't be undone: a database you deleted, or what a project's own command did. For databases, Kiln
[takes a snapshot first](snapshots.md#the-ones-kiln-takes-itself).

## Your secrets

- A project's `.env` stays in the project. Kiln hides the values of keys, passwords and tokens when it lists them.
- `kiln doctor` names settings, never their values. It does show project names and folders, so read it before
  you post it.
- [AI assistants](ai-assistants.md) can only read, unless you allow more. They see names, logs and history, and a
  log can have anything in it.

## Report a security problem

Please follow [SECURITY.md](../../SECURITY.md), and don't open a public issue.
