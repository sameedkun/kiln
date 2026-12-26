# PHP

Kiln keeps its own PHP versions, side by side. They don't touch a PHP you installed yourself.

![The PHP page, with versions, debugging switches and extensions](../images/php.png)

## Install a version

On the **PHP** page, press **Install a version**, or:

```powershell
kiln php available
kiln php install 8.4
```

Kiln offers PHP 7.4 to 8.6, the builds from windows.php.net. It uses and tests 8.4 and 8.5 the most.
Versions that PHP itself no longer supports get no security fixes. Use them only for old projects.

## Choose the version

The default serves every project that doesn't ask for another:

```powershell
kiln php default 8.4
```

For one project, use the PHP choice on the site's page, or `kiln isolate`:

```powershell
kiln isolate 8.3 shop
```

To give your team the same version, write it in the project's [`kiln.toml`](kiln-toml.md):

```toml
[php]
version = "8.3"
```

The first of these that names a version counts:

1. `kiln isolate`, or the choice on the site's page. `kiln unisolate shop` takes it back.
2. The project's `kiln.toml`.
3. The project's `.php-version`.
4. Its `composer.json`, but only when it doesn't allow your default. Kiln then uses the newest PHP you have
   that it does allow.
5. Your default.

`kiln which` in the project's folder says which one it was. Kiln never installs a PHP by itself.

## In a terminal

```powershell
kiln shims install
```

After this, `php` and `composer` in a new terminal use the version of the project you are in. It puts
Kiln's folder first on your own PATH, and asks before it does. `kiln undo` takes it off.

If you get another PHP or Composer, `kiln which` says what runs in a folder and why. Windows puts the PATH
of the whole PC before your own, so a PHP installed for everyone still comes first.

For Tab to complete Kiln's commands in PowerShell, add this line to your profile (`notepad $PROFILE`):

```powershell
kiln completion powershell | Out-String | Invoke-Expression
```

It also knows `bash`, `zsh`, `fish` and `elvish`.

You can also run a project's own commands without the shims:

```powershell
kiln run shop artisan migrate
```

## Extensions

They are switches on the PHP page. In a terminal:

```powershell
kiln php ext list
kiln php ext on xsl gmp
```

New versions start with curl, exif, fileinfo, gd, intl, mbstring, mysqli, openssl, the PDO drivers for MySQL,
PostgreSQL and SQLite, sodium, sqlite3 and zip. For PHP 8.2 to 8.5, Kiln adds phpredis too.

Kiln can turn on the extensions that come with PHP, and phpredis. It can't add others from PECL.

## OPcache

PHP keeps a compiled copy of your code in memory, and an edit shows on the next request. Its switch is under
**Extensions** on the PHP page, except in PHP 8.5 and newer, where it is part of PHP.

To let PHP look less often, set `opcache.revalidate_freq` in `php.ini` (in seconds): Kiln then keeps to that.

## php.ini

**Edit php.ini…** in a version's menu on the PHP page. PHP is started once with the new file before it
is used: if PHP complains, nothing changes. The last ten versions are kept.

Kiln starts you with a memory limit of 512 MB, 60 seconds per request, and 64 MB uploads.

## Update PHP

```powershell
kiln php update
```

This installs the newest patch of each version and switches to it. The one before is kept, and `kiln php
rollback` goes back to it. A site pinned to an exact patch, such as `8.4.26`, stays on it.

## How many requests at once

Each version serves four requests at the same time. A fifth waits. `kiln php workers 8` changes that,
from 1 to 32. So does **Settings → Sites**.

[Xdebug](debugging.md#xdebug) has its own section.
