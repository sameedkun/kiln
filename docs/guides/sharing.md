# Share a site

By default, only your PC can open your sites. There are two ways to let others in, both on the site's
page under **Sharing**.

## With anyone, through a public address

**Share…**, or:

```powershell
kiln share shop
```

The site gets an address like `https://….trycloudflare.com` that works from anywhere. It goes through
Cloudflare's free quick tunnels and needs no account.

> **Anyone with the address can open the site** until you stop. If the site shows errors in detail or has a
> login with an easy password, they see that too.

- A new address usually works within a minute. Sometimes Cloudflare takes several.
- The address is random, and a new one each time.
- Some sites make links from `APP_URL`. Those links still say `shop.test`, and don't work for the other
  person.

To stop, press **Stop sharing**, or:

```powershell
kiln share shop --stop
```

## With phones and PCs on your network

**Share on the network…**, or:

```powershell
kiln share shop --lan
```

Kiln gives an address with this PC's number and a port, such as `http://192.168.1.20:8101`. It is plain
HTTP. Windows may ask whether Kiln's web server may use the network: allow it on private networks.

Only this one site is shared, until you stop:

```powershell
kiln share shop --lan --stop
```

Don't do this on a network you don't trust, such as a café's.

## Other tunnels

If you already use ngrok or something like it, point it at Kiln's web server and give it the site's name as the host:

```powershell
ngrok http --host-header=shop.test 80
```

Use the port your sites are on. Kiln doesn't install ngrok, and this isn't part of its tests.
