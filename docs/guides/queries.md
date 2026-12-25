# See what a slow page asks the database

A Laravel page that is slow is most often slow in the database: the same query in a loop, or one
that takes long. Kiln shows both, with the line of your code they come from. It needs no package in
your project.

## In the app

1. Open the site, then **Queries**.
2. Turn on **Record the requests**.
3. Open the slow page in your browser. It shows in the list, with how many queries it ran.
4. Click it. **Worth a look** says what stands out; below are all its queries, the same ones together.
   Click a file name to open it in your editor at that line.
5. Turn recording off when you're done.

## In a terminal

```powershell
kiln record on shop
kiln queries shop
kiln queries shop 36a6bb1e68b6
kiln record off shop
```

The second command lists the newest requests, each with its id. The third shows one of them:

```text
GET /posts/20 answered 200 in 31.8 ms, with 24 queries in 11.12 ms.
  ! The same query ran 20 times (2.4 ms) from app/Http/Controllers/PostController.php:8: load it all before the loop, as with() does for a relation
  20× 2.4 ms  app/Http/Controllers/PostController.php:8
      select "name" from "users" where "id" = ? and "email" != ? limit 1
```

An AI assistant connected to Kiln can read this too, once you have turned recording on. Ask it, for
example, why `/posts` is slow.

## What is kept

- The text of each query, how long it took, and where in your code it came from. **Not the values
  given to it:** they show as `?`. If your code writes a value into the text of a query itself, it is
  there.
- The addresses of other servers your page called, without their query strings.
- It stays in Kiln's folder on this PC. **Clear**, or `kiln record clear shop`, deletes it.

## Good to know

- Only the recorded site is a little slower, by about 2 ms for a page with 20 queries. Your other
  sites aren't touched.
- It sees web requests, not Artisan commands or queue workers.
- For now it works with Laravel. If nothing shows for your Laravel site, see whether it has a
  `.user.ini` that sets `auto_prepend_file`: that one runs instead of Kiln's.
