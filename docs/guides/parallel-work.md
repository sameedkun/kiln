# Work on two branches at once

A worktree is a second checkout of your project, on another branch, in a folder beside it. Kiln
makes one that works: with its own address, your settings, its packages and, if you want, its own
database. Use it to review a colleague's branch without touching yours, or to let
[an AI assistant](ai-assistants.md) work without disturbing your site.

You need Git, and a project Kiln serves that is a Git repository.

## Make one

```powershell
kiln git worktree add shop feature/checkout --new --db copy
```

| Part | It means |
|---|---|
| `shop` | The site |
| `feature/checkout` | The branch |
| `--new` | Make the branch, from the one the site is on. Leave it out for a branch that exists |
| `--db copy` | Its database: see below |

Kiln checks the branch out to `shop-feature-checkout` beside your project, copies your `.env` with
the new address, installs its packages, and ends with:

```text
Ready: https://feature-checkout.shop.test/ is feature/checkout in D:\Code\shop-feature-checkout.
Its database: shop_feature_checkout on mysql-9.7. shop.test's is left alone.
```

It uses the same PHP version and HTTPS as your site. `--no-install` leaves out Composer, npm and the
migrations.

**In the app:** open the site, then Git → **New worktree…**.

**The name doesn't open in the browser?** Turn on `kiln dns on` once: every later name then works at
once. Without it, `kiln hosts sync` adds each new name, with administrator approval each time.

If something fails, such as Composer, Kiln takes away what it made and says why.

## Choose its database

| `--db` | What it gets | Good for |
|---|---|---|
| `shared` (the default) | The same database as your site. **What it changes there, your site sees too** | A branch that doesn't touch the database |
| `empty` | Its own, new, with the branch's migrations run | Trying migrations, tests, a fresh start |
| `copy` | Its own, with everything your site has now | Working with real data. Run `kiln run feature-checkout.shop artisan migrate` if the branch adds migrations |

`empty` and `copy` work with MySQL, MariaDB, PostgreSQL and SQLite. When a project can't have a
second database, Kiln says why: for example because its `.env` sets `DB_URL`, or because it also uses a
database on another connection, which the worktree would then share.

Two worktrees with their own databases still share Redis with your site, and the mail catcher. If your
cache, sessions or queue use Redis, give the worktree another `REDIS_PREFIX` in its `.env`.

## See them

```powershell
kiln git branches shop
```

## Remove one

```powershell
kiln git worktree remove shop feature/checkout
```

- With uncommitted changes, nothing is removed. Commit them first.
- With a file in it open in some program, nothing is removed either. Close the editor or terminal there.
- The branch stays. What Git ignores in the folder goes with it: its `.env`, uploads.
- **Its database stays**, and Kiln names it. In a terminal it asks whether to delete it too. Every
  SQLite database in the folder is put beside it, as `shop-feature-checkout.sqlite`.
- `--delete-database` deletes it. Kiln keeps a snapshot first, and tells you where. It only ever
  deletes a database it made for this worktree, and not while another site uses it.
