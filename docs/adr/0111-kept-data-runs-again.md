# 0111. Kept data runs again

- **Status:** accepted
- **Date:** 2026-12-26
- **Task:** data safety · Finishes [ADR 0049](0049-data-safety.md) §3 and [ADR 0036](0036-service-framework.md) §9

## Context

`kiln uninstall --keep-data` copies each service's data folder to the home folder, and `kiln service remove` leaves
it where it is. Nothing could run either again: `kiln service add` refuses a folder with data in it, and said to
remove it. So the databases were safe, and of no use without another tool.

## Decision

1. **`kiln service add <kind> --from-data <folder>`** makes a new service that begins with a copy of that
   folder, and of its snapshots beside it. The folder itself is never run nor changed: if the new service
   goes wrong, what was kept is as it was.
2. **What it was is read from it.** MySQL, MariaDB and PostgreSQL write their version into their folder. For the
   others `--keep-data` now leaves a list beside the copies, `kiln-services.json`. Without either, a database's
   folder is refused, and for another service the user says the version.
3. **Only the same series, and not an older server.** Data of MySQL 8.4 isn't given to 9.7, which would change it for
   good, nor that of a patch Kiln hasn't got yet.
4. **Nothing that is in use.** A running service's folder is refused, and one whose server left its lock in it.
5. The two places that leave data behind say this command.

## Consequences

- It needs the space twice, until the user deletes what was kept.
- A series that Kiln no longer offers can't be run again. Its data would have to be dumped with that server.
- It is made for folders of Kiln's. Another tool's stopped server of the same series may work, but its login
  can be another one, and that wasn't tried.

## Alternatives considered

- **Running the kept folder in place.** Rejected: the only copy would be the one at risk.
- **Offering it after an install.** Later: the app would have to look in the home folder for it.
