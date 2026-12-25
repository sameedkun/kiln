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
- **Going back to an older Kiln** isn't supported: the installer refuses it, because an older Kiln may not be able to read
  what a newer one wrote.

This updates Kiln itself. [PHP](php.md#update-php) and [services](services.md#update-a-service) are updated
on their own pages.
