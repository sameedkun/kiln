# Node

Kiln can install Node versions and pick one per project. If you already have Node and are happy with it,
you don't need this: until you install a Node with Kiln, `node` and `npm` stay what they were.

## Install a version

On the **Node** page, press **Install a version**, or:

```powershell
kiln node available
kiln node install lts
```

You can ask for `22`, `22.11.0`, `lts` or `latest`. Kiln offers Node 18 and newer. It checks each
download against the signature of Node's release team.

## Choose the version

Kiln looks in the folder you are in, then in each one above it, for these files. The first one it finds
counts:

1. `kiln.toml`, with a `[node]` section
2. `.nvmrc`
3. `.node-version`

Without any, it uses the default, which you set with:

```powershell
kiln node default 22
```

If a project asks for a version you don't have, Kiln says so and uses the default. It doesn't download
one by itself.

## In a terminal

```powershell
kiln shims install
```

After this, `node`, `npm`, `npx` and `corepack` in a new terminal follow the project. `kiln which` says
which version runs in a folder, and why.

If Node's own installer put Node on your PC for everyone, that one comes first, because Windows puts it
first. Uninstall it to let Kiln choose. `kiln doctor` tells you when this is the case.

## Good to know

- **Global packages** (`npm install -g`) belong to one Node version, and go when you remove it. Their
  commands aren't on your PATH: run them with `npx`.
- **pnpm, Yarn and Bun** aren't installed by Kiln.
- **Vite** can be kept running by Kiln: see [Workers, Vite and Stripe](dev-processes.md).
- **A Node app's own server**, such as Next's or Express', can be run by Kiln at the project's name: see
  [Go, Rust, Python and Node apps](other-languages.md).
