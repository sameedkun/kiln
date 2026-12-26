# Run a service of your own

Kiln has the usual databases and tools. For anything else, such as a message broker or a vector database,
you say how to run it. Kiln then starts it, keeps it running, keeps its log and gives it a port, as it does
for its own.

You need a program for Windows. Kiln doesn't run containers.

## In the app

On **Services**, press **Add a service** and choose **A program of your own…**. Say you have NATS in `D:\Tools`:

![The form, filled in for NATS](../images/own-service.png)

- **Program:** press **Choose…** and pick it.
- **Arguments:** what it is started with, as you would type it. Kiln fills in `{port}` and `{data}`.
- **Ports it opens:** the usual ones. Apps connect to the first.
- **For a site's .env:** what a site needs to find it.

**Show what it runs** shows the whole command, and asks. Kiln keeps it after your yes. Then add it like any other
service.

> **It runs as you, with all you may do.** Kiln checks that what you wrote makes sense, not what the program does.
> Don't add one from somebody you don't trust.

**To change it,** open **Add a service**, choose it, and press **Change how NATS runs…**. A service that runs has the
same under **Tools** on its page. **Forget NATS…** is there too, and works once no service uses it.

## In a file

The same can be written in a file, to keep it or give it to somebody. Write `nats.toml`. The file's name is the
service's name:

```toml
name = "NATS"
program = 'D:\Tools\nats-server.exe'
args = ["--addr", "127.0.0.1", "--port", "{port}", "--store_dir", "{data}", "--jetstream"]

[ports]
main = 4222

[dotenv]
NATS_URL = "nats://127.0.0.1:{port}"
```

Then:

```powershell
kiln service define nats.toml
kiln service add nats
```

The first shows what the file would run, and asks. Kiln keeps its own copy of the file. The second adds the
service and starts it. It is on the **Services** page now, with its log, and in **Add a service**.

In the app, press **Have a file for it?** in the form and pick the file.

## A program Kiln downloads

Say where it comes from, and its checksum. Its publisher lists that, often in a file called `SHA256SUMS`:

```toml
name = "NATS"
version = "2.15.4"
program = "nats-server-v2.15.4-windows-amd64/nats-server.exe"
args = ["--addr", "127.0.0.1", "--port", "{port}", "--store_dir", "{data}", "--jetstream"]

[ports]
main = 4222

[download]
url = "https://github.com/nats-io/nats-server/releases/download/v2.15.4/nats-server-v2.15.4-windows-amd64.zip"
sha256 = "77775b4a249eaceb3c582c3332cd8861ad0588fbdfaef07107cacb8ab601530e"
```

`program` is then its path in the archive. Kiln unpacks that one file. If it needs the others beside it, add
`folder` to `[download]`, with the name of the archive's top folder, and leave that folder out of `program`.

Kiln doesn't use a download whose checksum is another one.

## What the file can say

| Setting | What it is |
|---|---|
| `name` | What the service is called |
| `program` | The program's whole path, or with `[download]` its path in the archive |
| `args` | What it is started with, each word on its own |
| `[ports]` | A name and the usual port for each, only of ports the program opens: Kiln waits for all of them. The first is the one apps connect to. If it is taken, Kiln uses the next free one |
| `[dotenv]` | What `kiln env use` writes into a project's `.env` |
| `[variables]` | Environment variables for the program |
| `stop` | A command that ends it cleanly. It begins with `{program}` or a program's whole path. Without it, Kiln ends the program |
| `web` | The name of the port that has a web page. Kiln serves it as `nats.test`, unless a site or a proxy of yours has that name |
| `version`, `license` | For you to see. A download needs its version |

In `args`, `[variables]` and `stop`, these are filled in. In `[dotenv]`, the first two:

- `{port}`: the first port.
- `{port.http}`: the port you called `http`.
- `{data}`: a folder of the service's own, for its files. The program is started in it.
- `{program}`: the program's path.

Write `{{` for a brace that is meant as one.

## Good to know

- **Let it listen on `127.0.0.1` only,** if it has a setting for that. Many programs answer your whole network
  otherwise.
- **A database needs a `stop`.** Without one it is ended like a program that hangs, and may have to repair its files.
- **To change it,** edit your file and run `kiln service define` again, or change it in the app. A running one goes
  on as it is until you restart it. `kiln service definition nats` shows what Kiln has.
- **The app writes the file anew,** without its comments.
- **Its port stays** when you change the usual one in the file: `kiln service port nats main=4300` moves it.
- **Another version** needs the service removed first. Its data stays on disk. Or define it under another name.
- **To be rid of it:** `kiln service remove nats`, then `kiln service undefine nats`.
- **Kiln takes no snapshots of it,** and doesn't look for its updates.
- **A project can't bring one with it.** `kiln.toml` can't define a service, so a project you clone doesn't
  run a program of somebody else's this way.
