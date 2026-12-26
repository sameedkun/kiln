import { expect, test, type Page } from "@playwright/test";
import { scan } from "./scan";

// The app's own pages, on the dev harness's made-up projects (dev.html, src/dev/). axe looks at each
// in light and dark, and at the smallest window nothing may run out of the page's side.
const HARNESS = "http://localhost:4174";
test.describe.configure({ timeout: 90_000 });

/** `at` may carry the harness's own switches: "migrate&blank". */
async function open(page: Page, at: string, scenario = "demo") {
  const [name, ...more] = at.split("&");
  await page.goto(`${HARNESS}/dev.html?scenario=${scenario}&dns=on&page=${encodeURIComponent(name)}${more.map((m) => `&${m}`).join("")}`);
  // Vite compiles the app when its first page is asked for.
  await expect(page.locator("main h1")).toBeVisible({ timeout: 60_000 });
  await page.evaluate(() => document.fonts.ready);
}

async function passes(page: Page, what: string) {
  const { violations, unexplained } = await scan(page);
  expect(violations, what).toEqual([]);
  expect(unexplained, what).toEqual([]);
}

/** What runs out of the right side of the page or of an open dialog, or out of its own cell in a list. */
const tooWide = (page: Page) =>
  page.evaluate(() => {
    const said = (el: Element) => el.textContent?.trim().slice(0, 40);
    return [...document.querySelectorAll("main, dialog[open]")].flatMap((box) => {
      const right = box.getBoundingClientRect().right;
      const out = [...box.querySelectorAll("*")].filter((el) => el.getBoundingClientRect().right > right + 1);
      // A chart's last hour stands under the middle of its bar, a little past the edge.
      const cells = [...box.querySelectorAll("li > *:not(figure)")].filter((el) => getComputedStyle(el).overflowX === "visible" && el.clientWidth > 0 && el.scrollWidth > el.clientWidth + 1);
      // The page itself, or a part of it, scrolling sideways (I-159).
      const sideways = [box, ...box.querySelectorAll("*")].filter((el) => /auto|scroll/.test(getComputedStyle(el).overflowX) && el.scrollWidth > el.clientWidth + 1);
      return [...out, ...cells, ...sideways].map(said);
    });
  });

const pages: { at: string; tabs?: string[]; ready: string }[] = [
  { at: "site:shop.test", tabs: ["Overview", "Requests", "Queue", "Commands", "Logs", ".env"], ready: "mysql-9.7" },
  { at: "home", ready: "Everything's running" },
  { at: "sites", ready: "shop.test" },
  { at: "migrate:sites", ready: "Set up 6 in Kiln" },
  { at: "migrate:sites&herd=none", ready: "Go to Sites" },
  { at: "migrate", ready: "Not reachable now" },
  { at: "migrate&blank", ready: "None but Kiln's own" },
  { at: "migrate&copying", ready: "of 4" },
  { at: "migrate&two", ready: "into another of its own" },
  { at: "migrate:from:mysql-8.4&two", ready: "All of them" },
  { at: "services", ready: "mysql-9.7" },
  { at: "service:mysql-9.7", tabs: ["Overview", "Databases", "Snapshots", "Logs", ".env", "Tools"], ready: "Sites that use it" },
  { at: "php", ready: "PHP 8.5.1" },
  { at: "node", ready: "Node 24.11.0" },
  { at: "logs", ready: "shop.test" },
  { at: "history", ready: "Undo" },
  { at: "doctor", ready: "Needs a look" },
  { at: "notifications", ready: "None yet." },
  { at: "settings", tabs: ["General", "Sites", "Data", "AI assistants", "About"], ready: "Set up Kiln" },
];

for (const theme of ["light", "dark"] as const) {
  for (const { at, tabs, ready } of pages) {
    test(`${at}, ${theme}`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: theme, reducedMotion: "reduce" });
      await open(page, at);
      await expect(page.locator("main").getByText(ready).first()).toBeVisible();
      for (const tab of tabs ?? [""]) {
        if (tab) await page.getByRole("tab", { name: tab, exact: true }).click();
        await passes(page, `${at} ${tab}`);
      }
    });
  }
}

