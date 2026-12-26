# 0115. Defining a service of your own in the app

- **Status:** accepted
- **Date:** 2026-12-26
- **Task:** milestone 7 of the [roadmap](../internal/ROADMAP.md) · Adds to [ADR 0110](0110-a-service-of-your-own.md) ·
  Builds on [ADR 0053](0053-api-v2-and-json-output.md) §4, [0089](0089-editing-config-files.md) §5,
  [0102](0102-sites-that-serve-themselves.md) §3

## Context

`kiln service define nats.toml` makes a program of the user's own a service. It was only in the terminal, on
purpose: it is the one command that lets Kiln run a program nobody at Kiln has looked at. Most people who would
use it have the app open.

Bringing it into the app makes the page a way to a new program. The page is a web view. So far it names things Kiln
knows, and never hands over a program to run. The one file it names is a `.sql` dump to restore.

## Decision

1. **The page writes a text, and Kiln decides.** The form is turned into the file of ADR 0110 and staged with kilnd
   (`config.stage`, as for a `.env`). Then the ordinary command runs:
   `kiln service define --staged <token> --kind nats`.
   - It reads and checks the text as it does a file, shows what would run, and asks. The page's own checks only
     put a word beside the field.
   - Kiln writes the file, never the page. The staged text is deleted once it was kept. One that wasn't goes a day
     later, when something else is staged.
2. **A yes is to what was shown.** The question carries a digest of the service's name, the text, and what Kiln
   has now. Without it, or with another one, nothing is kept, and the app offers to look again.
3. **Through the API only staged text.** `service define` takes `--staged`, `--kind` and `--shown` there, and refuses
   anything else. A path would let the page read any file through the command's error messages.
4. **The question can't mislead,** in the terminal either ([I-156](../issues.md#i-156)):
   - the command is written as Windows takes it, a word with a space in quotes;
   - characters that can't be seen are written out, also in reasons, and a name with one is refused;
   - the app shows each value letter after letter, so Hebrew or Arabic ones in it don't turn a path round;
   - it says when a site already has the name the service's page would get;
   - the app says too that it runs as you, with all you may do;
   - every line is shown, also those that stay as they are, and dialogs keep their buttons in view.
5. **Files come only from the user's hand.** "Choose…" gives the page a program's path. "Have a file for it?" gives it the
   text of the one `.toml` file the user picked in Windows' dialog. The app has no command that reads a path the page
   names.
6. **Changing one** fills the form from `services.definition`.
   - What the form doesn't ask about, such as a download and its checksum, is kept as it was.
   - A file with a value the form can't hold isn't opened in it. One that can't be read can be written anew.
   - Saving writes the file anew, so its comments go: the form says so.
7. **Kept, it can be added.** The dialog for adding a service opens with it chosen. Defining runs nothing.
8. **A program in the network isn't looked for** before the yes: Windows would sign in to that computer, and the file may
   be a stranger's.

## What this does not stop

**A page that ran somebody else's script** could ask for the preview, take its digest and answer yes, without
the user seeing it. The digest is against mistakes and changes in between, not against that.

- Such a page has this power already: `kiln tinker` and `kiln run` run a project's code, and `kiln config save` changes a
  `php.ini`. Defining adds a way that needs no site.
- What stands against it is that the page loads nothing from elsewhere (the CSP of ADR 0054), and React writes text as
  text.
- **A dialog of Windows' own**, opened by the app's Rust side, would stop it. It wasn't chosen: it would guard one
  door of several, and show a long command worse than the page does. If one of these commands gets such a dialog,
  all of them should.

Any program of the user's can talk to kilnd too, and could as well write the file or start the program itself.

An AI assistant can't define a service through `kiln mcp`.

## Consequences

- The download variant is written as a file still. The form shows where it comes from, and changes the rest.
- The form's writer and Kiln's reader are kept in step by one file, `apps/desktop/src/app/definition.toml`: the page's
  tests write it, Kiln's read it.
- `kiln service definition <name>` shows what Kiln keeps, in the terminal too.
- Every preview in the app whose lines are all new, or all go, is a plain list now that says which, without
  "before (none)".

## Alternatives considered

- **The form's fields as arguments** of `define`. Rejected: they would be in kilnd's log and job list, passwords in
  `[variables]` too, and quoting is where such things go wrong.
- **A text field with the TOML in it,** as for `php.ini`. It is there by way of a file. The form asks for what most
  programs need and nobody has to know the format.
- **Reading a `.toml` by its path in kilnd.** See 3.
