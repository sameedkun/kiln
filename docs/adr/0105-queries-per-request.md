# 0105. The queries of each request, recorded when asked, without changing the project

- **Status:** accepted
- **Date:** 2026-12-26
- **Task:** milestone 5 of the [roadmap](../internal/ROADMAP.md), seeing inside a request · Builds on
  [ADR 0014](0014-php-cgi-supervisor.md), [0016](0016-per-site-php-and-shims.md),
  [0061](0061-xdebug.md), [0065](0065-request-timing.md)

## Context

Kiln shows which requests are slow (ADR 0065), not why. In a Laravel app the reason is most often the
database: one query in a loop, or one that is slow. Telescope and Debugbar show that, as packages in
the project. Herd shows it with an extension of its own, loaded for every site.

What Kiln wants: nothing added to the project, nothing slowed that wasn't asked for, and nothing kept
that could be someone's data.

## Decision

1. **Off until the user turns it on, site by site:** the switch on the site's Queries tab, or
   `kiln record on <site>`. The setting `record.sites` has the names.
2. **Workers of its own.** A recorded site is served by the pool `<version>+record`, as many workers as
   the version's own and at least three, whose
   `php.ini` is PHP's own plus `auto_prepend_file`: a small PHP file of Kiln's that runs before the
   site's code. That is ADR 0061's way for Xdebug. Other sites keep their workers, and the project's
   files aren't touched. If that pool isn't there, the site gets the version's usual workers, never its
   files as text. The web server tells the recorder which site it is (`KILN_SITE`): the `Host` a visitor
   sends decides nothing.
3. **How it listens.** The file loads the project's Composer loader, which the site would load next,
   and puts a loader before it that waits for one class: `BootProviders`, which Laravel asks for when
   every provider is registered and none has started. Then it listens to Laravel's own events:
   queries, calls to other servers, the cache, queued jobs, logged exceptions.
   - It adds no output and catches its own failures. What a file of the project's throws while Composer
     loads it isn't one of those, and isn't caught.
   - It writes in a shutdown function that it registers after Laravel's own, which so sees a fatal error
     first and as it was.
   - It is written for PHP 7.4, the oldest Kiln installs.
   - A file the user's `php.ini` already prepends still runs, after it.
4. **What is kept,** one line of JSON per request in `%LOCALAPPDATA%\Kiln\record\requests`: the
   request, its route, status and time; each query's text, time, and the first line of the project's
   own code that led to it, or the Blade view.
   - **Never the values given to a query.** The text has `?` for them. Text the project writes
     into a query itself (`'…'`, and `"…"` on MySQL) is hidden too; a number isn't.
   - An address with the names in its query and not their values, and without parts that look like a key:
     20 letters and digits or more, as in a password reset's link.
   - Of another server's address, its host and the parts that are plainly words or versions, as many
     services have the key in the path. An exception's class, not its message.
   - 1,000 queries a request, 4 KB of text each; 8 MB a site, and one older file.
5. **`kiln queries <site> [request]`** (`queries.get`, and `kiln_queries` for assistants) puts the same
   queries from the same line together. Five or more are named as a loop, with the line; a query of
   100 ms or more is named as slow. Lists of any length count as the same query.
6. **It goes with the site.** When a site or a name of it is removed, it is no longer recorded, and what
   was recorded of it is deleted.
7. **Laravel on Windows,** for now. Other frameworks need their own way to listen.

## Consequences

- Checked on Laravel 8 with PHP 7.4, 11 with 8.2 and 8.5, and 13 with 8.5: twelve kinds of page answer
  the same with it as without, fatal errors and pages out of memory among them, and Laravel's log gets
  the same. A page with 23 queries took 2 ms more.
- Composer's loader is there earlier than without it. A site whose `index.php` uses what `require_once`
  gives back would break, and is refused. One whose Composer `files` ask whether `LARAVEL_START` is
  defined gets another answer: nothing known does.
- A site whose `.user.ini` sets `open_basedir` is refused; set in `php.ini`, the recorder's folder is added.
  Setting it in `.user.ini` while recording is on stops the site until it is off.
- What a page does before its providers are registered isn't seen, nor are commands and queue workers.
- A project with its Composer folder somewhere else than `vendor` isn't recorded; it works as before.
- A site with a `.user.ini` that prepends a file of its own isn't recorded either: that one wins.
- Turning it on or off changes workers as every other PHP change does, without downtime.

## Alternatives considered

- **A package in the project.** Rejected: it changes the project, for the whole team.
- **An extension of Kiln's own.** Rejected: one to build and sign for every PHP version, able to crash
  any site.
- **Reading the database server's log.** It has the queries, but not the request or the line of code,
  and it has the values.
- **The recorder in every worker, asleep until asked.** Rejected: it would run in every site's every
  request.
