# Move from Laravel Herd to Kiln

Kiln reads what Herd serves and sets up the same: your parked folders, linked sites, HTTPS, PHP
versions and proxies. **Herd and your projects stay as they are**, so you can use both for a while and
go back at any time.

Databases move separately, before or after: see [Move your databases to Kiln](moving-databases.md).

## In the app

Open **Sites → Add a site → Move sites in from Herd…** (it is also in Settings, and in the set-up's
Projects step when Herd is on the PC). Herd doesn't have to run.

1. **Look at the plan.** Each parked folder, each site with settings or names of its own, and each proxy
   has a tick. What can't come over is listed with the reason.
2. If Kiln says it has **no certificates yet**, press **Set up HTTPS…** first. Without them the sites come
   over on plain HTTP, and you can bring HTTPS over later.
3. Leave **Install PHP … first** ticked if a site uses a version Kiln doesn't have.
4. Press **Set up … in Kiln**. When it is done, **Set up their names…** makes the addresses work, with one
   administrator prompt.

## In the terminal

```powershell
kiln migrate sites --plan
```

shows what would happen and changes nothing. Then:

```powershell
kiln migrate sites
```

shows it again and asks. `--install-php` installs the PHP versions your sites need. To bring over only
some, name them: `kiln migrate sites D:\Code shop vite`. Run it again whenever Herd has something new:
it only does what is missing.

## While both run

Herd has ports 80 and 443, so Kiln's sites have a port in their address, such as
`https://shop.test:8443`. Without the port, Herd answers. `kiln sites` lists the addresses.

An app that builds links from `APP_URL` leads back to Herd's address, because your `.env` files aren't
changed. That is right again as soon as Kiln has the usual ports.

## When you are ready to switch

1. Quit Herd, and turn off its start at sign-in in its settings.
2. Run `kiln web restart`: Kiln takes ports 80 and 443, and the addresses lose their port.
3. For `php` and `composer` in the terminal, run `kiln shims install` (**Terminal** in the set-up). It
   shows the change to your `PATH` first.

## What is different in Kiln

- **Several names for one project are one site.** Herd's extra links to a folder become other names of
  that site, on its page under **Other names**. They share its HTTPS and PHP version.
- **Only the names you have.** Herd opens `anything.shop.test` from `shop.test`. In Kiln, add each name
  you use: `kiln domain add shop admin.shop`.
- **The default PHP can differ.** The plan says so, with the command that makes it the same.
- **Proxies only go to this PC.** One to another computer isn't brought over.
- **Changes you made to a site's nginx file** in Herd aren't brought over.
- A project with a `herd.yml`: `kiln import herd` in its folder writes the matching `kiln.toml`.

Kiln hasn't been tried yet with a Herd whose sites have PHP versions of their own. Compare those with
`herd isolated`, and set one with `kiln isolate 8.2 shop`.

## Going back

Start Herd again: everything in it is as it was. To take what came over out of Kiln, press
**Take back what came over…** on the same page, or:

```powershell
kiln migrate sites --undo
```

It lists what it will remove and asks. What you have changed since stays, and so do installed PHP
versions and the default one. If you ran `kiln shims install`, `kiln undo` gives Herd its `php` command back.

## When something goes wrong

| What you see | What to do |
|---|---|
| `Kiln already serves … from …` | Kiln has a site of that name for another folder, and never replaces it. `kiln unlink` it if you want Herd's |
| `its folder … is gone` | A link in Herd to a folder that was moved or deleted. Link the new place: `kiln link` |
| `Herd has settings for it, but no folder of that name` | Left over in Herd from a project that is gone. Nothing to do |
| `may only contain a-z, 0-9 and inner hyphens` | Kiln can't use that name. Link the folder under another: `kiln link my-app --path D:\Code\my_app` |
| A site opens in Herd instead | The address has no port, and Herd is running |