// The pages that go on from one step to the next: each step, at the window's usual size and its smallest.
const usual = { width: 1120, height: 720 };
const smallest = { width: 880, height: 560 };
for (const theme of ["light", "dark"] as const) {
  test(`moving databases in, step by step, ${theme}`, async ({ page }) => {
    const step = async (name: string) => {
      for (const size of [usual, smallest]) {
        await page.setViewportSize(size);
        await passes(page, `${name}, ${size.width} wide`);
        expect(await tooWide(page), name).toEqual([]);
      }
    };
    await page.emulateMedia({ colorScheme: theme, reducedMotion: "reduce" });
    await open(page, "migrate");
    await page.getByRole("button", { name: "Connect to MySQL on port 3307" }).click();
    await expect(page.getByRole("dialog", { name: "Connect to a database server" })).toBeVisible();
    await step("connecting");
    await page.getByRole("button", { name: "Connect", exact: true }).click();
    await expect(page.getByRole("button", { name: "Show what will happen" })).toBeVisible();
    await step("choosing");
    await page.getByRole("button", { name: "Show what will happen" }).click();
    await expect(page.getByText("Copied and checked")).toBeVisible();
    await step("the plan");
    await page.getByRole("button", { name: /^Copy \d+ databases$/ }).click();
    await expect(page.getByRole("button", { name: "Copy more…" })).toBeVisible({ timeout: 60_000 });
    await step("the result");
  });

  test(`moving Herd's sites in, to its result, ${theme}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme: theme, reducedMotion: "reduce" });
    // Its download is slow enough to look at.
    await open(page, "migrate:sites&herd=slow");
    await page.getByRole("button", { name: "Set up 6 in Kiln" }).click();
    await expect(page.getByRole("meter")).toBeVisible({ timeout: 30_000 });
    await passes(page, "while it runs");
    await expect(page.getByRole("button", { name: "See what is left in Herd" })).toBeVisible({ timeout: 75_000 });
    for (const size of [usual, smallest]) {
      await page.setViewportSize(size);
      await passes(page, `${size.width} wide`);
      expect(await tooWide(page)).toEqual([]);
    }
  });
}

for (const { at, method, says } of [
  { at: "migrate", method: "jobs.list", says: /Couldn't read whether a copy is running/ },
  { at: "migrate", method: "migrate.scan", says: /Couldn't read the database servers on this PC/ },
  { at: "migrate:sites", method: "jobs.list", says: /Couldn't read whether sites are being moved in/ },
  { at: "migrate:sites", method: "migrate.sites", says: /Couldn't read Herd's sites/ },
]) {
  test(`${at} says that ${method} failed, with a way on`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: "reduce" });
    await open(page, `${at}&fail=${method}`);
    await expect(page.getByText(says)).toBeVisible();
    await expect(page.getByRole("button", { name: "Try again" })).toBeVisible();
    await passes(page, at);
  });
}

// What the window's own parts do in each appearance (ADR 0051 §3).
for (const { theme, solid } of [
  { theme: "light", solid: false },
  { theme: "dark", solid: false },
  { theme: "light", solid: true },
  { theme: "dark", solid: true },
]) {
  test(`the selected page stands out, ${theme}${solid ? ", without transparency" : ""}`, async ({ page }) => {
    const browser = await page.context().newCDPSession(page);
    await browser.send("Emulation.setEmulatedMedia", {
      features: [
        { name: "prefers-color-scheme", value: theme },
        { name: "prefers-reduced-transparency", value: solid ? "reduce" : "no-preference" },
      ],
    });
    await open(page, "home");
    await expect(page.locator("html")).toHaveAttribute("data-theme", theme);
    expect(await page.locator("html").evaluate((el) => el.hasAttribute("data-solid"))).toBe(solid);
    const pill = await page.locator("nav[aria-label=Pages] > span[aria-hidden]").evaluate((el) => getComputedStyle(el).backgroundColor);
    const glass = await page.locator("nav[aria-label=Pages]").evaluate((el) => getComputedStyle(el).backgroundColor);
    expect(pill).not.toBe(glass);
    if (solid) await passes(page, "home");
  });
}

test("scrolled content goes under the page header's glass", async ({ page }) => {
  await page.setViewportSize(smallest);
  await open(page, "site:shop.test");
  await expect(page.locator("main").getByText("mysql-9.7").first()).toBeVisible();
  const header = page.getByRole("heading", { name: "shop.test", level: 1 }).locator("..");
  await expect(header).not.toHaveClass(/\bglass\b/);
  await page.locator("main > div[tabindex='-1']").evaluate((el) => el.scrollTo(0, 200));
  await expect(header).toHaveClass(/\bglass\b/);
});

test("high contrast: no glass, and the selected page and focus still show", async ({ page }) => {
  await page.emulateMedia({ forcedColors: "active" });
  await open(page, "home");
  const nav = page.getByRole("navigation", { name: "Pages" });
  expect(await nav.getByRole("button", { name: "Home" }).evaluate((el) => getComputedStyle(el).outlineStyle)).not.toBe("none");
  expect(await nav.evaluate((el) => getComputedStyle(el).backdropFilter)).toBe("none");
  const sites = nav.getByRole("button", { name: /^Sites/ });
  await sites.focus();
  expect(await sites.evaluate((el) => getComputedStyle(el).outlineStyle)).not.toBe("none");
});

for (const theme of ["light", "dark"] as const) {
  test(`a program of your own, from the form to the question, then changed, ${theme}`, async ({ page }) => {
    const look = async (what: string) => {
      for (const size of [usual, smallest]) {
        await page.setViewportSize(size);
        await passes(page, `${what}, ${size.width} wide`);
        expect(await tooWide(page), what).toEqual([]);
      }
    };
    await page.emulateMedia({ colorScheme: theme, reducedMotion: "reduce" });
    await open(page, "services&own=wrong");
    await page.getByRole("button", { name: "Add a service" }).click();
    await page.getByRole("menuitem", { name: "A program of your own…" }).click();
    const go = page.getByRole("button", { name: "Show what it runs" });
    await expect(go).toBeDisabled();
    // What is wrong is said once its field was left.
    await page.getByLabel("Name", { exact: true }).fill("NATS");
    await page.getByLabel("Program", { exact: true }).fill("broker.exe");
    await page.getByLabel("Port 1", { exact: true }).fill("80");
    await page.getByLabel("Arguments", { exact: true }).click();
    await expect(page.getByText("A number from 1024 to 65535.")).toBeVisible();
    await page.getByText("Web page, stopping, environment").click();
    await look("with mistakes");
    await page.getByLabel("Name", { exact: true }).fill("Message Broker");
    await page.getByRole("button", { name: "Choose…" }).click();
    await page.getByLabel("Arguments", { exact: true }).fill('--listen 127.0.0.1:{port} --title "my broker"');
    await page.getByLabel("Port 1", { exact: true }).fill("4300");
    await go.click();
    await expect(page.getByText("Keep this service?")).toBeVisible();
    await expect(page.getByText('"D:\\Tools\\Odd Things\\broker.exe" --listen 127.0.0.1:{port} --title "my broker"')).toBeVisible();
    await look("the question");
    await page.getByRole("button", { name: "Confirm" }).click();
    // Kept, it is there to be added, and to be changed.
    await expect(page.getByRole("button", { name: "Add Message Broker" })).toBeVisible();
    await expect(page.getByText(/Your own broker isn't offered/)).toBeVisible();
    // Below what the list shows at first, and brought into view.
    await expect(page.getByRole("radio", { name: /^Message Broker/ })).toBeInViewport({ ratio: 1 });
    await look("kept");
    await page.getByRole("button", { name: "Change how Message Broker runs…" }).click();
    await expect(page.getByLabel("Arguments", { exact: true })).toHaveValue('--listen 127.0.0.1:{port} --title "my broker"');
    await page.getByLabel("Port 1", { exact: true }).fill("4301");
    await go.click();
    await expect(page.getByText("main 4301")).toBeVisible();
    await expect(page.getByText("as before").first()).toBeVisible();
    await look("the question about a change");
  });
}

test("adding a service: the list of what Kiln has", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await open(page, "services");
  await page.getByRole("button", { name: "Add a service" }).click();
  await page.getByRole("menuitem", { name: "Add a service…" }).click();
  await expect(page.getByRole("radio", { name: /^PostgreSQL/ })).toBeVisible();
  await passes(page, "the list");
});

test("the set-up: each step passes, and the keyboard can't leave it", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`${HARNESS}/dev.html?scenario=fresh`);
  const setUp = page.getByRole("dialog", { name: "Welcome to Kiln" });
  await expect(setUp).toBeVisible({ timeout: 60_000 });
  await expect(page.getByRole("heading", { name: "Welcome to Kiln" })).toBeFocused();
  await expect(page.getByRole("button", { name: /^Install the web server/ })).toBeVisible();
  // Every stop of Tab, twice round: the set-up's own controls and the window's buttons.
  const outside = new Set<string>();
  for (let i = 0; i < 30; i++) {
    await page.keyboard.press("Tab");
    const at = await page.evaluate(() => (document.activeElement?.closest('[role="dialog"], header') || document.activeElement === document.body ? null : document.activeElement?.outerHTML.slice(0, 120)));
    if (at) outside.add(at);
  }
  expect([...outside]).toEqual([]);
  for (const step of ["Web server and PHP", "HTTPS and names", "Projects", "Terminal and sign-in", "Ready"]) {
    await page.getByRole("button", { name: new RegExp(`${step}$`) }).click();
    const { violations, unexplained } = await scan(page);
    expect(violations, step).toEqual([]);
    expect(unexplained, step).toEqual([]);
  }
});

test("a read that fails says so with a way on, and a page starts at its heading", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await page.goto(`${HARNESS}/dev.html?scenario=demo&dns=on&page=home&fail=sites.list`);
  await expect(page.getByText(/Couldn't read your sites/)).toBeVisible({ timeout: 60_000 });
  await expect(page.getByRole("button", { name: "Try again" })).toBeVisible();
  const { violations, unexplained } = await scan(page);
  expect(violations).toEqual([]);
  expect(unexplained).toEqual([]);

  // By its keys, and by "Go to…", whose dialog must not take focus back.
  await page.keyboard.press("Control+4");
  await expect(page.getByRole("heading", { name: "PHP", level: 1 })).toBeFocused();
  await page.keyboard.press("Control+k");
  await page.keyboard.type("history");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "History", level: 1 })).toBeFocused();
});

for (const { at, tabs, ready } of pages) {
  test(`${at}: nothing runs out of the smallest window`, async ({ page }) => {
    // The window's own minimum (ADR 0051).
    await page.setViewportSize(smallest);
    await open(page, at);
    await expect(page.locator("main").getByText(ready).first()).toBeVisible();
    for (const tab of tabs ?? [""]) {
      if (tab) await page.getByRole("tab", { name: tab, exact: true }).click();
      expect(await tooWide(page), `${at} ${tab}`).toEqual([]);
    }
  });
}
