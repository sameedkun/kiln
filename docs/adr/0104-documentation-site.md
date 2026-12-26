# 0104. The documentation site

- **Status:** accepted
- **Date:** 2026-12-26
- **Task:** roadmap milestone 8 · Builds on [ADR 0003](0003-license-and-dependency-policy.md),
  [0051](0051-desktop-visual-design.md)

## Context

What a user needs to know was in a README of 2,700 words, three guides and 100 decision records. The
README said little about names, snapshots or `kiln.toml`, and its table of commands was kept by hand.
Kiln needs a place where each subject has a page, that can be searched, and that can't say what the
program doesn't do.

It must fit what Kiln promises: permissive licences, few dependencies, and no calls to other hosts.
The repository is worked on by several people and assistants at once, so a guide must be easy to add.

## Decision

1. **The guides stay in `docs/guides`, and the site reads them there.** `website/` holds only what
   makes the site. The guides are plain Markdown that reads well on GitHub too: links to other guides
   are `other.md`, pictures come from `docs/images`. The build turns those into the site's addresses, and
   a link to any other file of the repository into one on GitHub. It stops when a file isn't there.
   `CONTRIBUTING.md` is a page as well, from where it is.
2. **Eleventy 3 makes the pages, and Pagefind the search.** Both are MIT. Eleventy gives plain HTML and
   puts no script in the page. Pagefind makes an index when the site is built and searches it in the browser.
   The look and the scripts are Kiln's own: two templates, one stylesheet, one script of about 140 lines. Without scripts,
   the pages, links and sidebar still work.
3. **Kiln's look, from the app.** The colours are the app's `tokens.css` itself, and the fonts the two it
   bundles. The logo is the app's, until there is a new one.
4. **Nothing from another host.** Fonts, search and scripts are the site's own. A content security
   policy in each page makes the browser refuse anything else, `check.mjs` looks for it in the
   built files, and the page tests fail on any request to another host.
5. **The sidebar is one list, `website/nav.js`,** with a line for each guide. A guide without a line still
   gets a page, at the end, and the build says so: a forgotten line shouldn't fail someone's pull request.
6. **The command reference is written from `kiln --help`,** by `website/scripts/commands.mjs`, into
   `docs/guides/commands.md`. It is committed, so it can be read on GitHub and a change to it is seen in
   review. CI runs the script with `--check` on Windows, in the job that has built `kiln`, and
   fails when the page differs. It also reads every `kiln …` line in the README and the guides, and fails for a
   command or option that doesn't exist. It can't tell whether what is said about them is right.
   References to decision records in the help are left out: they are for people who change Kiln.
7. **Checked on every pull request that touches it** (`docs.yml`): the build, every link and heading it
   points at, `npm audit`, and each page in Chrome with axe, in light and dark, on a
   phone's width, by keyboard and without scripts. Other sites' addresses aren't asked: that would fail for
   reasons that aren't ours.
8. **It is put online by hand.** `publish-docs.yml` puts it on GitHub Pages, only when someone starts it. The
   address to build for comes from GitHub, so a domain of its own needs no change here. The owner turned Pages
   on on 2026-12-26: <https://sameedkun.github.io/kiln/>.

## Consequences

- One text for GitHub and the site. A guide says what `main` does, which can be ahead of the last
  release. There is one version of the site, not one for each release: Kiln is an alpha that updates itself.
- A pull request that changes a command's help also changes `commands.md`.
- `docs.yml` isn't among the checks `main` requires. Requiring it would leave a pull request that doesn't
  touch the documentation waiting for ever, unless it ran on all of them. So whoever changes the
  documentation looks at it before turning auto-merge on.
- 134 npm packages, for building and checking only. Three licences among them aren't on the list in
  `deny.toml`: `argparse` (Python-2.0) and `minipass` (BlueOak-1.0.0), both permissive, and
  `axe-core` (MPL-2.0), which the app's tests use too. None of the three is part of the site.
- The pictures are the app's screenshots, retaken with `npm run screenshots` in `apps/desktop`. Only the first
  one also has a light version.

## Alternatives considered

Measured on 2026-12-26: packages installed, their licences, and `npm audit`.

- **VitePress 1.6.4** (173 packages, all permissive). The most is there from the start: sidebar, search,
  dark mode. But its last release is of August 2025, and it needs a Vite with a critical advisory and no fix, which
  `npm audit --audit-level=high` refuses. **2.0** has no advisories and is worked on, but has been
  an alpha for more than a year. Either brings Vue to pages that are only text, and would look like many
  other sites unless most of its theme was replaced. The best choice if 2.0 were released, and the guides would move to it
  unchanged.
- **Astro's Starlight 0.43** (413 packages, 206 MB). Good, and well kept. Its picture library brings
  LGPL programs, against ADR 0003 §2's spirit, and it is much for 25 pages.
- **mdBook** (MPL-2.0) and **Zola** (EUPL-1.2): one program and no npm, but licences ADR 0003 doesn't
  allow.
- **The guides on GitHub only.** They read well there. There is no search over them, no order, and no
  front page.
- **Generating the command reference inside the build**, and not committing it. The site would then need a Rust build,
  and GitHub's readers would have no reference.
