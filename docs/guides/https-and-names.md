# HTTPS and names

Two things have to happen before `https://shop.test` opens without a warning. Your PC has to know that
the name is on this PC, and your browser has to trust the certificate. The [first run](first-run.md) sets
up both.

## Names

`.test` is set aside for testing: nobody can register such a name on the internet. Kiln has two ways to
make those names work on your PC.

| Way | How it works | What it asks |
|---|---|---|
| **Kiln answers them** (better) | One rule tells Windows to ask Kiln about every `.test` name, also ones you add later | One administrator prompt, once |
| **The hosts file** | Kiln writes each site's name in it | One administrator prompt each time names change |

```powershell
kiln dns on
```

Kiln checks that it works, and puts everything back if it doesn't. In the app: **Settings → Sites**.
`kiln dns off` takes the rule out, and `kiln hosts sync` writes the names in the hosts file instead.

With the rule on, Kiln's background program has to be running for a new name to open. Turn on **Start
Kiln when I sign in** in **Settings → General**, and it will be.

Only names under `.test` go to Kiln. Everything else on your PC resolves as before.

## HTTPS

```powershell
kiln ca init
kiln ca trust
kiln secure shop
```

The first makes a certificate authority of your own. The second tells Windows to trust it for your
account, and Windows asks you to confirm. Both are needed once. The third turns HTTPS on for a site;
plain HTTP then leads there. In the app it is the HTTPS switch on the site's page.

If a Laravel project's `.env` has an `APP_URL` with the site's own name, Kiln changes it to `https` too. `kiln undo`
takes that back.

### What this authority can do

A certificate authority that your browser trusts is a serious thing, so Kiln's is kept small:

- **It can only vouch for `.test` names.** A certificate it made for a real website would be refused.
- **It was made on your PC,** and is trusted by your Windows account only.
- **Its key is encrypted for your account.** The web server never gets it. It works with a
  second certificate that lasts 30 days, which Kiln renews.

[Uninstalling](uninstalling.md) everything takes it out of Windows' list again, and so does undoing it in **History**.

### Firefox

If Firefox warns, open `about:config` and set `security.enterprise_roots.enabled` to `true`. It then
uses Windows' list of authorities.

### Your own code calling an HTTPS site

Kiln makes Windows trust its certificates, and browsers follow Windows. Programs with a list of their
own, such as Node, may still refuse `https://shop.test`. Kiln doesn't set those up.

## Ports

Kiln uses ports 80 and 443. When another program has one, Kiln takes the next free one of its list and
says which program it was. To choose ports yourself, use **Settings → Sites**, or:

```powershell
kiln web stop
kiln web start --http-port 8080 --https-port 8443
```

A port you chose is kept, also when it is busy: Kiln then says what is in the way. Starting it with
`--auto-ports` lets Kiln pick again.

## Another ending than .test

`kiln ca init --tld internal` uses `.internal` names. `example` and `invalid` can be chosen too. No others: they could
belong to someone on the internet. Choose before you make the authority. Changing it later means
uninstalling Kiln's set-up and starting again.
