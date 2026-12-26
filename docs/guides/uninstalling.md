# Uninstall

Open **Windows Settings → Apps → Installed apps → Kiln**, and choose **Uninstall**. The uninstaller asks
what to remove:

| Choice | What goes | What stays |
|---|---|---|
| **Kiln's programs only** | The app and the `kiln` command | Sites, services, databases, settings, and the changes to your PC. Install Kiln again and carry on |
| **Everything Kiln set up** | Also its changes to your PC, its settings, PHP and Node versions, services and downloads | A copy of your databases and caught mail, unless you clear that box |

Windows may ask for approval while it takes the changes back: site names need an administrator, and
removing the certificate shows a prompt.

**Your projects' files are never deleted.** What Kiln wrote in a project, such as a `.env` that points at one of
its databases, stays as it is.

## Your databases

With **Everything** chosen, the box for keeping a copy is ticked. The copy goes in a folder named `Kiln
data` and the date, in your home folder. It has each service's data folder and its snapshots.

After you install Kiln again, this makes a service with a copy of what was kept. The folder in your home folder
stays as it is, so delete it yourself once you are sure:

```powershell
kiln service add mysql --from-data "$HOME\Kiln data (2026-12-26)\mysql-9.7"
```

It needs a Kiln that still offers that series, such as MySQL 9.7. If you want to use the databases in another
tool, [write dumps](snapshots.md#write-a-dump) before you uninstall:

```powershell
kiln db dump mysql-9.7
```

## See it first

This lists everything that would be undone and deleted, and changes nothing:

```powershell
kiln uninstall --dry-run
```

`kiln uninstall --keep-data` does the same as **Everything** with the copy, from a terminal. The programs
themselves are then removed in Windows Settings.

## Afterwards

Other tools carry on as before: Kiln never changed them. If you had pointed projects at Kiln's
databases, set `DB_PORT` and the rest in their `.env` back to your other server.
