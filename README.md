# Kiln

[![CI](https://github.com/sameedkun/kiln/actions/workflows/ci.yml/badge.svg)](https://github.com/sameedkun/kiln/actions/workflows/ci.yml)

> **Alpha, Windows first.** Sites, PHP and Node versions, services and the desktop app work on
> Windows and are in daily use by the author; the command line also runs on Linux. macOS is not
> supported yet. There is no published release yet: build it from source. "Kiln" is a working
> name.

Kiln is a free, open-source, cross-platform local development environment for PHP. It serves
your projects at `https://<name>.test`, with per-project PHP versions, trusted local HTTPS, and
managed services. It is built for Windows, Linux and macOS, in that order.

## Principles

- **Every system change is explicit and reversible.** DNS, certificates, PATH and service
  registrations go through one operation engine that previews, journals, verifies and can
  undo each change. `kiln uninstall` restores what was there before.
- **Unprivileged by default.** The few operations that need admin rights go through a tiny,
  auditable helper with a fixed list of operations. There is no generic "run as admin".
- **Loopback only.** Nothing listens beyond `127.0.0.1` / `::1` unless you opt in per site.
- **Coexistence.** Kiln never stops, modifies or deletes PHP, nginx, databases or other dev
  tools it did not install.

## Repository layout

| Path | Contents |
|---|---|
| `crates/kiln-core` | Domain types (validated TLDs and host names; sites, runtimes and services next) |
| `crates/kiln-ops` | Operation engine: prepare → journal → apply → verify, batch rollback, undo, crash recovery |
| `crates/kiln-platform` | Platform adapter interfaces, plus the portable hosts-file block editor |
| `crates/kiln-cli` | The `kiln` command: sites, HTTPS, PHP, Node, services, projects, history and undo |
| `crates/kiln-daemon` | `kilnd`, the daemon: the local API, and keeping the web server and services running |
| `crates/kiln-services` | The services Kiln can run (MySQL, PostgreSQL, Redis, Mailpit and more) |
| `apps/desktop` | The desktop app (Tauri and React), Windows only for now |
| `docs/` | **Start here:** [plan](docs/plan.md), [progress](docs/progress.md), [issues log](docs/issues.md), [dev setup](docs/dev-setup.md) |
| `docs/adr` | Architecture decision records |
| `docs/spikes` | Phase 0 spike plans and their results |

## Building

Requires the Rust toolchain pinned in `rust-toolchain.toml` (rustup installs it automatically).
On Windows, use the MSVC host with Visual Studio Build Tools.

```sh
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

Try the read-only preview (nothing is written):

```sh
cargo run -p kiln-cli -- plan hosts blog shop
```

On Windows, Kiln can already manage its hosts block for real. It shows a preview, asks for
confirmation, then shows one administrator prompt, and every change can be undone:

```sh
cargo build -p kiln-cli -p kiln-helper
target/debug/kiln hosts set blog shop      # blog.test, shop.test -> 127.0.0.1
target/debug/kiln undo <number-it-printed> # back to the exact previous bytes
```

## License

Apache-2.0. See [LICENSE](LICENSE) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
