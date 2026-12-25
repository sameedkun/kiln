# 0106. A project's own files choose its PHP: `.php-version`, then `composer.json`

- **Status:** accepted
- **Date:** 2026-12-26
- **Task:** milestone 2 of the [roadmap](../internal/ROADMAP.md), moving in without fighting the tool ·
  Adds to [ADR 0016](0016-per-site-php-and-shims.md) and [0027](0027-project-config-kiln-toml.md) §3

## Context

Kiln took a site's PHP from `kiln isolate` or `kiln.toml`, else the default. Projects say it themselves
already: `require.php` in `composer.json` always, and `.php-version` where a team uses phpenv or
another tool. Kiln only had Doctor say afterwards that the default doesn't fit. The Node side has read
`.nvmrc` and `.node-version` from the start (ADR 0028).

## Decision

The first of these that names a version counts:

1. `kiln isolate` on this PC;
2. `php` in `kiln.toml`;
3. `.php-version`: a version such as `8.3` or `8.3.12`, also as `php-8.3.12`. Other words, such as
   `system`, are passed over. One that isn't installed is said, and the default used, as for the two above;
4. `composer.json`, **only when the default doesn't meet it**: then the newest installed PHP that does.
   When none does, the default stays and Doctor says so, as before;
5. the default.

It holds for the site, for `php` and `composer` in its folder, and for `kiln run` and `kiln test`.
`kiln which`, `kiln sites` and the site's page say which file it was (`asked_by` in `--json`;
`from_project` stays, for `kiln.toml`).

## Consequences

- A project that needs PHP 8.2 works beside a default of 8.5, if 8.2 is installed, with nothing set up.
- **A site may run another PHP after this update:** one whose `composer.json` doesn't allow the default,
  or that has a `.php-version`. In both cases it asked for it. `kiln isolate` decides otherwise.
- The default is kept wherever it is allowed, so installing a newer PHP doesn't move sites about.
- Kiln installs no PHP by itself.
