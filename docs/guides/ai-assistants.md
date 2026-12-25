# Let an AI assistant work beside you

Kiln has an MCP server, so an assistant such as Claude Code or Cursor can see your sites, services and
logs. If you allow it, the assistant can also make a copy of your project to work in: its own branch,
address and database. Your checkout, your site and your data stay as they are.

## 1. Connect it

```powershell
claude mcp add kiln -- kiln mcp
```

In other assistants, add an MCP server that runs `kiln mcp`.

## 2. Decide what it may do

```powershell
kiln mcp access isolate
```

Or in the app: **Settings → AI assistants**. Then restart the assistant's connection.

| Level | The assistant can |
|---|---|
| `read` (the default) | See your sites, services, logs, requests, databases' names and sizes, snapshots, history |
| `isolate` | Also make worktrees and databases of its own, keep snapshots, run tests on a database no site uses, and change or remove what it made |
| `change` | Also change what is yours: roll back your database, give a worktree your site's database, remove your worktrees, start and stop services, undo changes |

`isolate` is the one for writing code in a Laravel app. Other projects need `change` for a worktree, as
Kiln can't ask them which databases they use. `kiln mcp access` alone shows the level, and what each tool needs.

If you turned on `kiln mcp allow-changes` before: it still allows starting and stopping services and
undo, and nothing more. `kiln mcp allow-changes off` lets assistants only read.

## 3. Give it a task

> Add a coupon field to the checkout. Work in a worktree of your own, and run the tests.

The assistant makes a branch in a folder beside your project, served at an address like
`coupon-field.shop.test`, with an empty database that has your migrations. Several assistants can do
this at once. Its name opens in the browser once `kiln dns on` is active; otherwise run
`kiln hosts sync`, which needs administrator approval.

When the work is merged, ask it to remove the worktree, or do it yourself:

```powershell
kiln git worktree remove shop coupon-field
```

## Tests and your database

Tests often empty the database they run on. Kiln runs an assistant's tests only when they use a
database no site uses, such as SQLite in memory or the worktree's own. It looks at every
connection your Laravel app has, not only the default one. Otherwise, or when it can't tell, it refuses
and says what to set in `phpunit.xml`. You can use the same check:

```powershell
kiln test shop
```

## See what it did

Every change and every refusal is a line in **Logs → What AI assistants changed**, or:

```powershell
kiln logs assistants
```

It names the program, the tool and the names it was given, never passwords or output.

## What this doesn't do

It isn't a sandbox. It bounds what an assistant can do through Kiln. An assistant that may also run
commands in your terminal can do whatever you can, and your project's own scripts and tests run as you.
Keep your assistant's own permission questions on.
