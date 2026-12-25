# kiln.toml

A file in a project's folder that says what the project needs. Commit it, and everyone who uses Kiln gets
the same setup. Every line is optional, and most projects don't need the file at all.

```toml
[site]
name = "shop"
secure = true
aliases = ["admin", "api.shop"]

[php]
version = "8.4"

[node]
version = "22"

[services]
mysql = "8.4"
redis = "*"
mailpit = { version = "1", port = 2525 }
```

A project that serves itself, such as a Go app, can also name [its command](#app).

## [site]

| Key | What it does |
|---|---|
| `name` | The name `kiln link` uses when you don't give one. A project in a parked folder keeps its folder's name |
| `secure` | `true` serves the site over HTTPS. `false` changes nothing: it doesn't turn HTTPS off |
| `aliases` | More names for the same site, with or without `.test`. One that another site already has is skipped, with a warning |

## [php]

| Key | What it does |
|---|---|
| `version` | `"8.4"` for the newest 8.4 you have installed, or an exact one such as `"8.4.29"` |

`kiln isolate` on your own PC wins over this.

## [node]

| Key | What it does |
|---|---|
| `version` | `"22"`, `"22.11"` or `"22.11.0"` |

This wins over `.nvmrc` and `.node-version` in the same folder. Names such as `lts` don't work here.

## [services]

One line per service, named as in `kiln service catalog`:

| Written as | It means |
|---|---|
| `mysql = "8.4"` | That version |
| `redis = "*"` | Any version |
| `mysql = { version = "8.4", port = 3307 }` | That version, and that port, from 1024 to 65535 |

Nothing starts by itself. In the project's folder:

```powershell
kiln services up
```

Kiln uses a matching service you have, or adds one. It starts it, and asks before it points the project's `.env` at it.
If the file names two databases, only the first goes in `.env`. `kiln init` does this too.

If Kiln doesn't have the version asked for, it uses the nearest it has, and says so.

## [app]

For a project that serves itself: see [Go, Rust, Python and Node apps](other-languages.md).

```toml
[app]
command = "uvicorn web.main:api --port {port}"
env = { LOG_LEVEL = "debug" }
```

| Key | What it does |
|---|---|
| `command` | One program and its arguments. `{port}` stands for the port Kiln gives it, which is in `PORT` too |
| `port` | The port the app always listens on, from 1024 to 65535. Without it, Kiln picks one |
| `env` | More environment variables for it, as text in quotes |

Nothing runs because it is written here. `kiln app start` shows it first, and asks again when it changes.

## Good to know

- **Quote the versions.** Without quotes, `8.10` would be read as the number 8.1, so Kiln refuses it.
- **After a change,** run `kiln web reload`. For new names without `kiln dns on`, run `kiln hosts sync`.
- **A mistake in the file** doesn't stop the site. It is served as if the file weren't there, and `kiln sites` and
  `kiln doctor` say what is wrong.
- **Something Kiln doesn't know** is skipped, with a warning.
- **What it can't say yet:** the folder to serve, or how many workers.
- **Kiln doesn't change this file,** except to make it: `kiln import herd`, and `--php` with `kiln new`
  or `kiln init`.
