# Move your databases to Kiln

From DBngin, Herd, XAMPP, a container or any MySQL, MariaDB or PostgreSQL server on this PC. Kiln
copies the databases you choose and checks each copy. **It only reads from the old server**, so you
can go back at any time.

Kiln's tests copy between real MySQL, MariaDB and PostgreSQL servers, and out of real Docker containers of
all three. Copying from DBngin's own MySQL 8.4 and PostgreSQL 18 was tried and works. Herd's and XAMPP's
servers go the same way but haven't been tried yet, so look at the result before you rely on it.

## In the app

Start the old server in its own app. In Kiln, open **Services → Add a service → Move databases in…** (it is also in
Settings, and in the set-up's Projects step).

1. **Find.** Kiln lists the database servers running on this PC, those in Docker and Podman by the
   container's name, and what is stopped. Press
   **Connect…** beside yours and give its login. It is `root` (`postgres` for PostgreSQL) without a
   password, as these tools ship. If yours isn't listed, start it and press **Scan again**, or use
   **Add one by hand…** with its port.
2. **Choose.** Tick the databases and the Kiln server they go into. Where Kiln already has a database of
   that name, it asks for another one: it never replaces yours. To keep using the old server instead,
   choose **Leave them there** and wire your sites to it.
3. **Look.** Kiln shows what will be copied, and what can't be and why. Nothing has been made yet.
4. **Copy.** You can leave the page or close the window meanwhile; Services leads back to it. **Stop…** ends
   it: what is copied stays, and the one it was on is taken away again. Keep both
   servers running.
5. **Move your sites.** For each site that used a verified copy's original, **Point it at the copy…**
   shows the change to its `.env` and makes it. History can undo it.

What the results mean is [below](#what-the-results-mean).

## In the terminal

### 1. See what is there

Start the old server in its own app, then:

```powershell
kiln migrate scan
```

It lists each running server with its port, and the command that lets Kiln read it. DBngin's
stopped servers are listed too. For other tools Kiln only sees what is running.

### 2. Let Kiln read the old server

```powershell
kiln service attach mysql --port 3306 --name old
```

Use `mariadb` or `postgres` as the scan says. The login is `root` (`postgres` for PostgreSQL) with
no password, as these tools ship; add `--user` and `--password` if yours has another.

**Want to stay on that server?** You can stop here. `kiln env use old` in a project points it at the
server, and Kiln never starts, stops or changes it. `kiln service detach old` forgets it again.

### 3. Have a server in Kiln

```powershell
kiln service add mysql
kiln service list
```

Skip this if you have one. If the old server has the usual port, Kiln's takes the next free one, and
both run side by side.

### 4. Copy

```powershell
kiln migrate databases old mysql-9.7
```

Name databases after that to copy only those: `kiln migrate databases old mysql-9.7 shop blog`. To give
a copy another name, add `--as shop=shop_old`, once for each. Kiln shows what it will copy, and what it
can't and why, then asks.

### 5. Point your projects at the copy

Kiln names the sites that still use the original. In each project's folder:

```powershell
kiln env use mysql-9.7
```

It shows the change to `.env` first, and `kiln undo` takes it back.

## From one of Kiln's servers to another

For example from MySQL 8.4 to 9.7. Add the new version (**Services → Add a service**), then open the old one's
page and choose **Databases → Copy into another server…**. In the terminal it is the same command:

```powershell
kiln migrate databases mysql-8.4 mysql-9.7
```

The old server keeps its databases until you remove it.

## What the results mean

| Kiln says | It means |
|---|---|
| **copied and verified** | Every table has the same rows, with the same values |
| **copied, not verified** | It loaded, but something differs. The copy and the file it came from are kept; the differences are listed |
| **not copied** | Nothing of it is on the new server. The reason is given |

Projects Kiln doesn't serve need their `DB_PORT` changed by hand.

When everything works, stop the old server in its own app. Keep its data until you're sure.

## Going back

The old server still has everything it had. Run `kiln undo` for each project's `.env` change, or set
`DB_PORT` back, and start the old server. What you changed in the copy since stays in the copy:
`kiln db dump` writes it to a file.

## Good to know

- **Versions.** PostgreSQL copies to the same major version or a newer one. MySQL to an older MySQL,
  and MySQL to MariaDB or back, often work: Kiln tries, checks, and keeps nothing of one that fails.
- **Accounts aren't copied.** Views, triggers and routines that ran as an account of the old server
  run as `root` in the copy.
- **Big databases** need room for a `.sql` file and the copy at the same time.
- **Stop what writes to the old database** while you copy: Kiln copies it as it is at one moment.
- **`FLOAT` columns lose digits.** MySQL's and MariaDB's own dump tools write a `FLOAT` with six digits, so
  `10000.78` arrives as `10000.8`. Kiln finds such values, names their columns before it copies, and doesn't
  call that copy verified. If six digits are enough, use the copy as it is. If not, make those columns `DOUBLE`
  in the old database and copy again: they then show all their digits, `10000.7802734375`. `DOUBLE` and
  `DECIMAL` are exact.

## When something goes wrong

| What you see | What to do |
|---|---|
| The scan doesn't list your server | Start it in its own app, then scan again |
| `Kiln couldn't log in` | Give the login, with `--user` and `--password` in the terminal. For a container it is the password it was started with, such as `MYSQL_ROOT_PASSWORD` |
| `MySQL 9's programs no longer know the way older servers check a password` | The server is MySQL 5.7 or set up like one. `kiln service add mysql --version 8.4`, then connect again |
| `it uses the collation …, which MySQL … lacks` | The database comes from MariaDB: add a MariaDB service (`kiln service add mariadb`) and copy into that |
| `it uses the extension …, which PostgreSQL … lacks` | Kiln's PostgreSQL doesn't have it (PostGIS, for example). Keep that database on the old server, attached |
| `… is older than …: PostgreSQL's tools only copy to the same version or a newer one` | Add a newer one: `kiln service add postgres --version 18` |
| `… already has a database called …` | Kiln never replaces one. Copy under another name: `--as shop=shop_old` |
| The copy was interrupted | Copy it again: Kiln knows its own unfinished copy, keeps a snapshot of it, and makes it anew |
| `Kiln can't tell that this is it` | A copy of that name was cut off once, and the database there may be another one. Copy under another name, or `kiln db drop` it if you don't need it |
| `port …, where … was, is one of Kiln's own services now` | Kiln's server took the port of the old one while that was off. Give Kiln's another port with `kiln service port`, then start the old server |
| `… are the same server under two names` | It is attached twice. Copy from another one |
| `port … is …'s, not …'s, so Kiln leaves it alone` | Another program took the port of Kiln's server. Stop it, or move Kiln's with `kiln service port` |
| `Kiln can't say how this copy ended` | Kiln's daemon was started again while it copied. Look at the database on Kiln's server, or copy it once more |
