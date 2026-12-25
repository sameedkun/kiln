# Questions people ask

## Is it free?

Yes. Kiln is open source under the Apache-2.0 licence. There is no paid version, account or telemetry.

## Can I use it next to Herd, XAMPP or Laragon?

Yes. Kiln never changes another tool. If one has ports 80 and 443, Kiln's addresses get a port in them.
[Move from another tool](moving-to-kiln.md) has the details.

## Is it ready for daily work?

It is an alpha. Its author uses it every day, on Windows 11. Other PCs have seen less of it. Keep dumps of
databases you care about, and expect to report something now and then.

## Why does Windows warn about the installer?

Kiln isn't code-signed yet. [Install and update](installing.md) shows how to check the file you
downloaded.

## Does it need Docker or WSL?

No. Everything runs on Windows itself.

## Does it run on a Mac or on Linux?

Not as an app. On Linux the command line builds and is tested, without a package. macOS isn't supported.

## Does it run Node, Go, Python or other apps?

Yes. It runs [a project's own app](other-languages.md) and keeps it running, once you have seen its command
and agreed. It installs [Node versions](node.md), not Go, Rust or Python. A server you start yourself gets a
name with [a proxy](sites.md#give-a-dev-server-a-name).

## Can I put a real website on it?

No. It is made for one developer's PC. The databases have no password, and Kiln has never been hardened for
the internet.

## Where are my databases?

In `%LOCALAPPDATA%\Kiln\services`, one folder per service, unless you chose
[another folder](installing.md#where-things-go). Don't copy a running database's folder. Use a
[dump](snapshots.md#write-a-dump).

## What happens when I close the window?

Kiln goes to the tray and everything keeps running. **Quit** closes the app, and your sites still run. `kiln
shutdown` stops everything.

## Can my team share a setup?

Yes, with a [`kiln.toml`](kiln-toml.md) in the project: its name, HTTPS, PHP and Node versions, and
services. Each person installs Kiln and runs `kiln init` in their clone.

## How do I remove it?

[Uninstall](uninstalling.md) says what goes, and what you can keep.

## Is Kiln part of Laravel?

No. It is an independent project, not affiliated with Laravel, Herd or the other products named here.
