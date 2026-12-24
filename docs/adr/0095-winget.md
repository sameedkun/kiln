# 0095. Kiln in winget, from the releases as they are

- **Status:** accepted
- **Date:** 2026-12-24
- **Task:** Phase 5; the user asked for winget after publishing 0.1.2 · Builds on
  [ADR 0093](0093-windows-release-and-installer.md)

## Context

`winget install` is how many Windows developers install tools, and `winget upgrade` keeps
them current. Packages live in Microsoft's public repository, `microsoft/winget-pkgs`: each
version is three small files naming the publisher's own download and its SHA-256, added by a
pull request. The author signs Microsoft's contributor agreement once.

## Decision

1. **The package is `sameedkun.Kiln`,** the GitHub account's name and the product's, chosen by
   the user. Changing it later means a new package.
2. **It installs the same setup as the releases page,** per user and without an administrator.
   Nothing is built for winget alone.
3. **The manifests are written by `scripts/winget.ps1 -Version x.y.z`** from a published
   release: it downloads the setup, hashes it, and refuses if the release's `.sha256` says
   otherwise. They aren't kept in this repository, where they'd be a second place to go stale.
4. **Upgrades pass `/UPDATE /R`:** the setup leaves shortcuts the user deleted alone, and opens
   Kiln again, which it had to close.
5. **`winget.yml` checks each release once it is published** (a draft's files can't be
   downloaded): `winget validate`, then an install with winget on a clean Windows runner, and
   the setup again with the upgrade's switches over an open Kiln.
6. **Sending a version to Microsoft is a step by hand,** from the owner's account and only on
   their word. Automating it needs a token that can write to their fork, which isn't worth
   keeping for a few releases a month.

## Consequences

- winget marks a setup from Microsoft's repository as trusted, so `winget install` doesn't show
  the unknown publisher warning the download does. (A PC with Smart App Control on still
  refuses it.)
- winget finds Kiln by its Apps & features entry (`Kiln`), so a Kiln installed or updated
  another way shows its real version there too.
- `winget uninstall` opens Kiln's own uninstaller, which asks what to remove (ADR 0093 §5).
- Microsoft scans submissions. An unsigned setup can take longer to get through, or be
  refused; the releases page stays the way to install Kiln either way.
- The README names winget once the package is accepted, not before.
