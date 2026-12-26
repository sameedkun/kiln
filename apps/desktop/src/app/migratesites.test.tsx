import { act, cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { HerdItem, HerdPlan, JobEvent } from "./api";

// Herd's sites into Kiln (ADR 0101): the plan with its ticks, one job, and how each ended.
const answers: Record<string, (args: Record<string, unknown>) => unknown> = {};
const asked: { key: string; args: Record<string, unknown> }[] = [];
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (command: string, args: Record<string, unknown>) => {
    const key = command === "api" ? (args.method as string) : command;
    const params = command === "api" ? ((args.params as Record<string, unknown>) ?? {}) : args;
    asked.push({ key, args: params });
    const answer = answers[key];
    if (!answer) throw new Error(`no answer for ${key}`);
    return answer(params);
  }),
}));
const handlers = new Map<string, Set<(e: { payload: unknown }) => void>>();
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (name: string, h: (e: { payload: unknown }) => void) => {
    const all = handlers.get(name) ?? new Set();
    handlers.set(name, all.add(h));
    return () => all.delete(h);
  }),
}));
const send = (method: string, params: unknown) => act(async () => handlers.get("kiln-event")?.forEach((h) => h({ payload: { method, params } })));

const { ToastProvider } = await import("../components/Toast");
const { ChangeProvider } = await import("./Change");
const { canCome, importArgs, importVerdict, isImport, MigrateSitesPage, news } = await import("./MigrateSites");
const { Onboarding, steps } = await import("./Onboarding");

const shell = (page: ReactNode) =>
  render(
    <ToastProvider>
      <ChangeProvider>{page}</ChangeProvider>
    </ToastProvider>,
  );
const item = (kind: HerdItem["kind"], id: string, more: Partial<HerdItem> = {}): HerdItem => ({
  id,
  kind,
  folder: null,
  target: null,
  names: [],
  https: false,
  php: null,
  lacks_php: null,
  https_waits: false,
  state: "ready",
  does: [],
  notes: [],
  why: [],
  ...more,
});
const code = item("folder", "D:\\Code", { names: ["blog.test", "shop.test"] });
const shop = item("site", "shop.test", { names: ["api.shop.test"], https: true });
const old = item("site", "old.test", { state: "have", lacks_php: "7.4" });
const vite = item("proxy", "vite.test", { target: "http://localhost:5173" });
const gone = item("site", "gone.test", { state: "blocked", why: ["its folder is gone"] });
const plan = (more: Partial<HerdPlan> = {}): HerdPlan => ({ herd: { folder: "C:\\herd", tld: "test" }, items: [code, shop, old, vite, gone], can_undo: false, notes: [], php_missing: ["7.4"], https_waits: false, ...more });
const setup = (missing: string[] = []) => ({ ready: true, web: { installed: true, running: true }, php: { versions: ["8.5"], default: "8.5" }, composer: true, node: 1, ca: { exists: true, trusted: true }, hosts: { sites: 0, missing }, shims_on_path: true, login_item: "app" });
let started = 0;
const record = (events: JobEvent[] = [], finished: unknown = null) => ({ job: 7, args: ["migrate", "sites", "--", "shop.test"], mode: "apply" as const, started: `2026-12-26 10:00:${started}`, running: !finished, finished, events });
const commands = () => asked.filter((a) => a.key === "jobs.start").map((a) => a.args);

beforeEach(() => {
  for (const key of Object.keys(answers)) delete answers[key];
  asked.length = 0;
  handlers.clear();
  started += 1;
  answers["jobs.list"] = () => [];
  answers["migrate.sites"] = () => plan();
  answers["setup.status"] = () => setup();
});
afterEach(cleanup);

describe("when kilnd can't say", () => {
  it("doesn't begin as if nothing was being moved, and asks again", async () => {
    answers["jobs.list"] = () => {
      throw new Error("the pipe is busy");
    };
    shell(<MigrateSitesPage go={() => {}} />);
    expect((await screen.findByRole("alert")).textContent).toContain("Couldn't read whether sites are being moved in: the pipe is busy");
    expect(asked.some((a) => a.key === "migrate.sites")).toBe(false);
    answers["jobs.list"] = () => [];
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(await screen.findByRole("button", { name: /^Set up \d+ in Kiln$/ })).toBeTruthy();
  });
});

