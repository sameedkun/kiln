// The README's screenshots (docs/images): the real app's pages in Edge, with the dev harness's
// made-up projects (dev.html?scenario=demo). `npm run screenshots` takes them all again.
import { chromium } from "@playwright/test";
import { mkdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";

const out = fileURLToPath(new URL("../../../docs/images/", import.meta.url));
mkdirSync(out, { recursive: true });
const only = process.argv.slice(2);

const server = await createServer({ root: fileURLToPath(new URL("..", import.meta.url)), server: { port: 1430, strictPort: true }, logLevel: "error" });
await server.listen();
const browser = await chromium.launch({ channel: "msedge" });

/** One picture: the page it opens on, and what to do there first. */
async function shot(name, { page: at = "home", scenario = "demo", dns = true, hash = "", scheme = "dark", size = { width: 1180, height: 760 }, before, clip, hover } = {}) {
  if (only.length && !only.includes(name)) return;
  const page = await browser.newPage({ viewport: size, deviceScaleFactor: 1.5, colorScheme: scheme, reducedMotion: "reduce" });
  page.setDefaultTimeout(8000);
  await page.goto(`http://localhost:1430/dev.html?scenario=${scenario}${dns ? "&dns=on" : ""}&page=${encodeURIComponent(at)}${hash}`);
  await page.locator("#root *").first().waitFor({ timeout: 30_000 });
  await page.evaluate(() => document.fonts.ready);
  await page.waitForTimeout(900);
  await before?.(page);
  // No hover left on whatever was clicked last, unless the picture is of one.
  await (hover ? page.locator(hover).first().hover() : page.mouse.move(0, 0));
  await page.waitForTimeout(400);
  await (clip ? page.locator(clip).first() : page).screenshot({ path: `${out}${name}.png` });
  console.log(`${name}.png`);
  await page.close();
}

const button = (page, name) => page.getByRole("button", { name, exact: true });
const tab = (page, name) => page.getByRole("tab", { name, exact: true });

try {
  // The first one warms Vite up; the rest run side by side, each in a page of its own.
  await shot("home");
  await Promise.all([
    shot("home-light", { scheme: "light" }),
    shot("site", { page: "site:shop.test" }),
    shot("services", { page: "services" }),
    shot("own-service", {
      page: "services",
      clip: "dialog[open]",
      before: async (page) => {
        await button(page, "Add a service").click();
        await page.getByRole("menuitem", { name: "A program of your own…" }).click();
        await page.getByLabel("Name", { exact: true }).fill("NATS");
        await page.getByLabel("Program", { exact: true }).fill("D:\\Tools\\nats-server.exe");
        await page.getByLabel("Arguments", { exact: true }).fill("--addr 127.0.0.1 --port {port} --store_dir {data} --jetstream");
        await page.getByLabel("Port 1", { exact: true }).fill("4222");
        await page.getByLabel("For a site's .env (optional)", { exact: true }).fill("NATS_URL=nats://127.0.0.1:{port}");
      },
    }),
    shot("php", { page: "php" }),
    shot("history", { page: "history", hover: "li:has-text('CACHE_STORE')" }),
    shot("logs", { page: "site:shop.test", before: (page) => tab(page, "Logs").click() }),
    shot("onboarding", { scenario: "fresh", dns: false }),
    shot("tray", { hash: "#tray", size: { width: 340, height: 640 }, clip: "#root > div" }),
    // The dialog Kiln shows before it changes a .env.
    shot("preview", {
      page: "site:api.test",
      before: async (page) => {
        await button(page, "Use a service…").click();
        await page.getByLabel("Service", { exact: true }).selectOption("redis-8.10");
        await button(page, "Next").click();
        await page.getByLabel("Sessions", { exact: true }).click();
        await button(page, "Show the changes").click();
        await button(page, "Confirm").waitFor();
      },
    }),
  ]);
} finally {
  await browser.close();
  await server.close();
}
