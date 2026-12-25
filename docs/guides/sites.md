# Sites and domains

A site is a project folder with a name. On **Sites**, press **Add a site**, or use the commands below.

## Park a folder of projects

```powershell
kiln park D:\Code
```

Every folder inside `D:\Code` becomes a site: `D:\Code\shop` is `shop.test`. In the app: **Park a folder
of projects…**.

A folder you add there later becomes a site too, once the web server looks again. Kiln does that when it
starts, and when it makes or sets up a project itself. After adding one by hand:

```powershell
kiln web reload
```

Hidden folders, and folders whose names can't be part of an address, are skipped. `kiln sites` lists
them.

Without [`kiln dns on`](https-and-names.md#names), a new project's name also has to go in the hosts file:
`kiln hosts sync`, which asks for an administrator's approval each time and does the reload too.

`kiln unpark D:\Code` stops serving them. No files are deleted.

## Link one project

In the project's folder:

```powershell
kiln link shop --secure
```

This serves it at `https://shop.test`, wherever the folder is. Leave the name out to use the folder's
name. `kiln unlink shop` stops serving it.

A link wins over a parked folder with the same name.

## Start a new project

```powershell
kiln new shop --template react --db mysql --secure
```

| Template | What you get |
|---|---|
| `laravel` (the default) | Laravel |
| `react`, `vue`, `livewire` | Laravel's starter kits, with the front end built once |
| `symfony` | Symfony |
| `wordpress` | WordPress from wordpress.org. Needs `--db` |
| `bedrock` | WordPress through Composer |
| `empty` | A folder with `public/index.php` |

`--db mysql` uses the MySQL you have in Kiln, and runs the migrations for a Laravel project.
[Add one first](services.md). In the app: **New site from a template…**.

A new Laravel project's `.env` says `APP_URL=http://localhost:8000`, and Kiln leaves it. Change it to the
site's address, such as `https://shop.test`, or links in mails and from commands lead elsewhere.

Kiln's tests make a Laravel and an empty project each time. The other templates have been tried less.

## Set up a project you cloned

In the clone:

```powershell
kiln init --db mysql
```

Kiln lists the steps with the exact commands, asks once, and runs them: Composer and npm installs, `.env`
and its key, the database, migrations, the storage link, the front-end build. A step that is already
done is skipped, so after a failure you can run it again. In the app: **Set up a cloned project…**.

- It runs the project's own scripts, as you would by hand. Only do this with a project you trust.
- An existing `.env` is never overwritten.
- Migrations run only on a database this run set up. Otherwise Kiln shows you the command.
- With a pnpm, Yarn or Bun lock file, Kiln doesn't run npm. It says what to run instead.

## Give a dev server a name

A dev server you start yourself, such as a Node, Go or Python app on port 5173:

```powershell
kiln proxy app 5173
```

It is now at `http://app.test`. Live reload works through it. Add `--secure` for HTTPS. Only servers on
this PC can be used. `kiln unproxy app` removes the name. In the app: **Proxy to a port…**.

Kiln doesn't start that server or keep it running. For a project's own Go, Rust, Python or Node app it can:
see [Go, Rust, Python and Node apps](other-languages.md).

## More names for a site

```powershell
kiln domain add shop admin api
```

`admin.test` and `api.test` now open the same site. For a name under it, write it out:
`kiln domain add shop admin.shop.test`. In the app, it is **Other names** on the site's page.

These names are kept in Kiln, on this PC. To share them with your team, put them in the project's
[`kiln.toml`](kiln-toml.md).

## A site's page

![The page of shop.test: its PHP and Node versions, HTTPS, requests and services](../images/site.png)

The Overview has the PHP version, the HTTPS switch, other names, the Git branch, services and dev
processes. The tabs:

| Tab | For |
|---|---|
| Requests | How fast the site answers, and its slowest requests |
| Logs | Its log, by level, followed live |
| Dumps | `dump()` output, collected here instead of in the page |
| .env | Reading and editing its settings, with a backup of each change |
| Commands | Artisan, Composer and the project's own tools; for Laravel, Tinker |
| Check | What is wrong with this project |
| Queries | For Laravel: the database queries of each request, while you record |
| Queue | For Laravel: jobs that wait, and jobs that failed |

[See what a site does](debugging.md) covers most of them.

## Which folder is served

Kiln looks at the project each time it writes the web server's settings. The first match counts:

| Project | Recognised by | Served from |
|---|---|---|
| Laravel | `artisan` and `public/index.php` | `public` |
| Symfony | `bin/console` and `public/index.php` | `public` |
| Drupal | `web/core/lib/Drupal.php` | `web` |
| Craft | `craft` and `web/index.php` | `web` |
| Bedrock | `web/wp-config.php` | `web` |
| WordPress | `wp-config.php` or `wp-load.php` | the folder |
| Other PHP | `index.php` in `public`, `web` or the folder | where it is |
| Anything else | | the folder, as plain files |

If you turn a folder into another kind of project, run `kiln web reload`. The served folder can't be set
by hand yet.

## Good to know

- **One site per folder.** For a repository with several apps, link each app's folder.
- **Groups.** `kiln group shop Acme` shows sites that belong together under one heading.
- **Your editor.** `kiln code shop` opens the project in it.
