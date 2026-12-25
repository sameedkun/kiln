import { defineConfig } from "@playwright/test";

// The gallery's screenshot and accessibility checks (ADR 0051 §8), and the real pages' on the
// dev harness (ADR 0103), in Microsoft Edge: the
// same Chromium engine as WebView2, already on Windows, so nothing is downloaded.
export default defineConfig({
  testDir: "e2e",
  fullyParallel: true,
  outputDir: "test-results",
  reporter: [["list"]],
  use: {
    baseURL: "http://localhost:4173",
    channel: "msedge",
    viewport: { width: 1280, height: 900 },
  },
  webServer: [
    { command: "npm run preview", url: "http://localhost:4173", reuseExistingServer: !process.env.CI },
    // dev.html is never built, so Vite serves it as `npm run dev` does, on a port of its own.
    { command: "npx vite --port 4174 --strictPort", url: "http://localhost:4174/dev.html", reuseExistingServer: !process.env.CI },
  ],
});
