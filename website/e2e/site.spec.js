import { readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";

// Every page of the built site: axe finds no accessibility violations in light and dark, on a
// desktop's width and a phone's; nothing is asked of another host; nothing is wider than the
// screen. Then what the scripts do, by keyboard.

const site = fileURLToPath(new URL("../_site", import.meta.url));
const pages = ["", "404.html", ...readdirSync(site, { withFileTypes: true })
  .filter((entry) => entry.isDirectory() && !["assets", "images", "pagefind"].includes(entry.name))
  .map((entry) => `${entry.name}/`)];
const looks = [
  { name: "light", colorScheme: "light", viewport: { width: 1360, height: 900 } },
  // The same pages in other colours and another width: only what these change is looked at again.
  { name: "dark", colorScheme: "dark", viewport: { width: 1360, height: 900 }, only: ["color-contrast"] },
  { name: "phone", colorScheme: "light", viewport: { width: 375, height: 812 }, only: ["target-size", "scrollable-region-focusable", "aria-hidden-focus", "nested-interactive"] },
];

/**
 * What axe finds, and any text whose contrast it couldn't measure: here nothing is see-through.
 * But for what is scrolled out of sight, such as the top of the sidebar: other pages show it.
 */
async function scan(page, { only } = {}) {
  const axe = new AxeBuilder({ page });
  const result = await (only ? axe.withRules(only) : axe.withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"])).analyze();
  const said = (rules) => rules.map((rule) => `${rule.id}: ${rule.nodes.map((node) => node.target.join(" ")).join(", ")}`);
  const unmeasured = result.incomplete.filter((rule) => rule.id === "color-contrast")
    .map((rule) => ({ ...rule, nodes: rule.nodes.filter((node) => !node.any.some((check) => check.data?.messageKey === "elmPartiallyObscured")) }))
    .filter((rule) => rule.nodes.length);
  return [...said(result.violations), ...said(unmeasured)];
}

for (const look of looks) {
  test.describe(look.name, () => {
    test.use({ colorScheme: look.colorScheme, viewport: look.viewport, contextOptions: { reducedMotion: "reduce" } });
    for (const path of pages) {
      test(path || "front page", async ({ page, baseURL }) => {
        const problems = [];
        page.on("request", (request) => { if (new URL(request.url()).origin !== new URL(baseURL).origin && !/^(data|blob):/.test(request.url())) problems.push(`asks ${request.url()}`); });
        page.on("console", (message) => { if (["error", "warning"].includes(message.type()) ) problems.push(message.text()); });
        page.on("pageerror", (error) => problems.push(String(error)));
        await page.goto(path);
        await page.evaluate(() => document.fonts.ready);
        await expect(page.locator("html")).toHaveAttribute("data-theme", look.colorScheme);
        expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth), "wider than the screen").toBeLessThanOrEqual(0);
        expect(await scan(page, look)).toEqual([]);
        expect(problems).toEqual([]);
      });
    }
  });
}

test("search finds a guide and opens it, by keyboard", async ({ page }) => {
  await page.goto("introduction/");
  await page.keyboard.press("Control+k");
  const dialog = page.getByRole("dialog", { name: "Search the guides" });
  await expect(dialog.getByRole("searchbox")).toBeFocused();
  await page.keyboard.type("snapshot");
  await expect(dialog.getByRole("status")).toHaveText(/\d+ places?/);
  await expect(dialog.getByRole("link", { name: /Snapshots and dumps/ }).first()).toBeVisible();
  expect(await scan(page)).toEqual([]);
  await page.keyboard.press("ArrowDown");
  await expect(dialog.getByRole("link").first()).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page).not.toHaveURL(/introduction/);
  await expect(dialog).toBeHidden();
});

test("search says when it finds nothing, and Escape closes it", async ({ page }) => {
  await page.goto("");
  await page.getByRole("button", { name: /^Search/ }).click();
  await page.keyboard.type("qwertzuiop");
  await expect(page.getByRole("status")).toContainText("Nothing about");
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toBeHidden();
  await expect(page.getByRole("button", { name: /^Search/ })).toBeFocused();
});

test("a link to a heading shows it under the bar at once, also on the longest page", async ({ page }) => {
  await page.goto("commands/#kiln-service-add");
  const heading = await page.locator("#kiln-service-add").boundingBox();
  const bar = await page.locator(".top").boundingBox();
  expect(bar.y).toBe(0);
  expect(heading.y).toBeGreaterThanOrEqual(bar.height);
  expect(heading.y).toBeLessThan(200);
});

test("the chosen theme stays on the next page", async ({ page }) => {
  await page.goto("introduction/");
  await page.getByRole("button", { name: "Use the dark theme" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await page.getByRole("link", { name: "What you need", exact: true }).first().click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("What you need");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
});

test("a command is copied as it is written", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await page.goto("services/");
  await page.getByRole("button", { name: "Copy" }).first().click();
  await expect(page.getByRole("button", { name: "Copied" })).toBeVisible();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe("kiln service add mysql");
});

test("on a phone, the pages open and close by keyboard", async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 812 });
  await page.goto("sites/");
  const menu = page.getByRole("button", { name: "Pages" });
  const pages = page.getByRole("navigation", { name: "Guides" });
  await expect(pages).toBeHidden();
  await menu.press("Enter");
  await expect(pages).toBeVisible();
  expect(await scan(page)).toEqual([]);
  await page.keyboard.press("Escape");
  await expect(pages).toBeHidden();
  await expect(menu).toBeFocused();
});

test("the first Tab leads past the menus to the text", async ({ page }) => {
  await page.goto("php/");
  await page.keyboard.press("Tab");
  await expect(page.getByRole("link", { name: "Skip to the text" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.locator("main")).toBeFocused();
});

test("without scripts, the pages and their list are there", async ({ browser, baseURL }) => {
  const context = await browser.newContext({ javaScriptEnabled: false, viewport: { width: 375, height: 812 }, baseURL });
  const page = await context.newPage();
  await page.goto("sites/");
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Sites and domains");
  await expect(page.getByRole("navigation", { name: "Guides" })).toBeVisible();
  await context.close();
});
