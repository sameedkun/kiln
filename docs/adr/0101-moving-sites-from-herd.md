# 0101. Herd's sites into Kiln: read from its own files, shown first, taken back as one

- **Status:** accepted
- **Date:** 2026-12-26
- **Task:** milestone 2 of the [roadmap](../internal/ROADMAP.md) · Builds on
  [ADR 0015](0015-parked-folders-and-drivers.md), [0016](0016-per-site-php-and-shims.md),
  [0032](0032-proxy-sites.md), [0083](0083-extra-site-names.md),
  [0099](0099-moving-databases-in-the-app.md) · Changes an alternative of
  [0019](0019-coexistence.md)

## Context

Someone who leaves Laravel Herd has parked folders, links, HTTPS, PHP versions and proxies there. In
Kiln each is one command, so forty sites are an evening of typing, and `kiln import herd` reads only
one project's `herd.yml`.

ADR 0019 refused to read Herd's configuration for its site list: the hosts file was the stable
interface. That still holds for telling whose a name is. But the hosts file has names only, not the
folder behind one, its PHP version or where a proxy goes.

## Decision

1. **Herd's own files are read, and nothing else of it** (`kiln_coexist::herd`), under
   `%USERPROFILE%\.config\herd\config`:

   | File | What it gives |
   |---|---|
   | `valet\config.json` | the TLD, and the parked folders in order |
   | `valet\Sites` | a symlink or a junction for each link |
   | `valet\Nginx\<site>.<tld>.conf` | HTTPS (a `listen` on 443), a proxy (`proxy_pass` and no PHP), a PHP version of its own |
   | `config.json` | `activeVersion`, the PHP of every other site |

   - Herd documents where these are, and not how they are written. What isn't as Kiln knows it is said,
     never guessed at. Without `valet\config.json` nothing is known, and that is an error.
   - `herd` isn't run: its commands answer only while its app runs, and starting it changes the PC.
   - Its program's code wasn't read for the format. Certificates and keys are never opened.
   - **A site's own PHP version** is `fastcgi_pass $herd_sock_82`, seen in a public report about Herd for
     Windows, or a first line `# ISOLATED_PHP_VERSION=8.2`, as Valet writes. Neither was seen on a PC with
     such a site yet. Anything else there makes the version *unknown*, and the plan says so.
2. **`kiln migrate sites`** shows a plan, asks, and carries it out with what `park`, `link`,
   `domain add`, `isolate` and `proxy` do. The web server reloads once, at the end.
   - **A project is one site.** Herd's other links to its folder become extra names of it (ADR 0083),
     as Herd's own "Add Alias" means them. A name gets a site of its own only when its PHP version
     differs, or when it has HTTPS and the project hasn't.
   - **Nothing of Kiln's is replaced.** `kiln link` and `kiln proxy` change what is there without asking,
     so the plan blocks a name that Kiln uses otherwise. A PHP version set in Kiln, in `kiln.toml` or in
     `.php-version` stays.
     A name that is another name of its project in Kiln stays that.
   - **What turns into something else is said.** Before it is shown, the plan is carried out on a copy of
     Kiln's state, and every name Kiln answers is compared: what it opens, whether it has HTTPS, its
     PHP version. So a parked folder that takes a name the user had given another site, or a link that
     wins over a folder parked in both as it does in Herd, is a line in the plan.
   - **What Kiln lacks comes later.** Without its certificates, sites come over on plain HTTP; without
     a PHP version, on the default. Running it again brings only that. `--install-php` installs the
     versions first. If the user never chose a default PHP, the one in use is set as the default then:
     it would otherwise be the newest, and every other site would move to it.
   - One that fails doesn't stop the others. A second run asks nothing.
   - Named folders, sites or proxies bring over only those.
3. **No project is changed.** `kiln secure` also moves `APP_URL` to Kiln's address. Beside Herd that has
   Kiln's port, and would break the site in Herd. So the import doesn't use that part.
4. **`--undo` takes all of it back.** These changes are Kiln's own state and aren't journaled (ADR 0015
   §10), and undoing forty by hand is no way back. The import keeps a list of what it made, in a
   setting, each entry written before the change it is about, so an import that was cut off can be taken
   back or run again. `--undo` removes what is still as it was made. A link that leads to another folder
   now, or that the user gave HTTPS or a name since, is the user's own and stays. A list Kiln can't read
   is neither guessed at nor written over. PHP versions stay installed,
   and so does the default set for them: without it every other site would move to the newest.
5. **The app:** a page of its own beside the databases', reached from the Sites menu, onboarding when Herd
   is there, Settings and Ctrl+K. Its first screen is the plan with a tick for each thing, so there is no
   separate preview. Before it starts, it asks for the plan of just what is ticked, and stops when that says
   something the page didn't: a choice can turn out differently from the whole. The plan is the read method `migrate.sites` (`--plan`). The import is one job, found
   again as in ADR 0099 §3.

## Consequences

- Both tools serve the same projects side by side, on different ports, until the user quits Herd.
- A change in how Herd writes these files shows up as something left out or unknown, not as a wrong
  site. The reader is one file.
- Not brought over: Herd's changes to a site's nginx file, its services, and its Node versions. Herd
  answers `anything.shop.test` for `shop.test`; Kiln answers the names it has.
- A name that had plain HTTP in Herd has HTTPS in Kiln when its project has it. The plan says so.

## Alternatives considered

- **A link for every name.** The project would be several rows in the app, and several sites for
  `php` in the terminal to choose from.
- **Asking `herd`.** Exact, but it needs Herd's app running, and its output is made for people.
- **The hosts file alone.** It has no folders, versions or targets.
- **Changing Kiln's default PHP to Herd's.** It would change every site already in Kiln. The plan names
  the command instead.
- **Journaling the import.** Undo in History works on changes to the PC and to projects; this would have
  been the first of Kiln's own state, and park and link aren't in it.

## Tried 2026-12-26: a site with its own PHP

Herd 2.4, before and after its update to 2.4.1, begins the site's file with `# ISOLATED_PHP_VERSION=8.3`, as §2 expects from
Valet. A throwaway site with HTTPS on 8.3 was brought into a Kiln without that version (it ran on Kiln's default, as the
plan said), then with `--install-php` (8.3, pinned, over HTTPS), again (nothing left to do), and taken back out; and
once more through the app's page. Herd's files stayed as they were.
