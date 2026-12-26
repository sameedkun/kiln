# Go, Rust, Python and Node apps

A project that serves itself gets what your PHP sites have: a name like `https://shop.test`, a log you can
read, and Kiln to keep it running.

You need the language's own tools on your PC: [Go](https://go.dev/dl), [Rust](https://rustup.rs),
[Python](https://www.python.org/downloads) or [uv](https://docs.astral.sh/uv). Kiln doesn't install them.
Node can be Kiln's own (`kiln node install lts`) or the one you have.

## Start one

```powershell
cd D:\Code\shop
kiln link --secure
kiln app start shop
```

`kiln link` says what it found. `kiln app start` shows the command, and asks once:

```text
Run shop.test in D:\Code\shop:
  Command: go run .
  Program: C:\Program Files\Go\bin\go.exe
It runs the project's own code, now and at each sign-in, until you stop it. Run it? [y/N]
```

Then it waits until the app answers, and prints its address. A first build can take minutes; meanwhile
the page says that it is starting, and opens by itself.

**In the app:** open the site. The first row of **How it runs** has the command, **Start…**, and its log.

A project in a parked folder is a site already: leave out `kiln link`. Nothing runs until you start it.

## What Kiln runs

| Project | Command |
|---|---|
| Go, with `package main` at the root or once in `cmd` | `go run .` |
| Rust, with one program | `cargo run` |
| Django | `python manage.py runserver` |
| FastAPI | `python -m uvicorn main:app --reload` |
| Flask | `python -m flask --app app:app run --reload`, or `--app flaskr` for a package with `create_app` |
| Next, Nuxt, Nest, Express | its `dev` or `start` script |
| Another Node server | its `dev` or `start` script, when that runs a server's file: `node server.js` |

Python is the project's `.venv` when it has one, or `uv run` in a project with a `uv.lock`.

## Several apps in one repository

```powershell
cd D:\Code\market
kiln link --apps --secure
```

```text
2 apps in D:\Code\market:
  api.market.test    laravel    apps/api
  web.market.test    next       apps/web
Link them? [y/N]
```

Each is a site of its own from then on: `kiln init apps/api` sets the Laravel project up, `kiln app start
web.market` starts the Next app. In the app: **Add a site**, **Link a repository's apps…**.

- **Kiln looks** in the root's folders, in `apps` and `services`, and at the members of npm, pnpm, Cargo and Go
  workspaces. `kiln link --apps apps/web` takes only that one.
- **Each app keeps a `kiln.toml` of its own,** with its PHP, its services and its command. `[site] name` in it
  gives it another name.
- **They can share a login.** A cookie for `.market.test` reaches both. For Laravel's Sanctum, set
  `SESSION_DOMAIN=.market.test` and `SANCTUM_STATEFUL_DOMAINS=web.market.test` in the API's `.env`.
- **A Vite front end** (React, Vue, Svelte) has a page Kiln would serve as a file. To run its development server,
  with changes shown as you save, write in its `kiln.toml`:

  ```toml
  [app]
  command = "npm run dev -- --host 127.0.0.1 --port {port}"
  ```

  Leave out the `--` in the middle with pnpm.

## Your own command

Write it in the project's `kiln.toml`. It comes before anything Kiln finds, in any project:

```toml
[app]
command = "air"
env = { LOG_LEVEL = "debug" }
```

- **It is one program with its arguments**, not a shell line: `&&` and `>` don't work. Put those in a
  script and run that.
- **`{port}`** stands for the port, for a program that takes it as an argument:
  `command = "uvicorn web.main:api --port {port}"`.
- **When the command changes**, Kiln shows it again before it runs it. That also holds for a change a
  colleague made, and for the script behind `npm run dev`.

## The port

Kiln picks a free port and gives it to your app in `PORT`. Read it there:

```go
http.ListenAndServe("127.0.0.1:"+os.Getenv("PORT"), nil)
```

```js
app.listen(process.env.PORT, "127.0.0.1");
```

`127.0.0.1` keeps the app on your PC. Without it, most servers also listen for the rest of your network,
and Kiln says so.

An app that always uses the same port can say that instead:

```toml
[app]
port = 8080
```

## Every day

| Command | What it does |
|---|---|
| `kiln app start shop` | Run it and keep it running, also after you sign in again |
| `kiln app stop shop` | Stop it. Its page then says how to start it |
| `kiln app restart shop` | For code it doesn't pick up by itself: Go and Rust need this after a change, unless a tool such as `air` watches |
| `kiln app logs shop` | What it printed last |
| `kiln doctor shop` | Its command, the toolchain it uses, its port and its answer |

## When something is wrong

**"It ends soon after it starts."** The message has the end of its log. Fix that, and it comes up by
itself within seconds.

**"It listens on port 8080, not on the one Kiln gave it."** Have it read `PORT`, or write `port = 8080`
under `[app]`.

**"Kiln can't tell how to run it."** There are several programs, or the app isn't where such a project
usually has it. The message has the lines to write in `kiln.toml`.

**"Go isn't on this PC", and you just installed it.** Programs already running don't see it yet. Close Kiln
from its tray icon and open it again.

**Django refuses a form with "CSRF verification failed"** over HTTPS. Tell it the address:

```python
CSRF_TRUSTED_ORIGINS = ["https://shop.test"]
```

**Next shows its pages and doesn't reload them** when you edit. It takes that connection only from names
it knows, and `kiln doctor shop` says so. Allow the name in `next.config.ts`:

```ts
allowedDevOrigins: ["shop.test"],
```

**A site of plain files says "isn't running"**, as its `package.json` has a script like `node server.js`.
Link the folder with the pages: `kiln link docs --path D:\Code\docs\dist`.

**Nest's page says it isn't answering**, and nothing starts it again. Nest's own watcher waits for an edit
after its server has ended. Save a file, or run `kiln app restart shop`.

**The app builds links to `localhost`.** It sees its own address as `Host`. The name visitors use is in
`X-Forwarded-Host`, as behind any proxy.

## Stop using it

`kiln unlink shop` stops the app and forgets the site. Your project stays as it is.
