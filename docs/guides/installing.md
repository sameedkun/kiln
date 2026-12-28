# Install and update

## Install

1. Open the [latest release](https://github.com/sameedkun/kiln/releases/latest) and download
   `Kiln_<version>_x64-setup.exe`.
2. Check that the file is the one that was released. This is optional, but a good habit. Run this in
   PowerShell, and compare the result with the `.sha256` file next to the download:

   ```powershell
   Get-FileHash "$HOME\Downloads\Kiln_*_x64-setup.exe"
   ```

3. Run it. Kiln isn't code-signed yet, so Windows may say **"Windows protected your PC"** and name an
   unknown publisher. If the file came from the page above, choose **More info**, then **Run anyway**.
4. Follow the installer, and leave **Run Kiln** ticked at the end.

Kiln opens on a short set-up. [First run](first-run.md) goes through it.

If Windows blocks the installer without offering "Run anyway", see
[Smart App Control](requirements.md#smart-app-control).

## Where things go

| Folder | What is in it |
|---|---|
| `%LOCALAPPDATA%\Programs\Kiln` | Kiln's own programs |
| `%LOCALAPPDATA%\Kiln` | What Kiln downloads: PHP, Node, services. Also the services' data, and logs |
| `%APPDATA%\Kiln` | Kiln's settings and its history |

New services can keep their data in another folder: **Settings → Data → Data folder**, or
`kiln service data-folder`.

## Update

Open **Settings → About**, choose **Check now**, then **Update**. In a terminal:

```powershell
kiln updates install
```

Kiln downloads the new version, checks its signature, installs it and opens again. Your sites and
services stop for about a minute. Your data and settings stay.

- **To hear about new versions,** turn on **Check GitHub for a new Kiln** on the same page. It is off
  until you do. Kiln never installs an update by itself.
- **On 0.1.2 or older,** download the new installer and run it over the old one. Updating from inside
  Kiln came with 0.1.3.
- **To go back to an older Kiln,** follow [the steps below](#go-back-to-an-older-kiln). Its installer refuses to go over a newer one.

This updates Kiln itself. [PHP](php.md#update-php) and [services](services.md#update-a-service) are updated
on their own pages.

## Go back to an older Kiln

Your projects and your databases aren't touched by this. If the newer Kiln stores what it knows in another way, your sites,
services and settings go back to the day of the update. Such a Kiln keeps a copy first and says so, and its release notes
say so too. **No Kiln up to 0.1.9 has done it: between those, skip step 3.**

1. **In the newer Kiln, if it still runs,** look at **History**, and undo the changes to your PC made since the update
   that you don't want to keep: the older Kiln won't know of them. For a service you updated since, run
   `kiln service rollback <name>`. Then run `kiln state info`: with a **Schema version** of 9, skip step 3.
2. **Uninstall Kiln** in Windows Settings → Apps, and choose **Kiln's programs only**. Your data and settings stay. Do this
   before the next step: the newer Kiln would change the records again.
3. **Put the copy in place,** once, and only if the newer Kiln stored its records in another way. Close your other
   terminals and editors, then paste this into PowerShell:

   ```powershell
   cd "$env:APPDATA\Kiln"
   $copy = (Get-ChildItem before\state-9--*.db -ErrorAction Ignore | Sort-Object Name | Select-Object -Last 1).FullName
   if ($copy) {
       $aside = (mkdir "set-aside-$(Get-Date -Format yyyyMMdd-HHmmss)" -ErrorAction Stop).FullName
       move state.db* $aside -ErrorAction Stop
       copy $copy state.db -ErrorAction Stop
       "Done. Your newer records are in $aside"
   } else {
       "There is no copy, so nothing was changed."
   }
   ```

   If it says that a file is in use, nothing was changed: close what uses it, or restart the PC, and paste it again. If you pasted it more than once, your newer records are in
   the oldest `set-aside` folder that has a `state.db`.

   The `9` is the format the older Kiln reads. If it needs another, it says so when it starts: "this Kiln supports up to …".
   The newer records are put aside, not deleted. Take all of `state.db*`, never `state.db` alone: a part left behind would
   damage the copy.
4. **Install the older Kiln** from its [release page](https://github.com/sameedkun/kiln/releases). If `php` or `node` then
   says that Kiln's records are in an older format, run `kiln shims install`.

A service you added since the update isn't in the older Kiln's list, but its data is still in its folder:
`kiln service add <kind> --name <new name> --from-data <folder>` runs a copy of it.
