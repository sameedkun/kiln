import { expect, test, type Page } from "@playwright/test";
import { scan } from "./scan";

// The app's own pages, on the dev harness's made-up projects (dev.html, src/dev/): what the
// gallery's mock screens can't tell. axe looks at each in light and dark, and at the smallest
// window nothing may run out of the page's side.
const HARNESS = "http://localhost:4174";
test.describe.configure({ timeout: 90_000 });

async function open(page: Page, at: string, scenario = "demo") {
  await page.goto(`${HARNESS}/dev.html?scenario=${scenario}&dns=on&page=${encodeURIComponent(at)}`);
  // Vite compiles the app when its first page is asked for.
  await expect(page.locator("main h1")).toBeVisible({ timeout: 60_000 });
  await page.evaluate(() => document.fonts.ready);
}

const pages: { at: string; tabs?: string[]; ready: string }[] = [
  { at: "site:shop.test", tabs: ["Overview", "Requests", "Queue", "Commands"], ready: "mysql-9.7" },
  { at: "home", ready: "Everything's running" },
  { at: "sites", ready: "shop.test" },
  { at: "migrate:sites", ready: "Set up 6 in Kiln" },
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
        const { violations, unexplained } = await scan(page);
        expect(violations, `${at} ${tab}`).toEqual([]);
        expect(unexplained, `${at} ${tab}`).toEqual([]);
      }
    });
  }
}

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
    await page.setViewportSize({ width: 880, height: 560 });
    await open(page, at);
    await expect(page.locator("main").getByText(ready).first()).toBeVisible();
    for (const tab of tabs ?? [""]) {
      if (tab) await page.getByRole("tab", { name: tab, exact: true }).click();
      const over = await page.locator("main").evaluate((main) => {
        const right = main.getBoundingClientRect().right;
        // Past the page's side, or what a part of it scrolls sideways for (I-156).
        const past = (el: Element) => el.getBoundingClientRect().right > right + 1 || (/auto|scroll/.test(getComputedStyle(el).overflowX) && el.scrollWidth > el.clientWidth + 1);
        return [...main.querySelectorAll("*")].filter(past).map((el) => el.textContent?.trim().slice(0, 40));
      });
      expect(over, `${at} ${tab}`).toEqual([]);
    }
  });
}