describe("an import's words", () => {
  it("names what was ticked, and installs PHP only for a site that lacks it", () => {
    expect(importArgs([code, shop], true, false)).toEqual(["migrate", "sites", "--", "D:\\Code", "shop.test"]);
    expect(importArgs([shop, old], true, false)).toEqual(["migrate", "sites", "--install-php", "--", "shop.test", "old.test"]);
    expect(importArgs([shop, old], false, false)).toEqual(["migrate", "sites", "--", "shop.test", "old.test"]);
    // Everything ticked is everything: what can't come isn't asked for by name.
    expect(importArgs([code, shop, old], true, true)).toEqual(["migrate", "sites", "--install-php"]);
    expect([canCome(old, true), canCome(old, false), canCome(gone, true)]).toEqual([true, false, false]);
  });

  it("tells an import from a preview, a copy of databases and taking it back", () => {
    const job = (args: string[], mode: "apply" | "preview" = "apply") => isImport({ ...record(), args, mode, finished: null });
    expect(job(["migrate", "sites", "--", "a"])).toBe(true);
    expect([job(["migrate", "sites", "--undo"]), job(["migrate", "sites"], "preview"), job(["migrate", "databases", "a", "b"])]).toEqual([false, false, false]);
  });

  it("tells what the page didn't say yet", () => {
    const noted = { ...shop, notes: ["known"] };
    expect(news(plan({ items: [noted, vite], notes: ["true of all"] }), plan({ items: [noted], notes: ["true of all"] }))).toEqual([]);
    const then = plan({ items: [{ ...shop, notes: ["fix.test goes"] }, { ...vite, state: "blocked", why: ["taken"] }, item("site", "late.test")], notes: ["admin.test goes"] });
    expect(news(plan({ items: [noted, vite] }), then)).toEqual(["fix.test goes", "vite.test can't come over: taken", "late.test is new in Herd", "admin.test goes"]);
  });

  it("counts only what is all there", () => {
    expect(importVerdict([{ ...shop, state: "done" }])).toBe("shop.test is in Kiln");
    expect(importVerdict([{ ...shop, state: "done" }, { ...vite, state: "done" }])).toBe("All 2 are in Kiln");
    expect(importVerdict([{ ...shop, state: "done" }, { ...vite, state: "failed" }, gone])).toBe("1 in Kiln · 2 not, or not all of it");
    expect(importVerdict([gone])).toBe("Nothing was brought over");
  });
});

