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

const pages: { at: string; tabs?: string[]; ready: string }[] = [{ at: "site:shop.test", tabs: ["Overview", "Requests"], ready: "mysql-9.7" }];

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

test("nothing runs out of the smallest window", async ({ page }) => {
  // The window's own minimum (ADR 0051).
  await page.setViewportSize({ width: 880, height: 560 });
  for (const { at, tabs, ready } of pages) {
    await open(page, at);
    await expect(page.locator("main").getByText(ready).first()).toBeVisible();
    for (const tab of tabs ?? [""]) {
      if (tab) await page.getByRole("tab", { name: tab, exact: true }).click();
      const over = await page.locator("main").evaluate((main) => {
        const right = main.getBoundingClientRect().right;
        return [...main.querySelectorAll("*")].filter((el) => el.getBoundingClientRect().right > right + 1).map((el) => el.textContent?.trim().slice(0, 40));
      });
      expect(over, `${at} ${tab}`).toEqual([]);
    }
  }
});
