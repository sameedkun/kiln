# 0096. Kiln updates itself, when asked, and only to what its own key signed

- **Status:** accepted
- **Date:** 2026-12-24
- **Task:** the user asked for in-app updates after publishing 0.1.2 · Replaces §4 of
  [ADR 0064](0064-updates.md) · Builds on [ADR 0093](0093-windows-release-and-installer.md)

## Context

ADR 0064 left installing a new Kiln to the user "until Kiln has signed installers". A code
signing certificate costs money every year and may never come. What an updater needs is
narrower: proof that a download is the one Kiln's author released. A key pair of Kiln's own
gives that for free. (It does nothing for SmartScreen on a first install.)

An updater is also the one feature that can put a program on every user's PC, so what it
trusts matters more than what it looks like.

## Decision

1. **Nothing happens without the user.** Looking for a new version stays off by default; with
   it on, the app asks GitHub when it starts and twice a day. "Check now" asks once. Installing
   is always a click on Update and then on its dialog, or `kiln updates install`.
2. **The signature decides.** Each release's setup has a `.sig` beside it, made on CI by
   Tauri's signer (minisign: Ed25519). Kiln checks it with the public key built into it. The
   signed part includes the file's name and version, so an older setup can't be passed off as
   a newer one.
3. **No update manifest.** From GitHub, Kiln takes one thing: the newest release's version, read
   from where `releases/latest` leads. (ADR 0064 asked GitHub's API, which allows 60 questions an
   hour for everyone behind one internet address and refused at the first real try.) It must be three plain numbers and newer than this one. Kiln builds the addresses itself,
   under its own releases, over HTTPS. The `.sha256` file only finds a broken download early.
   Tauri's updater plugin was the alternative: it needs a manifest with addresses in it, brings
   a second HTTP stack into the app, and would leave the command line without updates.
4. **The setup does the work,** as for an upgrade by hand (ADR 0093 §4). `kiln` starts it apart
   from itself and from `kilnd`, since it stops both, with `/P /UPDATE /R`: its progress shows,
   it asks nothing, it leaves shortcuts alone and opens Kiln again. It isn't silent, because a
   silent failure would look like Kiln vanishing. If it can't stop Kiln, it changes nothing and
   opens the app again.
5. **Programs in use are renamed, not overwritten.** An editor may be running `kiln mcp`, which
   Kiln doesn't stop, and Windows refuses to write over a running program. The old file
   becomes `*.old`, that process carries on from it, and the next setup or uninstall deletes it.
6. **The shims are brought up to date too.** `php`, `node` and the others in a terminal are
   copies of `kiln-shim.exe` that nothing renewed until now. The setup runs
   `kiln shims refresh`, which replaces those that exist and touches nothing else.
7. **Only an installed Kiln updates itself.** A build run from `target` has no uninstaller
   beside it, and is told so.
8. **The key.** The private half is in the user's keeping, and in the repository's Actions
   secrets, given only to the signing step of a tag's build. A tag without it fails. Pull
   requests and nightly runs make a key of their own and build a Kiln that trusts that one
   (`KILN_UPDATE_KEY`, read when compiling only); `release.ps1` refuses it for a tag.

## Checked on CI

`installer.yml` signs the setup it built as version 99.0.0 with that run's key, and the
installed Kiln updates to it with its app open and `kiln mcp` running: the app and services come
back, every program is the setup's, and the shim is new. A changed setup, one signed with another
key, and one signed as another version are refused while Kiln keeps running. On a tag, Kiln
checks the released setup's real signature. Unit tests cover the download against a local server.

## Consequences

- 0.1.2 and older have no updater: 0.1.3 is installed by hand, once.
- **If the key is lost,** installed copies refuse every later version, and people have to
  download by hand once. If it leaks, whoever has it still needs to publish a release on this
  repository; the answer is a new key in a new version at once.
- A Kiln installed with winget may update itself. winget reads the version from Apps & features,
  so it doesn't offer the same version again.
