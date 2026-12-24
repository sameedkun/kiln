# Workstreams for agents

How work on Kiln is split when several agents take part.

## Rules

1. **Read-only first.** Research and reviews change no files and say what they didn't check.
2. **A finding is a claim** until someone has read the code it names.
3. **One writer per file.** `kiln-cli/src/main.rs`, `allow.rs`, `windows-services.ps1`, `api.ts` and the
   documents' tables are touched by nearly every feature, so one agent at a time edits them.
4. **The contract first:** the command's words and its `--json`, then the app and MCP on top.
5. **Every branch from `main`,** merged through a pull request once CI and the Scenario pass.
6. **Shared design** changes through a decision record, not in passing.

## Which areas can go on side by side

| Stream | Its own files | Waits for |
|---|---|---|
| Moving in: the app's pages | `apps/desktop/src/app/Migrate*` | the `--json` of `kiln migrate` |
| Moving in: Herd's sites | `kiln-sites/src/herd.rs`, `kiln-coexist` | nothing |
| Parallel work: worktrees | `kiln-cli/src/git.rs`, `kiln-sites/src/resolve.rs` | nothing |
| Parallel work: MCP | `kiln-cli/src/mcp.rs` | worktrees |
| The app, finished | the rest of `apps/desktop/src` | nothing; not beside the Migrate pages in `ServicesPage.tsx` |

## Round 1, 2026-12-24

| Stream | Result |
|---|---|
| Where other tools keep databases and sites | [ADR 0097](../adr/0097-copying-databases.md), the DBngin reader |
| Features beside other tools | [FEATURE_MATRIX](FEATURE_MATRIX.md) |
| Architecture and reliability | I-115 to I-121, fixed; [KNOWN_LIMITATIONS](KNOWN_LIMITATIONS.md) |
| The app's design, and the name | [ROADMAP](ROADMAP.md) milestone 4, and the open decision on the name |
| Building, tests, review | one writer |
