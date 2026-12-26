import { expect, test } from "@playwright/test";
import { scan } from "./scan";

// The app's components side by side, each state beside the others, in every appearance (ADR 0051
// §8): axe finds no accessibility violations, and screenshots are kept for review. The pages made of
// them are checked in pages.spec.ts. Text contrast on glass is measured by src/styles/contrast.test.ts,
// because axe can't measure text on translucent layers: it files those under "incomplete", which is
// allowed here only for that reason.

const modes = [
  { name: "light", query: "?theme=light" },
  { name: "dark", query: "?theme=dark" },
  { name: "light-solid", query: "?theme=light&solid" },
  { name: "dark-solid", query: "?theme=dark&solid" },
];

for (const mode of modes) {
  test(`gallery, ${mode.name}`, async ({ page }, info) => {
    await page.goto(`/gallery.html${mode.query}`);
    await expect(page.getByRole("heading", { name: "Components", level: 2 })).toBeVisible();
    await page.evaluate(() => document.fonts.ready);
    const { violations, unexplained } = await scan(page);
    expect(violations).toEqual([]);
    expect(unexplained).toEqual([]);
    for (const shown of ["Tray popup (right-click on the tray icon)", "Components"]) {
      await page.locator(`[data-shown="${shown}"]`).screenshot({ path: info.outputPath(`${mode.name}-${shown.split(" ")[0].toLowerCase()}.png`) });
    }
  });
}

test("the dialog, menu and toast pass too, open", async ({ page }) => {
  await page.goto("/gallery.html?theme=dark");
  await page.getByRole("button", { name: "Unlink shop.test…" }).click();
  await expect(page.getByRole("dialog", { name: "Unlink shop.test?" })).toBeVisible();
  let found = await scan(page);
  expect(found.violations).toEqual([]);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog", { name: "Unlink shop.test?" })).toHaveCount(0);

  await page.getByRole("button", { name: "More for shop.test" }).click();
  await expect(page.getByRole("menu")).toBeVisible();
  found = await scan(page);
  expect(found.violations).toEqual([]);
  await page.keyboard.press("Escape");

  await page.getByRole("button", { name: "Show a toast" }).click();
  await expect(page.getByRole("status").filter({ hasText: "shop.test uses redis-8.10" })).toBeVisible();
  found = await scan(page);
  expect(found.violations).toEqual([]);
});
