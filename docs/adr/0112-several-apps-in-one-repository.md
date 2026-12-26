# 0112. Several apps in one repository

- **Status:** accepted
- **Date:** 2026-12-26
- **Task:** roadmap milestone 6, other languages · Builds on [ADR 0102](0102-sites-that-serve-themselves.md),
  [0027](0027-project-config-kiln-toml.md), [0080](0080-setting-up-a-cloned-project.md)

## Context

A repository often holds more than one app: a Laravel API in `apps/api` and a Next app in `apps/web`, a
workspace of npm's, pnpm's or Cargo's. In Kiln a site is a folder with a name, so each app can be linked by
itself. In practice:

- Linking the repository's root gave a site of its files, and no word about the apps in it. Their source was
  at its address, and so was `apps/api/.env` with its passwords.
- Each app needed a command and a name of its own, and the obvious names (`api`, `web`) clash with the next
  repository's.
- An app in a workspace couldn't start at all. Its packages and its lock file are in the root, and Kiln
  looked in the app's folder: "its packages aren't installed", or npm where the repository uses pnpm.

## Decision

1. **A site stays a folder with a name.** Nothing new is stored, and no site consists of several others. What is
   new is less typing: one command that finds a repository's apps and links each of them.
2. **`kiln link --apps`** in the repository shows what it found and asks. Each app becomes an ordinary link:
   it is unlinked, isolated to a PHP version, secured and started like any other. `kiln link --apps apps/api
   apps/web` takes only those.

   ```text
   2 apps in D:\Code\shop:
     api.shop.test    laravel    apps\api
     web.shop.test    next       apps\web
   Link them? [y/N]
   ```

   Run again, it adds what is new and leaves the rest as it is. A name that leads to another folder is never
   taken over: it is said, and left.
3. **Names are `<folder>.<repository>.test`.** The root itself, when it is an app too (Laravel with a
   `frontend` folder), is `<repository>.test`. An app's own `[site] name` in its `kiln.toml` comes first.
   Names under one parent can share cookies, which a Laravel API and its front end need to share a login
   (Sanctum). `api.test` and `web.test` can't: browsers treat `test` as they do `com`.
4. **One `kiln.toml` for each app, in its folder,** as today. None is needed in the root. Each app has its own PHP,
   services and command, and the file moves with the app.
5. **Where it looks:** the members of a workspace (`workspaces` in `package.json`, `pnpm-workspace.yaml`,
   `[workspace]` in `Cargo.toml`, `use` in `go.work`), the folders in the root, and those in `apps` and `services`.
   Only a folder and all folders in one (`apps/*`) are followed; another pattern is named, not guessed at.
   What counts is what ADR 0102 recognises, a PHP framework, or a `kiln.toml` with a command. A library isn't an
   app. A Cargo workspace's tools are listed with its servers, as nothing sure tells them apart: `--apps
   crates/web` takes the one.
6. **What it leaves out, it says:** a Vite or Astro front end has a page that Kiln serves as a file, and a
   development server beside it. It is named with the lines that make that server the app.
7. **An app knows its workspace.** The lock file and `node_modules` of the workspace's root count for its
   members, unless a member has a lock file of its own, and so does a uv workspace's `uv.lock`. A member is one the
   workspace's own patterns name. What the user agreed to under an earlier Kiln, npm in a pnpm workspace, still
   runs as agreed; the next `kiln app start` shows the new command and asks.
8. **`kiln link` in a root that is no app is refused,** with what is in it and the command for that.
   `--files` serves its files all the same. One that was linked before stays, so do its worktrees and what comes
   from Herd, and a root with an `index.html` is a site of files as ever. In a root that is an
   app, the others are mentioned. **`kiln init`** in a root without one does what `kiln link --apps` does, and names
   the next command for each app. It doesn't run several projects' Composer, npm and migrations under one yes.
9. **Starting stays one question for each app** (ADR 0102 §3): linking a repository runs nothing.
10. **Kiln's web server never serves `.env`, `.env.*` or `.git`** as files, in any site, however the address
    spells them.

## Consequences

- An app added to the repository later needs `kiln link --apps` again.
- Two apps of one name in different folders (`apps/web`, `services/web`): the second is `services-web`.
- A site whose own folder lies in one named `.git` or `.env.something` gets none of its files served: Caddy looks
  at the whole path.
- A PHP project with its `.env` in the folder it is served from was at risk too. If a site relied on serving
  such a file, it no longer does.
- Wildcards aren't touched: `api.shop.test` is a name of its own, in the hosts file as the others.

## Alternatives considered

- **`[apps]` in the root's `kiln.toml`**, a table of names and folders. Rejected for now: the folders already
  say it, and a second place could disagree with them. If a team needs a name that differs from the folder,
  `[site] name` has it.
- **One site with several apps on paths** (`shop.test/api`). Rejected: that is a reverse proxy to configure, each
  app would have to know its prefix, and production rarely looks like it.
- **`kiln park apps`.** It works today, gives `api.test` and `web.test`, and takes every folder.
- **Linking them all without a question when the root is linked.** Rejected: a name on the PC is the
  user's to give.
