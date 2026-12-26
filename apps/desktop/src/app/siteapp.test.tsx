import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Site, SiteApp } from "./api";

// The app of a site that serves itself (ADR 0102), against canned daemon answers.
const jobs: { args: string[]; mode: string }[] = [];
let asks = true;
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (command: string, args: { method?: string; params?: Record<string, unknown> }) => {
    if (command === "pick_folder") return "D:/Code/market";
    if (args?.method === "sites.list") return { parked: [], sites: [], proxies: [], skipped: [], warnings: [] };
    if (args?.method === "jobs.start") {
      jobs.push(args.params as { args: string[]; mode: string });
      return { job: jobs.length };
    }
    if (args?.method === "jobs.get") {
      const preview = jobs[jobs.length - 1].mode === "preview" && asks;
      return {
        running: false,
        finished: { job: jobs.length, ok: !preview, exit: preview ? 3 : 0, needs_confirmation: preview, last: { type: "result" } },
        events: preview
          ? [
              { type: "preview", summary: "Run stock.test in D:/Code/stock", changes: [{ target: "Command", before: null, after: "go run ." }] },
              { type: "confirm", question: "It runs the project's own code. Run it?", with: ["--shown", "ab12"] },
            ]
          : [],
      };
    }
    throw new Error(`no answer for ${args?.method}`);
  }),
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const { ToastProvider } = await import("../components/Toast");
const { ChangeProvider } = await import("./Change");
const { SiteAppRow, appStatus, appText } = await import("./SiteApp");
const { SitesPage, framework } = await import("./SitesPage");

const app = (extra: Partial<SiteApp> = {}): SiteApp => ({
  command: "go run .",
  from_file: false,
  scripts: [],
  env: [],
  problem: null,
  instance: null,
  port: null,
  state: "stopped",
  agreed: false,
  ...extra,
});
const site = { host: "stock.test", driver: "go", framework: "go", framework_version: "1.26.4" } as Site;
const show = (a: SiteApp, reload = () => {}, onLog = (_: string) => {}) =>
  render(
    <ToastProvider>
      <ChangeProvider>
        <ul>
          <SiteAppRow site={site} app={a} reload={reload} onLog={onLog} />
        </ul>
      </ChangeProvider>
    </ToastProvider>,
  );

beforeEach(() => {
  jobs.length = 0;
  asks = true;
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

describe("a site's own app", () => {
  it("shows its command before the first start, and runs nothing on Cancel", async () => {
    show(app());
    expect(screen.getByText("go run .")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Start stock.test" }));
    expect(await screen.findByText("Run stock.test in D:/Code/stock")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(jobs).toEqual([{ args: ["app", "start", "stock.test", "--no-wait"], mode: "preview" }]);
  });

  it("says yes to what was shown, and nothing else", async () => {
    show(app());
    await userEvent.click(screen.getByRole("button", { name: "Start stock.test" }));
    await userEvent.click(await screen.findByRole("button", { name: "Confirm" }));
    await vi.waitFor(() => expect(jobs[1]).toEqual({ args: ["app", "start", "stock.test", "--no-wait", "--shown", "ab12"], mode: "apply" }));
  });

  it("starts one agreed to by the command that runs nothing else", async () => {
    show(app({ instance: "app-stock", agreed: true, port: 7300 }));
    await userEvent.click(screen.getByRole("button", { name: "Start stock.test" }));
    await vi.waitFor(() => expect(jobs).toEqual([{ args: ["service", "start", "app-stock"], mode: "apply" }]));
  });

  it("asks again when its command changed", async () => {
    show(app({ instance: "app-stock", agreed: false }));
    expect(screen.getByText(/changed since you agreed to it/)).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Start stock.test" }));
    await vi.waitFor(() => expect(jobs[0]).toMatchObject({ args: ["app", "start", "stock.test", "--no-wait"], mode: "preview" }));
  });

  it("says why there is nothing to start", () => {
    show(app({ command: null, problem: "Kiln can't tell how to run it: it has several programs.\n\n[app]" }));
    expect(screen.getByText("Kiln can't tell how to run it: it has several programs.")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Start stock.test" })).toHaveProperty("disabled", true);
  });

  it("looks again until it answers, and leads to its log", async () => {
    vi.useFakeTimers();
    const reload = vi.fn();
    const onLog = vi.fn();
    const shown = show(app({ instance: "app-stock", agreed: true, state: "starting", port: 7300 }), reload, onLog);
    vi.advanceTimersByTime(4100);
    expect(reload).toHaveBeenCalledTimes(2);
    shown.unmount();
    vi.advanceTimersByTime(4100);
    expect(reload).toHaveBeenCalledTimes(2);
    vi.useRealTimers();
    show(app({ instance: "app-stock", agreed: true, state: "crashing" }), reload, onLog);
    await userEvent.click(screen.getByRole("button", { name: "More for stock.test's app" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Show its log" }));
    expect(onLog).toHaveBeenCalledWith("service:app-stock");
  });

  it("shows a repository's apps before it links them", async () => {
    render(
      <ToastProvider>
        <ChangeProvider>
          <SitesPage go={() => {}} />
        </ChangeProvider>
      </ToastProvider>,
    );
    await userEvent.click(await screen.findByRole("button", { name: "Add a site" }));
    await userEvent.click(await screen.findByRole("menuitem", { name: "Link a repository's apps…" }));
    await waitFor(() => expect(jobs.at(-1)).toMatchObject({ args: ["link", "--apps", "--path", "D:/Code/market"], mode: "preview" }));
    expect(await screen.findByText("Link the apps in market?")).toBeTruthy();
  });

  it("names every state and framework", () => {
    expect((["running", "starting", "crashing", "down", "stopped"] as const).map((state) => appStatus(app({ state })).state)).toEqual(["running", "busy", "failed", "attention", "stopped"]);
    expect(appText(app({ from_file: true, state: "running", instance: "app-stock", agreed: true }))).toBe("From its kiln.toml. Kiln keeps it running.");
    expect(appText(app())).toMatch(/^Once started/);
    expect(framework(site)).toBe("Go 1.26");
    expect(framework({ ...site, framework: "next", framework_version: null })).toBe("Next.js");
  });
});
