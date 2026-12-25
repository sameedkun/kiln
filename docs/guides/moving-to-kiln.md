# Move from another tool

You can try Kiln beside Herd, Laragon, XAMPP, WampServer or DBngin. **Kiln never stops, changes or
removes another tool.** If you don't like it, [uninstall it](uninstalling.md) and carry on as before.

## Side by side

- **Ports.** If the other tool has ports 80 and 443, Kiln uses 8080 and 8443. A site is then at
  `http://shop.test:8080`.
- **Names.** If both tools serve a `shop.test`, the port decides which one answers. `kiln doctor` names
  such sites.
- **Databases.** A service whose usual port is taken gets the next free one.
- **The terminal.** Once you put Kiln's `php` on your PATH, it comes before the other tool's. Leave that
  step out while you are trying Kiln.

`kiln doctor` lists the other tools it finds, and which program has each port.

## Your projects

**From Herd,** `kiln migrate sites` brings your parked folders, links, HTTPS, PHP versions and proxies over in one
go, and takes them back if you change your mind: [Move from Herd](moving-from-herd.md).

From another tool, your projects stay in the folders they are in. Park the same folder in Kiln:

```powershell
kiln park D:\Code
```

Then set what each project needs: its [PHP version](php.md#choose-the-version), HTTPS, and other
[names](sites.md#more-names-for-a-site).

**A project with a `herd.yml`:** in its folder,

```powershell
kiln import herd
```

writes the matching [`kiln.toml`](kiln-toml.md) and links the folder. The name, PHP version, HTTPS, aliases and
services come over. Kiln names what doesn't.

## Your databases

There are two ways. Neither changes the old server:

- **Stay on the old server.** Tell Kiln about it, and point projects at it:
  [A server you already have](services.md#a-server-you-already-have).
- **Copy the databases into Kiln.** Kiln checks every copy, and leaves the originals as they are:
  [Move your databases](moving-databases.md).

Redis and MongoDB data aren't copied. Files in MinIO or another S3 server aren't either.

## When you are ready to switch

1. Quit the other tool, and keep it from starting with Windows.
2. Run `kiln web restart`. Kiln moves to ports 80 and 443 if it was the one to choose the ports.
3. Run `kiln shims install`, so `php`, `composer` and `node` in a terminal are Kiln's.
4. Open your sites. `kiln doctor shop` checks one of them: its `.env`, packages, database and answer.

Keep the old tool's data until you are sure.

## What was tried

Kiln has been run beside Laravel Herd on Windows 11, with both serving sites, and Herd's sites were brought over
from a real Herd. Copying databases with
DBngin's MySQL programs was tried and works. Moving from Herd's own databases, XAMPP, Laragon and
WampServer goes the same way but hasn't been tried. If something is different there, please
[say so](https://github.com/sameedkun/kiln/issues).
