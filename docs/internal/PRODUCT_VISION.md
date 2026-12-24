# Product vision

**Kiln is the local development environment a Windows developer installs once and then forgets.** It
finds the projects and databases they already have, runs them, and can always be undone.

## Who it is for, in order

1. **Laravel and PHP developers on Windows** who use Herd, DBngin, Laragon or XAMPP today.
2. **Their teams,** who want the same project to come up the same way on each PC.
3. **Developers with AI agents** who work on several branches at once, each needing its own site and
   database.
4. **Developers whose projects are also Node, Go, Rust or Python.** Kiln runs those apps; it doesn't
   replace `cargo`, `go` or `uv`.

## Why switch

| Promise | What it rests on |
|---|---|
| Nothing is lost by trying it | Other tools are never changed; every change to the PC can be undone; databases are copied, checked, and the originals left alone |
| It runs on Windows itself | No WSL, no Docker, no administrator account |
| It doesn't lose your work | Snapshots before risky steps; nothing replaced without asking |
| It is open, and asks for nothing | Apache-2.0, no account, no telemetry |

## What it won't be

- **A container platform.** A container may be a source to copy from, or one day an optional way to run
  a service. It is never needed.
- **An orchestration language.** `kiln.toml` says what a project needs, not how to run a cluster.
- **A copy of another tool.** Others show what developers need; the answers are Kiln's own.
- **A wrapper for every language command.** `cargo test` in a terminal is already good. Kiln adds what
  a terminal lacks: a name, HTTPS, a process that stays up, its log.

## How choices are made

1. Data safety before features. A bug that can lose data goes before anything else.
2. Finish one way through before starting the next: scan, copy, check, switch, go back.
3. What Kiln says must be true. "Copied" isn't "verified".
4. Fewer things, each complete.

The principles that never bend are in [plan.md](../plan.md#principles-non-negotiable).
