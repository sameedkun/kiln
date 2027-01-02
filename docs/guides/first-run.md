# First run

Kiln opens on a short set-up. Each step says what it will change and waits for you. Sites need the first
one, and the rest can wait: **Settings → General → Set up Kiln** opens it again.

![The set-up's first step, where you choose a PHP version](../images/onboarding.png)

| Step | What happens | What Windows asks |
|---|---|---|
| Web server and PHP | Installs Caddy and the PHP version you pick, and Composer if you like. They run as you, not as an administrator | Nothing |
| HTTPS and names: **Trusted HTTPS** | Makes Kiln's certificate authority, and trusts it for your account | A security prompt. Check that it says **Kiln**, then Yes |
| HTTPS and names: **Every .test name** | Lets Kiln answer every `.test` name on this PC | One administrator prompt |
| Projects | Parks a folder of projects, or links one | Nothing |
| Terminal and sign-in | Puts `php`, `composer`, `node` and `npm` on your PATH, and starts Kiln in the tray when you sign in | Nothing |

Then open one of your sites from **Sites**.

## The same in a terminal

The installer puts `kiln` on your PATH. Open a new terminal, and:

```powershell
kiln web install
kiln php install 8.4
kiln composer install
kiln ca init
kiln ca trust
kiln web start
kiln dns on
kiln park D:\Code
kiln shims install
kiln app enable
```

Leave out what you don't want. `kiln setup` lists what is set up and what isn't, and changes nothing.

## Your first site

If you parked `D:\Code`, the project in `D:\Code\shop` is at `http://shop.test`. For HTTPS, turn on the
switch on its page, or:

```powershell
kiln secure shop
```

Nothing to serve yet? This makes a Laravel project in the current folder and serves it:

```powershell
kiln new shop --secure
```

## The address has a port in it

If another program has port 80, Kiln uses the first free one of 8080, 8000, 8081 and 8888, and the
address becomes `http://shop.test:8080`. For HTTPS it is 8443 in place of 443. **Doctor** names the
program that has the port. Quit it, then run `kiln web restart` to get the plain address.

## The tray

![Kiln's small tray window, with sites and services](../images/tray.png)

Click Kiln's tray icon for the main window. Right-click it for a small one with your sites and
services.

- **Closing the window** leaves Kiln in the tray.
- **Quit** closes the app only. Your sites and services keep running.
- **To stop everything,** run `kiln shutdown`. Opening Kiln starts your sites again, and `kiln services resume` your
  services.
