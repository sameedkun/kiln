# 0102. Sites that serve themselves: Go, Rust, Python and Node apps

- **Status:** accepted
- **Date:** 2026-12-26
- **Task:** roadmap milestone 6, other languages · Builds on [ADR 0032](0032-proxy-sites.md),
  [0060](0060-dev-processes.md), [0027](0027-project-config-kiln-toml.md),
  [0092](0092-process-logs-and-folders.md), [0080](0080-setting-up-a-cloned-project.md)

## Context

Kiln serves PHP projects and folders of files. A Go, Rust, Python or Node app serves itself: it is a
program that listens on a port. It could have a name through `kiln proxy <name> <port>`, for a server
started by hand in a terminal that stays open, on a port that has to be remembered. When it isn't
running, the page is a bare `502`. When its folder is parked, Kiln served its files, source included.

Kiln already keeps a project's own processes running (ADR 0060), and forwards names to ports (ADR
0032). What is missing is the site that joins the two, and an answer to a new question: these commands
come from the project, and running one runs whatever the project says.

## Decision

1. **An app site is a linked or parked project that serves itself.** Its app is one more process in the
   project, an instance of the kind `app` (`app-shop`), with its log beside the others. No table is new: what the user agreed to is a setting, `apps.agreed`.
2. **What it runs** is `[app]` in `kiln.toml`, or else what the project plainly is:

   ```toml
   [app]
   command = "go run ./cmd/web"   # one program and its arguments; {port} stands for the port
   port = 8080                    # only for an app that always listens there
   env = { LOG = "debug" }
   ```

   | Project | Recognised by | Runs |
   |---|---|---|
   | Go | `go.mod`, and `package main` at the root or once in `cmd` | `go run .`, `go run ./cmd/web` |
   | Rust | `Cargo.toml` with one program, or `default-run` | `cargo run` |
   | Django | `manage.py` | `python manage.py runserver 127.0.0.1:{port}` |
   | FastAPI, Flask | their name in `requirements.txt`, `pyproject.toml` or `Pipfile`, or their app in the code, as their tutorials leave it: one `app = FastAPI()` in the usual files, or a package with Flask's `create_app` | `python -m uvicorn …`, `python -m flask … run`, both with `--reload` |
   | Next, Nuxt, Nest, Express | `package.json` | the `dev` or `start` script (Nest: `start:dev`), with the package manager of the lock file |
   | Another Node server | a `dev` or `start` script that runs a server's file with Node (`node server.js`, `tsx watch src/index.ts`; not `node build.js`), and no other app beside it | that script |

   - **What can't be told is said**, with the line to write: several programs, two kinds at once, an app
     that isn't where it usually is. A `kiln.toml` that can't be read is never guessed around.
   - **PHP comes first**, and a folder with an `index.html` at its root is still served as files.
     `[app]` with a command beats both, so a Laravel project can run Octane.
   - **No shell reads the command.** `&&`, `|` and `>` are refused, not passed on.
   - Python is the project's `.venv` or `venv`, else `uv run` for a project of uv's, else the PC's.
3. **It runs only as the user agreed to it.**
   - Linking or parking a folder runs nothing. `kiln app start <site>` shows the command, the text of
     the `package.json` scripts behind it and the extra environment, and asks.
   - The scripts are those the command reaches, also from a command in `kiln.toml` and through one
     another. What a script's own files do, or a script in another folder
     that it calls, isn't followed; a command in `kiln.toml` with a package manager's option Kiln
     doesn't know is refused, as it may lead to another folder's.
   - What was agreed is kept: command, environment, scripts, and the program found for it. **Only what
     was kept is ever handed to the supervisor**, whoever asks: `kiln service start`, `kiln services
     up`, kilnd after a sign-in, an assistant.
   - Each start compares it with what the project says now. Another command, script or environment
     isn't started before it was shown. One that already runs goes on as it is.
   - An agreement for another folder, or that can't be read, is none. A folder is known by the file
     system's number for it, not by its path: another repository put in its place is another one.
   - **A yes is to what was shown.** A preview's question carries a digest of it; `--confirmed` without
     that digest, or with another, runs nothing. The app's Start button uses `service start` for a
     command already agreed to, which can't run anything else.
   - The Doctor doesn't run a program of the project's own to ask its version before that.
4. **Its port** comes from Kiln: a free one from 7300, nobody's usual port, in `PORT`, and as an argument
   where the framework needs it. `HOST` is `127.0.0.1`. An app that always uses its own port says so in
   `kiln.toml`. `kiln app start` waits until it answers, and says what is wrong if it doesn't: it ends
   soon after each start (with the end of its log), or it listens on another port.
5. **Apps have a supervisor to themselves**, in `processes\supervisor`, as PHP's workers have one apart
   from the services. A first `cargo run` takes minutes and a broken app never starts, while the services
   supervisor is handed one list whose every port has to answer. Apart, no app can stop, delay or block a
   database, and no database whose port another program took can keep an app from starting or stopping.
   kilnd watches both, and `kiln shutdown` ends both. `kiln app start` waits for its app by itself, without
   the change lock.