describe("Move sites in from Herd", () => {
  it("shows the plan, brings only what is ticked, and says what can't come", async () => {
    // A look first, at just what is ticked: the first time it says something the page didn't.
    let more = ["shop-fix.test stops being a site in Kiln"];
    const looks = () => ({ running: false, events: [], finished: { job: 6, ok: false, exit: 3, needs_confirmation: true, last: { type: "result", data: plan({ items: [shop, vite], notes: more }) } } });
    answers["jobs.start"] = ({ mode }) => ({ job: mode === "preview" ? 6 : 7 });
    answers["jobs.get"] = ({ job }) => (job === 6 ? looks() : record());
    shell(<MigrateSitesPage go={() => {}} />);
    const sites = await screen.findByRole("region", { name: "Sites with settings of their own" });
    expect(within(sites).getByText("also api.shop.test")).toBeTruthy();
    expect(within(sites).getByText("HTTPS")).toBeTruthy();
    expect(within(sites).getByText("PHP 7.4")).toBeTruthy();
    expect(within(screen.getByRole("region", { name: "Can't be brought over" })).getByText("Its folder is gone")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Take back what came over…" })).toBeNull();

    // Without its PHP there is nothing to do for old.test: it moves out of the list.
    await userEvent.click(screen.getByRole("checkbox", { name: /Install PHP 7.4 first/ }));
    expect(screen.queryByRole("checkbox", { name: "old.test" })).toBeNull();
    await userEvent.click(screen.getByRole("checkbox", { name: "D:\\Code" }));
    await userEvent.click(screen.getByRole("button", { name: "Set up 2 in Kiln" }));
    const args = ["migrate", "sites", "--", "shop.test", "vite.test"];
    const dialog = await screen.findByRole("dialog", { name: "This changes something else too" });
    expect(within(dialog).getByText("shop-fix.test stops being a site in Kiln")).toBeTruthy();
    expect(commands()).toEqual([{ args, mode: "preview" }]);
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    more = [];
    await userEvent.click(screen.getByRole("button", { name: "Set up 2 in Kiln" }));
    expect(commands().slice(1)).toEqual([{ args, mode: "preview" }, { args, mode: "apply" }]);
    expect(await screen.findByText("Setting them up…")).toBeTruthy();
  });

  it("finds an import that ended while the user was elsewhere, and what is left to do", async () => {
    const report = { items: [{ ...shop, state: "done", does: ["HTTPS"] }, { ...old, state: "failed", partly: true, why: ["PHP 7.4 isn't installed"] }], names_missing: ["shop.test", "old.test"], https_waits: false, address: "https://shop.test:8443/" };
    answers["jobs.list"] = () => [{ ...record(), running: false, events: undefined }];
    answers["jobs.get"] = () => record([], { job: 7, ok: false, exit: 1, needs_confirmation: false, last: { type: "error", message: "1 not brought over", data: report } });
    answers["setup.status"] = () => setup(["shop.test", "other.test"]);
    shell(<MigrateSitesPage go={() => {}} />);
    expect(await screen.findByRole("heading", { name: "1 in Kiln · 1 not, or not all of it" })).toBeTruthy();
    expect(screen.getByText("Not all of it")).toBeTruthy();
    expect(screen.getByText("PHP 7.4 isn't installed")).toBeTruthy();
    expect(screen.getByText("https://shop.test:8443/")).toBeTruthy();
    expect(await screen.findByRole("heading", { name: "Browsers can't find shop.test yet" })).toBeTruthy();
    // Done with it: the plan again, and it stays so.
    await userEvent.click(screen.getByRole("button", { name: "See what is left in Herd" }));
    expect(await screen.findByRole("region", { name: "Proxies" })).toBeTruthy();
    cleanup();
    shell(<MigrateSitesPage go={() => {}} />);
    expect(await screen.findByRole("region", { name: "Proxies" })).toBeTruthy();
  });

  it("says how it ended when the plan it was started from was no longer true", async () => {
    // The command had nothing to do: it was brought over in a terminal, or the name was taken.
    answers["jobs.list"] = () => [{ ...record(), running: false, events: undefined }];
    answers["jobs.get"] = () => record([], { job: 7, ok: true, exit: 0, needs_confirmation: false, last: { type: "result", data: { items: [{ ...shop, state: "have" }] } } });
    shell(<MigrateSitesPage go={() => {}} />);
    expect(await screen.findByRole("heading", { name: "shop.test is in Kiln" })).toBeTruthy();
    expect(screen.getByText("In Kiln")).toBeTruthy();
  });

  it("follows a running import, and doesn't guess when Kiln's daemon was started again", async () => {
    answers["jobs.list"] = () => [{ ...record(), events: undefined }];
    answers["jobs.get"] = () => record([{ type: "progress", label: "Downloading php-7.4.zip", done: 1_048_576, total: 2_097_152 }]);
    shell(<MigrateSitesPage go={() => {}} />);
    expect(await screen.findByRole("meter")).toBeTruthy();
    await send("job.event", { job: 7, event: { type: "item", item: { ...shop, state: "done" } } });
    expect(screen.getByText("In Kiln")).toBeTruthy();
    cleanup();

    answers["jobs.get"] = () => {
      throw new Error("no job 7");
    };
    shell(<MigrateSitesPage go={() => {}} />);
    expect(await screen.findByRole("heading", { name: "Kiln can't say how this ended" })).toBeTruthy();
  });

  it("offers certificates first, taking it back, and says when Herd isn't here", async () => {
    answers["migrate.sites"] = () => plan({ https_waits: true, can_undo: true });
    answers["jobs.start"] = () => ({ job: 9 });
    answers["jobs.get"] = () => ({ running: false, events: [], finished: { job: 9, ok: true, exit: 0, needs_confirmation: false, last: { type: "result" } } });
    shell(<MigrateSitesPage go={() => {}} />);
    await userEvent.click(await screen.findByRole("button", { name: "Take back what came over…" }));
    expect(commands()).toEqual([{ args: ["migrate", "sites", "--undo"], mode: "preview" }]);
    await userEvent.click(screen.getByRole("button", { name: "Set up HTTPS…" }));
    expect(commands()[1]).toEqual({ args: ["ca", "init"], mode: "apply" });
    cleanup();

    answers["migrate.sites"] = () => ({ herd: null, items: [], can_undo: false });
    shell(<MigrateSitesPage go={() => {}} />);
    expect(await screen.findByText(/Laravel Herd isn't on this PC/)).toBeTruthy();
  });
});

describe("onboarding's Projects step", () => {
  const open = async (onMigrate = vi.fn()) => {
    shell(<Onboarding onClose={() => {}} onMigrate={onMigrate} />);
    await userEvent.click(screen.getByRole("button", { name: new RegExp(`${steps.find((s) => s.id === "projects")!.title}$`) }));
    await screen.findByRole("button", { name: "Move databases in…" });
    return onMigrate;
  };
  it("offers Herd's sites when it has some, and nothing when it isn't there", async () => {
    const onMigrate = await open();
    await userEvent.click(await screen.findByRole("button", { name: "Look at Herd's sites…" }));
    expect(onMigrate).toHaveBeenCalledWith("sites");
    cleanup();
    answers["migrate.sites"] = () => ({ herd: null, items: [], can_undo: false });
    await open();
    expect(screen.queryByRole("button", { name: "Look at Herd's sites…" })).toBeNull();
  });
});
