# 0103. The desktop app's design, finished

- **Status:** accepted
- **Date:** 2026-12-26
- **Task:** roadmap milestone 4 · Amends [ADR 0057](0057-first-run-onboarding.md) §2 (the steps),
  [0058](0058-history-doctor-settings.md) §3 to §5 (History, Doctor, Settings), [0056](0056-services-page.md)
  (the Services page) and [0055](0055-sites-php-node-pages.md) (a site's page) · Builds on
  [ADR 0051](0051-desktop-visual-design.md)

## Context

A review on 2026-12-24 went through every page. The look held; the order and the words didn't. Pages had
grown by one section per feature, so what people open them for had moved down. The rules of ADR 0051 (no
number tiles, one sentence on Home, words that are true) were broken in places. Loading and errors had a
form per page, or none, and the keyboard stopped working in several places.

## Decision

1. **What a page is opened for comes first, and nothing is said twice.**
   - **A site** starts with how it runs: PHP, Node, HTTPS and its requests, a row each. Then services, dev
     processes, Git, other names, sharing, where it is.
   - **Figures are a line of words.** Seven large ones became "1,284 in the last 24 hours, 3 failed.
     Median 24 ms since Dec 25." The chart is on the Requests tab, and red is the part of an hour that
     failed, never the hour.
   - **Home** starts with one sentence: what needs the user, with the button for it, or that everything is
     running. It says so only when the web server and everything that is turned on do run. Below, up to six
     sites, the services' states and three changes, each leading to its page. Starting and stopping one service, and
     proxies and tools, are on the Services and Sites pages and in the tray; Home had them too.
   - **Services** is one list, each row saying what kind it is. Headings come with more than eight. The
     filter chips are gone: Ctrl+K finds a service by name or kind. Connecting to a server and moving databases
     in are under "Add a service", as the ways to add a site are on Sites.
   - **A service's** header has at most Open and Stop. An update is a notice; its settings file and the way
     back from an update are under Tools.
   - **PHP and Node** say only what isn't as it should be: no "Installed" on every row. An update is offered
     in its version's row and shows its progress there.
   - **Doctor** puts what needs a look first, whatever it is about.
2. **Settings has five tabs:** General, Sites, Data, AI assistants, About. Each is a page of its own
   (`settings:about`), so the sidebar's "Update" and Ctrl+K lead to the right one.
3. **The set-up has five steps:** web server and PHP, HTTPS and names, projects, terminal and sign-in, ready.
   - One button installs what is missing of the first two. They were two steps, and neither is any use alone.
   - Steps are shared, questions aren't: each change to Windows keeps its own preview (ADR 0057).
   - The window behind is `inert`. The window's own buttons stay within reach.
   - A failure stays on its step.
4. **One form for a read that isn't there yet** (`ReadState`): what is being read, shown after a third of a
   second; or what couldn't be read and why, with "Try again". What was read before stays. While kilnd isn't
   answering, only the window says so.
5. **The keyboard:**
   - Ctrl+1 to Ctrl+9 open the sidebar's pages, Ctrl+, Settings;
   - a new page starts at its heading;
   - Enter in a dialog's field presses its main button, by the browser's own form rule: `Dialog` is a form,
     and an ink `Button` its submit button;
   - a group of radios is one stop for Tab, and its arrow keys choose.
6. **Rows always show their actions.** Shown on hover only, they weren't known of.
7. **History has one voice.** The app words each kind of change ("Set DB_HOST in shop's .env") from the
   CLI's description, with the path under it. A kind it doesn't know keeps the CLI's words.
8. **The real pages are checked,** not only the gallery's: `e2e/pages.spec.ts` runs axe on each, in light and
   dark, through the dev harness, and nothing may run out of the smallest window. `&delay=`, `&fail=` and
   `&update` show the harness's pages waiting, failing and with updates.

## Refused, or left

- **Grey shapes in place of loading content.** Decoration: a word says as much, and most answers come before it shows.
- **Fainter row actions until hovered.** Dimmed text still has to be readable, and at full
  strength they are quiet enough.
- **"Everything's running" as a box like the notices.** Good news needs no box; the boxes stay for what needs the user.
- **A tray list with every site.** The popup has to fit beside the taskbar. It says how many are left out.
- **Changing History's words in the CLI.** That is Rust and its tests; the app words them itself.
- **An undo for an unlinked site.** The app promised one that didn't exist ([I-140](../issues.md#i-140)). It now says
  what is forgotten and how to bring the site back. Making it undoable means journalling Kiln's own records, which is
  a change to the CLI.
- **The gallery's screens** (`src/gallery/screens/`) were still the drawings of November 2026. *Later the same
  day* they were deleted: a second copy of each page can only fall behind. The gallery keeps the components,
  which are the app's own, and what was checked on its screens is now checked on the pages.
- **The Migrate page** kept its own words for looking and failing, as another piece of work was changing it.
  *Later the same day* it and the page for Herd's sites took `ReadState`. When kilnd can't say whether a copy
  is running, they say so now, and no longer begin as if none were.
- **The logo.** A new one comes later.

## Consequences

- A new page gets its loading and error states from `ReadState`, its Enter key from `Dialog`, and its
  accessibility check from a line in `e2e/pages.spec.ts`.
- A tenth page in the sidebar gets no key.
