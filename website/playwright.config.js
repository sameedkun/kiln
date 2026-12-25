import { defineConfig } from "@playwright/test";

// The built site in a browser the machine already has, so nothing is downloaded: Edge on
// Windows, as the app's gallery, and Chrome on CI's Linux.
const base = `/${(process.env.KILN_DOCS_BASE ?? "").replace(/^\/+|\/+$/g, "")}/`.replace("//", "/");
export default defineConfig({
  testDir: "e2e",
  outputDir: "test-results",
  fullyParallel: true,
  // More of them only wait for each other: axe keeps a processor busy.
  workers: 4,
  timeout: 60_000,
  reporter: [["list"]],
  use: { baseURL: `http://127.0.0.1:4180${base}`, channel: process.platform === "win32" ? "msedge" : "chrome" },
  webServer: { command: "node scripts/serve.mjs", url: `http://127.0.0.1:4180${base}`, reuseExistingServer: !process.env.CI },
});
