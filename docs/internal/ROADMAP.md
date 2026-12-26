# Roadmap

Milestones and their order. The tasks behind each are in [plan.md](../plan.md); what is done is in
[progress.md](../progress.md). There are no dates.

**Since 0.1.8 (2026-12-26): no new features before 1.0.** What comes first is what breaks on real projects, each fix
with a test that would have caught it; then the gaps in the [test strategy](TEST_STRATEGY.md). The open boxes below that
are features wait.

| # | Milestone | State | Done when |
|---|---|---|---|
| 0 | **Discovery**: the code read, claims checked, a baseline, these documents | done 2026-12-24 | 605 Rust tests passed on `main` before any change |
| 1 | **Data safety**: what the review found that could lose data | done, [I-115 to I-121](../issues.md#i-115) | each has a test, or says why not |
| 2 | **Moving in** | done 2026-12-26: databases, also in containers, Redis, MongoDB and Herd's sites done, in the terminal and the app, also from a Herd whose sites have their own PHP | a DBngin or Herd user has their databases and sites in Kiln, checked, without a guide |
| 3 | **Parallel work**: worktrees and agents | done 2026-12-25 | two agents work on two branches with their own site and database, and neither can touch the main one |
| 4 | **The app, finished** | done 2026-12-26 ([ADR 0103](../adr/0103-the-app-finished.md)) | every finding of the design review is fixed or refused with a reason |
| 5 | **Seeing inside a request** | done 2026-12-26 for Laravel ([ADR 0105](../adr/0105-queries-per-request.md)) | a slow page names its slow query and where it came from |
| 6 | **Other languages** | done 2026-12-26 | a Go, Rust or Python app has a name, HTTPS, a log, and stays up |
| 7 | **Services as definitions** | done 2026-12-26 ([ADR 0110](../adr/0110-a-service-of-your-own.md)) | a service is added without a new Kiln |
| 8 | **Documentation site, logo, 1.0** | the site is [online](https://sameedkun.github.io/kiln/) since 2026-12-26; a logo and 1.0 are left | Kiln has held up on real projects, nothing that loses data is open, and it has its logo |

## 2. Moving in

- [x] Find other tools' database servers, DBngin's stopped ones too
- [x] Copy databases, check them, never replace one ([ADR 0097](../adr/0097-copying-databases.md))
- [x] The app's Migrate page: find, choose, preview, progress, result, sites
      ([ADR 0099](../adr/0099-moving-databases-in-the-app.md))
- [x] Herd's sites: parked folders, links, HTTPS, PHP versions, proxies
      ([ADR 0101](../adr/0101-moving-sites-from-herd.md))
- [x] A Herd whose sites have PHP versions of their own, tried for real
      ([ADR 0101](../adr/0101-moving-sites-from-herd.md))
- [x] Docker and Podman containers by name, not only by their port ([ADR 0108](../adr/0108-databases-in-containers.md))
- [x] Copies out of real MySQL, MariaDB and PostgreSQL containers, tried on CI
- [x] Between two of Kiln's own servers in the app, such as MySQL 8.4 to 9.7
- [x] Redis key by key, MongoDB with its own tools; a moved project's SQLite file
      ([ADR 0113](../adr/0113-redis-mongodb-and-sqlite.md))

## 3. Parallel work

- [x] A worktree leaves its project's other names alone ([I-122](../issues.md#i-122))
- [x] A worktree that works when it is made: `.env`, `APP_URL`, packages, HTTPS, PHP version ([ADR 0098](../adr/0098-worktrees-ready-to-use.md))
- [x] A database for each worktree: shared, empty or copied; on removal Kiln asks, and keeps it by default
- [x] MCP: worktrees, databases, snapshots, sites, tests ([ADR 0100](../adr/0100-what-assistants-may-do.md))
- [x] MCP: what an assistant may do, by kind of change, and a record of what it did
- [x] A worktree's checkout, copy and installs outside the change lock, so one agent doesn't hold up another
- [x] The same for `kiln new` and `kiln init` ([I-151](../issues.md#i-151))

## 4. The app, finished

- [x] "Go to…" (Ctrl+K) finds pages, sites and services, and starts, stops and opens them
- [x] A dialog whose command failed stays open, with what was typed
- [x] Loading, empty and error states the same on every page
- [x] Settings in tabs; onboarding in five steps; a site's page starts with how it runs
- [x] Home in one sentence; Services, PHP, History, Doctor and the tray say things once, and truly
- [x] The keyboard: Ctrl+1 to Ctrl+9, Enter in dialogs, arrows in groups, focus on a new page

## 6. Other languages

- [x] A project that serves itself is a site: run by Kiln, kept up, with a log and a page for when it
      isn't there ([ADR 0102](../adr/0102-sites-that-serve-themselves.md))
- [x] Go, Rust, Django, FastAPI, Flask, Next, Nuxt, Nest, Express and plain Node servers recognised; `[app]`
      in `kiln.toml` for the rest
- [x] Each of them run for real, from its own starter
- [x] Its command shown and agreed to before it first runs, and when it changes
- [x] Several apps in one repository: found and linked in one go
      ([ADR 0112](../adr/0112-several-apps-in-one-repository.md))
- [ ] Installing toolchains, if users ask for it: today the PC's own are used

## 7. Services as definitions

- [x] A file makes any Windows program a service: on the PC, or a download with its checksum
      ([ADR 0110](../adr/0110-a-service-of-your-own.md))
- [x] Defining, changing and forgetting one in the app
      ([ADR 0115](../adr/0115-defining-a-service-in-the-app.md)); a download is still written as a file
- [ ] Definitions people share, if somebody vouches for them

## 8. Documentation site, logo, 1.0

- [x] A documentation site from the guides, with a command reference that can't go stale
      ([ADR 0104](../adr/0104-documentation-site.md))
- [x] Online since 2026-12-26. It is published by hand after each release: the workflow "Publish the documentation"
- [ ] A copy of the state database before its format changes, and a way back to an older Kiln: approved, its design
      waits for the owner's yes ([ADR 0114](../adr/0114-a-copy-before-the-format-changes.md))
- [ ] A new logo

## Needs the owner's decision

| Decision | Why it can't wait for its milestone |
|---|---|
| The design of the copy of the state database ([ADR 0114](../adr/0114-a-copy-before-the-format-changes.md)) | It has to be in a release before the first one that changes the format |
