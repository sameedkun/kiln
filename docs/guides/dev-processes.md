# Workers, Vite and Stripe

A Laravel project often needs programs running beside it. A site's page lists them under **Dev
processes**, each with a Start button. Kiln keeps the ones you start running, and brings them back after
a restart until you stop them. It never starts one by itself the first time.

| Process | What it runs |
|---|---|
| Queue worker | `php artisan queue:listen`, which picks up changed code. Up to eight per site |
| Scheduler | `php artisan schedule:work` |
| Vite | The project's own Vite, with hot reload |
| Dumps | A collector for [`dump()`](debugging.md#dumps) |
| Stripe webhooks | `stripe listen`, sending test events to the site |

They use the PHP or Node version of the project. Each has its log in the site's **Logs** tab.

In a terminal they are services with a project:

```powershell
kiln service add queue --project D:\Code\shop
kiln service stop queue-shop
kiln service remove queue-shop
```

The kinds are `queue`, `scheduler`, `vite`, `dumps`, `stripe` and `reverb`.

## Vite

Run `npm install` in the project first. Kiln runs Vite directly, not your `dev` script, so anything else
that script starts isn't started. A page without styles usually means that Vite isn't running. If you don't need hot
reload, `npm run build` is enough.

## Reverb

Laravel's WebSocket server. It is on the **Services** page, under **Add a service**. The project needs
`laravel/reverb` from Composer.

## Stripe webhooks

It needs `STRIPE_SECRET` (a test key) and `APP_URL` in the site's `.env`. You don't log in to Stripe.

1. Start **Stripe webhooks** on the site's page. Kiln downloads Stripe's command-line program.
2. Open its log and copy the signing secret, which starts with `whsec_`.
3. Put it in the site's `.env` as `STRIPE_WEBHOOK_SECRET`.

Events go to `/stripe/webhook` on the site, where Laravel Cashier expects them. Another path can't be
chosen yet. Kiln's tests start Stripe's program, but have no Stripe account to send an event from.
