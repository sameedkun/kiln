# What you need

| What | Which |
|---|---|
| **Windows** | Windows 11, 64-bit (x64). This is what Kiln is used and tested on |
| **An account** | An ordinary Windows account. Installing needs no administrator |
| **Internet** | For downloads: PHP, Node and each service come from their publishers when you add them |
| **Room** | It depends on what you add. `kiln footprint` says what Kiln uses, folder by folder |

Two steps later on ask for an administrator's approval: letting Kiln answer `.test` names, or writing
them to the hosts file. [HTTPS and names](https-and-names.md) says what they change.

## Systems

| System | State |
|---|---|
| Windows 11, x64 | Used and tested |
| Windows 10, x64 | Should work. It hasn't been tested |
| Windows on ARM | Not built |
| Linux | Only the command line builds and is tested. There is no app and no package |
| macOS | Not supported |

## Smart App Control

Kiln's installer isn't code-signed yet. If **Smart App Control** is on (Windows Security → App & browser
control), Windows 11 blocks unsigned programs and offers no way round it. Kiln can't be installed on that
PC for now.

## Other programs you may want

- **Git**, for [worktrees](parallel-work.md) and switching branches. Kiln uses the Git you have.
- **An editor.** Kiln finds VS Code, Cursor, PhpStorm, Zed and Sublime Text, and opens sites and files
  in the one you choose.

You don't need PHP, Composer, Node or a database first. If you have them already, they can stay:
[Kiln runs beside other tools](moving-to-kiln.md).
