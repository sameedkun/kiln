# See what a site does

## Requests

The **Requests** tab on a site's page shows how fast the site answers, how many requests failed, and
the slowest ones. In a terminal:

```powershell
kiln requests shop
```

The figures come from the web server's own log, and say since when. Kiln shows a request's time and
status. To see the database queries behind one, and the line of your code each comes from, turn on recording:
[Find slow queries](queries.md).

## Logs

![A site's log, with a warning and an error](../images/logs.png)

The **Logs** tab follows the site's log, and you can show only errors or warnings. A line that names a file, such as
`User.php:42`, opens there in your editor. Workers and Vite have their logs in the same tab.

The **Logs** page has all the others: the web server, PHP, each service, and Kiln itself. In a
terminal, the first command lists them and the second shows one:

```powershell
kiln logs
kiln logs php
```

## The queue

For a Laravel site, the **Queue** tab says how many jobs wait, whether Kiln runs a worker for them, and which
jobs failed. Open one for its whole error. **Run again** puts it back on its queue, and **Delete…** asks first,
as a deleted job can't be run again.

```powershell
kiln queue show shop
kiln queue retry shop all
```

Jobs that wait need a worker: start **Queue worker** under **Dev processes** on the Overview tab. With
`QUEUE_CONNECTION=sync` there is no queue, and jobs run in the request that makes them.

## Dumps

In a Laravel project, `dump()` normally prints into the page. Start **Dumps** under **Dev processes**, and Kiln
collects them in the **Dumps** tab instead. That keeps pages and JSON answers clean.

Kiln asks before it changes two lines in the site's `.env` for this. `dd()` still ends the request, after sending
its dump. When you stop Dumps, dumps go back into the page.

## Xdebug

Xdebug makes PHP slow, so Kiln keeps it apart: only a request that asks for it is debugged. All others stay
fast, and you can leave it on.

```powershell
kiln php xdebug on
```

Or use a version's menu on the **PHP** page. Kiln has Xdebug for PHP 8.2 to 8.5.

Then:

1. Let your editor listen for Xdebug, on port 9003. That is the usual one.
2. Set a breakpoint.
3. Ask for debugging in the request: with your browser's Xdebug helper, or by adding
   `?XDEBUG_SESSION_START=1` to the address.

One request is debugged at a time per PHP version. A second one waits.

### Profiles and traces

```powershell
kiln php xdebug mode debug profile
```

Now a request with `?XDEBUG_TRIGGER=1` also writes a profile. `trace` writes every call. `kiln php xdebug
status` says where the files are, and `kiln php xdebug clear` deletes them. Kiln doesn't show
profiles: open them in a tool such as QCacheGrind.

### Test coverage

It needs nothing turned on. Kiln loads Xdebug for that one run:

```powershell
kiln run shop pest --coverage
```

## Commands and Tinker

The **Commands** tab runs Artisan, Composer and the project's own tools with the site's PHP version. **Tinker**,
below them, runs a piece of PHP inside a Laravel app. In a terminal:

```powershell
kiln run shop --list
kiln tinker shop 'echo App\Models\User::count();'
```

Tinker shows what the code prints, so use `echo`. Both work on the site's own local data, not on a copy.

## Tests

```powershell
kiln test shop
```

This runs Pest or PHPUnit, but never on a database a site uses, because tests often empty theirs. When Kiln
can't tell which database the tests would use, it refuses and says what to set in `phpunit.xml`.
`kiln run shop pest` runs them without that check.