6. **Crash loops are told by time, not by exit code.** A build that fails ends after seconds, and a
   program that isn't a server ends well. For an app every end within a minute counts as a failure; the
   pause before the next try grows from 1 to 15 seconds. Up for a minute, it is back at once.
7. **Whose port it is, is told by who started whom.** `go run` serves from a program in the temp folder,
   npm from a Node of its own: their paths say nothing. An app runs when the process holding its port
   descends from the one the supervisor started. Windows gives the number of a parent that has ended to
   the next process, so each parent has to be older than its child (I-160).
   **Reloaders** restart their worker as they do in a terminal. Uvicorn does it with Ctrl+C, which Kiln's
   background programs ignore, and which Windows holds back until somebody uses the console. So the apps'
   supervisor heeds Ctrl+C before it starts one, and a small companion process touches the app's hidden
   console four times a second and ends with it (I-161).
8. **The web server** forwards the site's name to it, as for a proxy (ADR 0032 §3).
   - **Not running,** or not started because its command changed: Kiln's page says so and how to start it,
     with status 503. Nothing is forwarded, as another program may have the port by now. For the same
     reason an app isn't started on a port somebody has.
   - **Running and not answering:** Kiln's page says that it is starting or failed, and looks again
     every two seconds, so the app's own page follows by itself. The app's own errors are its answers,
     and pass.
   - **Its files are never served.** That holds for a project whose app was agreed to, and for a
     `kiln.toml` or `package.json` that speaks of one, also when a half-done merge left it unreadable.
9. **It goes with its site.** Unlinking the site, unparking its folder or linking the name to another
   folder stops the app and forgets it. Stopping it ends all that it started. A worktree of the project
   is another folder: nothing runs there before it was agreed to, and one whose app runs isn't removed.
10. **Kiln installs no compilers.** The PC's own toolchain is used as it is: rustup heeds
    `rust-toolchain.toml`, Go the `toolchain` line of `go.mod`, uv `.python-version`. When one is missing,
    Kiln names it and says where it comes from. `kiln doctor <site>` shows which one is used, and warns
    where nothing would fetch the version the project asks for.

## Why no compilers

- Go and Rust developers have them, and each has a tool that picks versions per project. A second one
  beside it would disagree with it: PHP and Node had no such tool on Windows that a team could rely on.
- Rust on Windows also needs Microsoft's build tools, which Kiln can't install without administrator
  rights and a licence question.
- What was missing was the name, HTTPS, the log and staying up. That doesn't need them.

A description of a toolchain that Node, too, would move onto (the seam in ENGINEERING_DECISIONS)
waits until Kiln installs a second one.

## Consequences

- **An app that listens on every address still does.** Go's `":"+port` and Express' `listen(port)` are the
  project's code. Kiln can't change it: it asks with `HOST`, passes the option where a framework has one,
  and says so after a start and in the Doctor.
- **The code behind the command isn't agreed to again.** `go run .` runs what the files say today, as in
  a terminal. An app the supervisor starts again after a crash runs its npm script as it is then.
- **A port taken from an app that is meant to run.** While an app is being built, or waits to be tried
  again after a crash (up to 15 seconds), its port is free. A program that takes it then is shown under
  the site's name, until the app is started again and gets another port.
- **An older Kiln** doesn't know the kind `app`, and manages no service while one is there. Before going
  back to one, `kiln service remove` the apps.
- **Flask runs without its debugger.** The debugger runs what a visitor types, and refuses strangers by
  their address. Behind Kiln every visitor comes from this PC, those of a shared site too.
- **Django over HTTPS** needs `CSRF_TRUSTED_ORIGINS`, and Next `allowedDevOrigins`, as behind any proxy.
  The [guide](../guides/other-languages.md) says where.
- **A framework's watcher decides about its own server.** Nest's stays up when the server dies, and waits
  for an edit: to Kiln the app is up and doesn't answer, and its page says so. `kiln app restart` starts
  it again.
- On Linux an app's processes are ended as a group. If the supervisor itself is killed there, a program
  that `go run` started may stay; on Windows a job object ends it.

## Alternatives considered

- **Uvicorn without `--reload`, or a pseudo console for every app.** Rejected: an edit that doesn't show is
  the first thing a developer would meet, and a pseudo console fills the log with a screen's drawing.
- **Rewriting `Origin` as `Host` is**, so Next and Django take the site's name without being told.
  Rejected: Next's server actions compare it with `X-Forwarded-Host`, and an app may compare it with its
  own configured address. Both would refuse what works today.

- **A command in the site's record**, set by `kiln app set`. Rejected: it isn't shared with the team, and
  the state database's format would change.
- **`kiln site start`**, as `kiln app enable` already means Kiln's own desktop app. Rejected for now:
  both are "app" in their users' words, `enable` and `disable` take no site, and `start` needs one.
- **Asking once per project** and not again when the command changes. Rejected: a pulled commit could then
  run anything at the next sign-in.
- **The services supervisor for apps too.** Built first, and given up after three reviews: whatever let an
  app pass a database in trouble put the next change to a database at risk. Two lists need no such rules.
- **Refusing apps that listen beyond this PC.** Rejected: most tutorials' first server does.
- **Forwarding to a stopped app's port anyway**, which needs no reload. Rejected: another program's pages
  would show under the project's name.
