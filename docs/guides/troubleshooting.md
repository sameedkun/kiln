# Doctor and troubleshooting

## Start with Doctor

**Doctor** in the app checks the web server, PHP, names, certificates, ports and services, and offers to fix
what it can. In a terminal:

```powershell
kiln doctor
```

This does the same checks, changes nothing, and names the command that fixes each problem.

For one site, use the **Check** tab on its page, or:

```powershell
kiln doctor shop
```

It looks at the project's `.env`, packages, database and PHP extensions, and asks the site for its front page.

## A site doesn't open

| What you see | What to do |
|---|---|
| The browser can't find `shop.test` | Run `kiln dns on`, or let Kiln answer every name in **Settings → Sites**. If it is on, check that Kiln is running. A VPN, or a browser's own "secure DNS", can also get in the way |
| It opened yesterday, and today no site does | Kiln isn't running. Open it, and turn on **Start Kiln when I sign in** |
| A certificate warning | Run `kiln ca trust`, then restart the browser. For Firefox, see [HTTPS and names](https-and-names.md#firefox) |
| The address needs `:8080` | Another program has port 80. Doctor names it |
| Another tool's site opens in place of yours | Both have a site with that name. See [Side by side](moving-to-kiln.md#side-by-side) |
| A page without styles | Start Vite on the site's page, or run `npm run build` in the project |
| A new folder in a parked folder isn't served | Run `kiln web reload`, or `kiln hosts sync` if you don't use `kiln dns on` |
| The wrong folder is served, or a list of files | See [Which folder is served](sites.md#which-folder-is-served) |
| Error 500 | The site's **Logs** tab, or `kiln doctor shop`, which shows the last error |

## In the terminal

| What you see | What to do |
|---|---|
| `kiln` isn't found | Open a new terminal |
| `php` isn't found, or is the wrong version | Open a new terminal. `kiln which` says what runs in a folder, and why |
| "Waiting for another kiln command" | Kiln makes one change at a time. It goes on when the other is done |

## A service

| What you see | What to do |
|---|---|
| It won't start | Its page has its log. Often another program has its port, and the message names it |
| The site can't log in to the database | Open the site's **Check** tab. The port in `.env` may be another server's |
| "FUNCTION shop.MD5 does not exist", or `SHA1` | MySQL 9.7 has them only when asked for. Once for each server, in `kiln db mysql-9.7`: `INSTALL COMPONENT 'file://component_classic_hashing';`. Production on 8.4? Use `mysql-8.4` here too |
| "Class Redis not found" | Turn on `redis` for that PHP version: `kiln php ext add redis --php 8.4` |

## Undo a change

**History** lists what Kiln changed on your PC. Press **Undo** on its line. In a terminal:

```powershell
kiln history
kiln undo
```

`kiln undo` takes back the newest change, and `kiln undo 12` the one with that number.

## Still stuck

[Open an issue](https://github.com/sameedkun/kiln/issues) with what `kiln doctor` says. Read it before
you post it: it can have your project names and folders in it. The
[known limitations](../internal/KNOWN_LIMITATIONS.md) may have the answer already.
