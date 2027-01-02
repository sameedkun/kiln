import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// The real pages, rendered against canned daemon answers: what the browser checks
// don't cover (ADR 0058, ADR 0059).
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
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const { ToastProvider } = await import("../components/Toast");
const { ChangeProvider } = await import("./Change");
const { HistoryPage, DoctorPage } = await import("./HistoryDoctor");
const { LogsPage } = await import("./LogsPage");
const { KilnUpdateProvider, UpdatesSection } = await import("./KilnUpdate");
const { Settings } = await import("./Pages");
const { SitePage } = await import("./SitePage");
const { ServicePage, size } = await import("./ServicePage");
const { SitesPage, groupName } = await import("./SitesPage");
const { ServicesPage } = await import("./ServicesPage");

const shell = (page: ReactNode) =>
  render(
    <ToastProvider>
      <ChangeProvider>
        <KilnUpdateProvider>{page}</KilnUpdateProvider>
      </ChangeProvider>
    </ToastProvider>,
  );

beforeEach(() => {
  for (const key of Object.keys(answers)) delete answers[key];
  asked.length = 0;
});
afterEach(cleanup);

describe("History", () => {
  it("groups changes by day and offers Undo only on what's in effect", async () => {
    const today = Date.now();
    answers["history.list"] = ({ all }) => ({
      hidden: all ? 0 : 1,
      operations: [
        { id: 12, at_ms: today, state: "in effect", kind: "link", description: "Link shop.test" },
        ...(all ? [{ id: 11, at_ms: today, state: "undone", kind: "park", description: "Park C:\\Sites" }] : []),
      ],
    });
    shell(<HistoryPage />);
    expect(await screen.findByText("Link shop.test")).toBeTruthy();
    expect(screen.getByRole("region", { name: "Today" })).toBeTruthy();
    expect(screen.getAllByRole("button", { name: /^Undo #/ })).toHaveLength(1);

    await userEvent.click(screen.getByRole("switch", { name: "Show undone" }));
    expect(await screen.findByText("Park C:\\Sites")).toBeTruthy();
    expect(screen.getByText("undone")).toBeTruthy();
    expect(screen.getAllByRole("button", { name: /^Undo #/ })).toHaveLength(1);
  });

  it("says when nothing is in effect", async () => {
    answers["history.list"] = () => ({ hidden: 2, operations: [] });
    shell(<HistoryPage />);
    expect(await screen.findByText(/2 earlier changes were undone/)).toBeTruthy();
  });
});

describe("Doctor", () => {
  it("shows what needs a look, with fixes, and the rest on request", async () => {
    answers["doctor.report"] = () => ({
      findings: [
        { area: "web", status: "ok", message: "Caddy installed" },
        { area: "php", status: "info", message: "PHP 8.3 gets security fixes only" },
        { area: "dns", status: "warn", message: "in the hosts file but no longer sites: old.test", fix: "kiln hosts sync" },
      ],
    });
    shell(<DoctorPage />);
    expect(await screen.findByText(/1 thing needs a look/)).toBeTruthy();
    expect(screen.getByText("kiln hosts sync")).toBeTruthy();
    // What needs the user first, though the doctor found it last.
    expect(screen.getAllByRole("region").map((r) => r.getAttribute("aria-label"))).toEqual(["Needs a look", "Worth knowing"]);
    expect(within(screen.getByRole("region", { name: "Needs a look" })).getByText("Site names")).toBeTruthy();
    expect(screen.queryByText("Caddy installed")).toBeNull();
    await userEvent.click(screen.getByRole("switch", { name: "Show what's fine" }));
    expect(screen.getByText("Caddy installed")).toBeTruthy();
  });
});

describe("Logs", () => {
  it("lists the logs by group and follows the first that exists", async () => {
    answers["logs.sources"] = () => ({
      sources: [
        { id: "kiln", group: "Kiln", label: "Kiln's daemon", path: "C:\\k\\kilnd.log", exists: false, bytes: null, modified_ms: null },
        { id: "web", group: "Kiln", label: "Web server", path: "C:\\k\\caddy.log", exists: true, bytes: 10, modified_ms: 1 },
        { id: "service:mysql-8.4", group: "Services", label: "mysql-8.4", path: "C:\\k\\mysql.log", exists: true, bytes: 10, modified_ms: 1 },
      ],
    });
    answers["logs.tail"] = ({ source }) => ({
      source,
      path: "C:\\k\\caddy.log",
      lines: ['{"level":"error","ts":1794570330,"msg":"listen failed"}', '{"level":"info","ts":1794570331,"msg":"serving"}'],
      offset: 100,
      reset: false,
    });
    shell(<LogsPage />);
    expect(await screen.findByText("listen failed")).toBeTruthy();
    expect(asked.find((a) => a.key === "logs.tail")?.args).toMatchObject({ source: "web" });
    expect(screen.getByRole("navigation", { name: "Logs" }).textContent).toContain("none yet");
    expect(screen.getByRole("log", { name: "Web server log" })).toBeTruthy();

    await userEvent.click(screen.getByRole("radio", { name: /^Errors/ }));
    expect(screen.queryByText("serving")).toBeNull();
    expect(screen.getByText("listen failed")).toBeTruthy();
  });

  it("shows a queue worker's lines without empty columns, its folder, and where older lines are (ADR 0092 §2)", async () => {
    answers["logs.sources"] = () => ({
      sources: [
        {
          id: "service:queue-shop",
          group: "Dev processes",
          label: "queue-shop",
          path: "C:\\k\\processes\\queue-shop\\queue-shop.log",
          exists: true,
          bytes: 10,
          modified_ms: 1,
          older: "C:\\k\\processes\\queue-shop\\queue-shop.log.1",
        },
      ],
    });
    answers["logs.tail"] = ({ source }) => ({
      source,
      path: "C:\\k\\processes\\queue-shop\\queue-shop.log",
      lines: ["  INFO  Processing jobs from the [default] queue.", "Waiting for jobs"],
      offset: 100,
      reset: false,
    });
    answers.open_log_folder = () => null;
    shell(<LogsPage />);
    const log = await screen.findByRole("log", { name: "queue-shop log" });
    expect(await screen.findByText("Waiting for jobs")).toBeTruthy();
    // Text only: no time and no level column, as nothing fills them.
    expect((log.firstElementChild as HTMLElement).style.gridTemplateColumns).toBe("minmax(0px, 1fr)");
    expect(screen.getByRole("navigation", { name: "Logs" }).textContent).toContain("Dev processes");
    expect(screen.getByText("Older lines are in queue-shop.log.1.")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Open the folder" }));
    expect(asked.find((a) => a.key === "open_log_folder")?.args).toEqual({ source: "service:queue-shop" });
  });
});

describe("Updating Kiln (ADR 0096)", () => {
  const kiln = { version: "0.1.0", checking: false, latest: null as string | null, update: false, can_install: true, error: null as string | null, page: "https://github.com/sameedkun/kiln/releases" };

  it("asks GitHub only when told to, then offers the update", async () => {
    answers["updates.kiln"] = () => ({ kiln });
    answers["updates.check_now"] = () => ({ kiln: { ...kiln, latest: "v0.2.0", update: true } });
    shell(<UpdatesSection />);
    expect(await screen.findByText("Not checked for a newer version yet.")).toBeTruthy();
    expect(asked.some((a) => a.key === "updates.check_now")).toBe(false);
    await userEvent.click(screen.getByRole("button", { name: "Check now" }));
    expect(await screen.findByText("Kiln 0.2.0 is out.")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Update to 0.2.0" })).toBeTruthy();
  });

  it("says it's the newest after a check that found nothing", async () => {
    answers["updates.kiln"] = () => ({ kiln });
    answers["updates.check_now"] = () => ({ kiln: { ...kiln, latest: "v0.1.0" } });
    shell(<UpdatesSection />);
    await userEvent.click(await screen.findByRole("button", { name: "Check now" }));
    expect(await screen.findByText("This is the newest version.")).toBeTruthy();
  });

  it("runs the update once confirmed, and shows why it failed in the dialog", async () => {
    answers["updates.kiln"] = () => ({ kiln: { ...kiln, checking: true, latest: "v0.2.0", update: true } });
    let fail = true;
    answers["jobs.start"] = () => ({ job: 7 });
    answers["jobs.get"] = () => ({
      job: 7,
      running: false,
      events: [],
      finished: fail
        ? { job: 7, ok: false, exit: 1, needs_confirmation: false, last: { type: "error", message: "this isn't an update signed by Kiln" } }
        : { job: 7, ok: true, exit: 0, needs_confirmation: false, last: { type: "result" } },
    });
    shell(<UpdatesSection />);
    await userEvent.click(await screen.findByRole("button", { name: "Update to 0.2.0" }));
    await screen.findByRole("dialog", { name: "Update to Kiln 0.2.0?" });
    expect(asked.some((a) => a.key === "jobs.start")).toBe(false);
    await userEvent.click(screen.getByRole("button", { name: "Update" }));
    expect((await screen.findByRole("alert")).textContent).toContain("isn't an update signed by Kiln");
    expect(asked.find((a) => a.key === "jobs.start")?.args).toMatchObject({ args: ["updates", "install"], mode: "apply" });
    fail = false;
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    await screen.findByRole("dialog", { name: "Installing Kiln 0.2.0" });
    expect(screen.queryByRole("alert")).toBeNull();
  });
});

describe("Settings", () => {
  it("shows Kiln's settings and checks the ports typed", async () => {
    answers.settings_get = () => ({ start_in: "window", close_notice_shown: true, onboarding_dismissed: false, window: null });
    answers.login_item = () => "none";
    answers["settings.get"] = () => ({ tld: "test", http: { port: 8080, auto: true }, https: { port: 8443, auto: true }, php_workers: 4 });
    answers["setup.status"] = () => ({ ready: true, web: { installed: true, running: true } });
    answers["updates.kiln"] = () => ({ kiln: { version: "0.1.0", checking: true, latest: "v0.2.0", update: true, can_install: false, error: null, page: "https://github.com/sameedkun/kiln/releases" } });
    answers["footprint.get"] = () => ({
      processes: [{ label: "PHP 8.4.27 workers", count: 4, memory_bytes: 94_371_840, private_bytes: 31_457_280, cpu_percent: 0.4 }],
      memory_bytes: 94_371_840,
      private_bytes: 31_457_280,
      folders: [{ label: "Download cache", path: "C:/k/downloads", bytes: 104_857_600 }],
      disk_bytes: 104_857_600,
      cache_bytes: 104_857_600,
    });
    const went: string[] = [];
    const { unmount } = shell(<Settings tab="about" setUp={() => {}} go={(page) => went.push(page)} />);
    expect(await screen.findByText("PHP 8.4.27 workers")).toBeTruthy();
    // Their own memory; what they share is said on it, not added up.
    expect(screen.getByText("30.0 MB").title).toBe("90.0 MB with what is shared");
    expect(screen.getByText("30.0 MB together")).toBeTruthy();
    expect(screen.getByText("100.0 MB")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Clear the download cache" })).toBeTruthy();
    expect(await screen.findByText("Kiln 0.2.0 is out.")).toBeTruthy();
    // A build run from its folder has no setup to replace it.
    expect(screen.getByText(/runs from a build folder/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Update to 0.2.0" })).toBeNull();
    expect(screen.getByRole("switch", { name: "Check GitHub for a new Kiln" })).toBeTruthy();
    // Each tab is a page of its own, so links can lead to one.
    await userEvent.click(screen.getByRole("tab", { name: "Sites" }));
    expect(went).toEqual(["settings:sites"]);
    unmount();

    shell(<Settings tab="sites" setUp={() => {}} go={() => {}} />);
    expect(await screen.findByText(/HTTP on 8080, HTTPS on 8443\. Kiln picks them/)).toBeTruthy();
    expect(screen.getByText(".test")).toBeTruthy();
    expect((screen.getByRole("combobox", { name: "PHP workers" }) as HTMLSelectElement).value).toBe("4");

    await userEvent.click(screen.getByRole("button", { name: "Change…" }));
    const dialog = await screen.findByRole("dialog", { name: "Web server ports" });
    // The dialog isn't inside the settings list.
    expect(dialog.closest("ul")).toBeNull();
    await userEvent.click(screen.getByRole("switch", { name: /Let Kiln pick/ }));
    const http = screen.getByRole("textbox", { name: "HTTP" });
    await userEvent.clear(http);
    await userEvent.type(http, "8443");
    expect(screen.getByText("Not the same as HTTP")).toBeTruthy();
    expect((screen.getByRole("button", { name: "Restart on these ports" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("sets how far assistants may go, and shows what an older switch still allows (ADR 0100)", async () => {
    answers.settings_get = () => ({ start_in: "window", close_notice_shown: true, onboarding_dismissed: false, window: null });
    answers.login_item = () => "none";
    answers["settings.get"] = () => ({ tld: "test", http: { port: 80, auto: true }, https: { port: 443, auto: true }, php_workers: 4, mcp_access: "read", mcp_allow_changes: true });
    answers["jobs.start"] = () => ({ job: 1 });
    shell(<Settings tab="assistants" setUp={() => {}} go={() => {}} />);
    const level = (await screen.findByRole("combobox", { name: "What assistants may do" })) as HTMLSelectElement;
    expect(level.value).toBe("read");
    expect(screen.getByText(/You also let assistants start, stop and restart services/)).toBeTruthy();
    await userEvent.selectOptions(level, "isolate");
    await vi.waitFor(() => expect(asked.find((a) => a.key === "jobs.start")?.args).toMatchObject({ args: ["mcp", "access", "isolate"] }));
  });

  it("shows where new services keep their data and sets a folder chosen (ADR 0092 §5)", async () => {
    answers.settings_get = () => ({ start_in: "window", close_notice_shown: true, onboarding_dismissed: false, window: null });
    answers.login_item = () => "none";
    answers["settings.get"] = () => ({
      tld: "test",
      http: { port: 80, auto: true },
      https: { port: 443, auto: true },
      php_workers: 4,
      services_data_folder: "E:\\KilnData",
      services_data_default: "C:\\k\\services",
    });
    answers.pick_folder = () => "F:\\Databases";
    answers["jobs.start"] = () => ({ job: 1 });
    shell(<Settings tab="data" setUp={() => {}} go={() => {}} />);
    expect(await screen.findByText("E:\\KilnData")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Use Kiln's folder" })).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Choose…" }));
    await vi.waitFor(() => expect(asked.find((a) => a.key === "jobs.start")?.args).toMatchObject({ args: ["service", "data-folder", "F:\\Databases"] }));
  });
});

describe("a site's dev processes (ADR 0060)", () => {
  it("shows each process, and starts one for the site's project", async () => {
    const site = {
      host: "shop.test",
      url: "https://shop.test",
      driver: "laravel",
      document_root: "D:/Code/shop/public",
      secure: true,
      source: "link",
      parked_in: null,
      php: { version: "8.4.27", pinned: null, from_project: false, fell_back: false },
      in_hosts: true,
      project: "D:/Code/shop",
      framework_version: "12.38.1",
      node: { version: "22.11.0", asked_by: null, asks_for: null, fell_back: false },
    };
    answers["sites.list"] = () => ({ parked: [], sites: [site], proxies: [], skipped: [], warnings: [] });
    answers["php.list"] = () => ({ versions: [{ version: "8.4.27", installed: true }], default: "8.4.27" });
    answers["ca.status"] = () => ({ intermediate_days_left: 20 });
    answers["services.list"] = () => ({
      supervisor_running: true,
      instances: [{ name: "queue-shop", kind: "queue", version: "12.38.1", ports: {}, used_by: [], web: null, databases: false, main_port: null, enabled: true, running: true, project: site.project }],
    });
    answers["jobs.start"] = () => ({ job: 1 });
    answers["jobs.get"] = () => ({ running: false, finished: { job: 1, ok: true, exit: 0, needs_confirmation: false, last: { type: "result" } }, events: [] });
    shell(<SitePage host="shop.test" go={() => {}} />);
    const section = await screen.findByRole("region", { name: "Dev processes" });
    expect(section.textContent).toContain("Queue worker");
    expect(section.textContent).toContain("Scheduler");
    expect(section.textContent).toContain("Vite");
    expect(await screen.findByRole("button", { name: "Stop the queue worker" })).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Start the scheduler" }));
    await vi.waitFor(() => expect(asked.find((a) => a.key === "jobs.start")?.args).toMatchObject({ args: ["service", "add", "scheduler", "--project", site.project] }));
    // A dev process adds no name: no hosts-file offer follows (the third run's point 13).
    await new Promise((r) => setTimeout(r, 50));
    expect(asked.filter((a) => a.key === "jobs.start").map((a) => (a.args.args as string[])[0])).not.toContain("hosts");

    // The Requests tab: the site's figures and its slowest requests (ADR 0065).
    answers["requests.get"] = ({ host }) => ({
      log: "C:/k/caddy/access.log",
      sites: [
        {
          host,
          count: 21,
          failures: 1,
          median_ms: 12.5,
          p95_ms: 240,
          since: 1794570330,
          slowest: [{ at: 1794570400, method: "GET", uri: "/reports?year=2026", status: 500, ms: 300 }],
        },
      ],
    });
    await userEvent.click(screen.getByRole("tab", { name: "Requests" }));
    expect(await screen.findByText("21 requests: half answered within 12.5 ms, 95 in 100 within 240 ms.")).toBeTruthy();
    expect(screen.getByText("GET /reports?year=2026")).toBeTruthy();
    expect(asked.find((a) => a.key === "requests.get")?.args).toMatchObject({ host: "shop.test" });
  });
});

describe("a service's page (ADR 0068)", () => {
  it("lists its databases with their sites, and asks for the name before deleting one", async () => {
    answers["services.list"] = () => ({
      supervisor_running: true,
      instances: [
        {
          name: "mysql-8.4",
          kind: "mysql",
          version: "8.4.13",
          ports: { mysql: 3306 },
          main_port: 3306,
          used_by: ["shop.test"],
          web: null,
          databases: true,
          enabled: true,
          running: true,
          project: null,
          env: [["DB_CONNECTION", "mysql"], ["DB_PORT", "3306"]],
        },
      ],
    });
    answers["sites.list"] = () => ({ parked: [], sites: [], proxies: [], skipped: [], warnings: [] });
    answers["services.databases"] = ({ name }) => {
      expect(name).toBe("mysql-8.4");
      return { databases: [{ name: "shop", bytes: 48_234_496, used_by: ["shop.test"] }, { name: "scratch", bytes: 0, used_by: [] }] };
    };
    answers["jobs.start"] = () => ({ job: 1 });
    answers["jobs.get"] = () => ({ running: false, finished: { job: 1, ok: true, exit: 0, needs_confirmation: false, last: { type: "result" } }, events: [] });
    shell(<ServicePage name="mysql-8.4" go={() => {}} />);

    expect(await screen.findByRole("heading", { name: "mysql-8.4" })).toBeTruthy();
    expect(screen.getByText("127.0.0.1:3306")).toBeTruthy();
    await userEvent.click(screen.getByRole("tab", { name: "Databases" }));
    expect(await screen.findByText("46.0 MB")).toBeTruthy();
    expect(screen.getByText("no site")).toBeTruthy();

    await userEvent.click(screen.getByRole("button", { name: "Delete shop" }));
    const del = screen.getByRole("button", { name: "Delete" });
    expect((del as HTMLButtonElement).disabled).toBe(true);
    await userEvent.type(screen.getByLabelText("Type shop to confirm"), "shop");
    expect((del as HTMLButtonElement).disabled).toBe(false);
    await userEvent.click(del);
    await vi.waitFor(() => expect(asked.find((a) => a.key === "jobs.start")?.args).toMatchObject({ args: ["db", "drop", "mysql-8.4", "shop"], mode: "apply" }));

    await userEvent.click(screen.getByRole("tab", { name: ".env" }));
    expect(screen.getByText("DB_CONNECTION")).toBeTruthy();
  });

  it("says which database was left half loaded, and puts it back (ADR 0116)", async () => {
    const before = "shop--20261226-115900--before-rollback.sql";
    const mysql = { name: "mysql-8.4", kind: "mysql", version: "8.4.13", ports: { mysql: 3306 }, main_port: 3306, used_by: [], web: null, databases: true, enabled: true, running: true, project: null, env: [] };
    answers["services.list"] = () => ({ supervisor_running: true, instances: [mysql] });
    answers["sites.list"] = () => ({ parked: [], sites: [], proxies: [], skipped: [], warnings: [] });
    const attempt = (before: string | null) => ({ what: "a rollback to x.sql", before, began: "20261226-120000" });
    answers["services.databases"] = () => ({
      databases: ["shop", "blog"].map((name) => ({ name, bytes: 1, used_by: [] })),
      left: [
        { database: "shop", attempts: [attempt(before), attempt("shop--20261226-130000--before-rollback.sql")] },
        { database: "news", attempts: [attempt(null)] },
        { database: null, attempts: [attempt(null)] },
      ],
    });
    answers["jobs.start"] = () => ({ job: 1 });
    answers["jobs.get"] = () => ({ running: false, finished: { job: 1, ok: true, exit: 0, needs_confirmation: false, last: { type: "result" } }, events: [] });
    shell(<ServicePage name="mysql-8.4" go={() => {}} />);
    await userEvent.click(await screen.findByRole("tab", { name: "Databases" }));
    expect(await screen.findByText("shop may be only partly there")).toBeTruthy();
    expect(screen.getByText("news may be only partly there")).toBeTruthy();
    expect(screen.getByText("Databases on mysql-8.4 may be only partly there")).toBeTruthy();
    expect(screen.getByText(/It may lack a part too/)).toBeTruthy();
    expect(screen.queryByText("blog may be only partly there")).toBeNull();

    await userEvent.click(screen.getByRole("button", { name: "Put it back…" }));
    expect(asked.find((a) => a.key === "jobs.start")).toBeUndefined();
    await userEvent.click(await screen.findByRole("button", { name: "Put it back" }));
    await vi.waitFor(() => expect(asked.find((a) => a.key === "jobs.start")?.args).toMatchObject({ args: ["db", "rollback", "mysql-8.4", before], mode: "apply" }));

    asked.length = 0;
    await userEvent.click(screen.getAllByRole("button", { name: "It's right as it is" })[1]);
    await vi.waitFor(() => expect(asked.find((a) => a.key === "jobs.start")?.args).toMatchObject({ args: ["db", "accept", "mysql-8.4", "news"] }));
  });

  it("offers nothing for an attached server that Kiln can't do (ADR 0091)", async () => {
    const theirs = { name: "mysql-3390", kind: "mysql", version: "external", ports: { mysql: 3390 }, main_port: 3390, used_by: [], web: null, databases: true, enabled: true, running: true, external: true, project: null, env: [] };
    answers["services.list"] = () => ({ supervisor_running: true, instances: [theirs] });
    answers["sites.list"] = () => ({ parked: [], sites: [], proxies: [], skipped: [], warnings: [] });
    answers["services.catalog"] = () => ({ kinds: [], folder: "", default: "" });
    shell(<ServicePage name="mysql-3390" go={() => {}} />);
    expect(await screen.findByText("in its own app: Kiln doesn't run it")).toBeTruthy();
    await userEvent.click(screen.getByRole("tab", { name: "Tools" }));
    const buttons = screen.getAllByRole("button").map((b) => b.textContent);
    expect(buttons).toContain("Detach");
    for (const no of ["Restart", "Change…", "Edit…", "Remove…", "Stop"]) expect(buttons).not.toContain(no);
  });

  it("reads sizes as people do", () => {
    expect(size(0)).toBe("0 B");
    expect(size(2048)).toBe("2.0 KB");
    expect(size(48_234_496)).toBe("46.0 MB");
  });
});

describe("a site's page (ADR 0103)", () => {
  it("starts with how it runs, says its requests in a line, and keeps the chart on Requests", async () => {
    const site = {
      host: "shop.test",
      url: "https://shop.test:8443",
      driver: "laravel",
      framework: "laravel",
      document_root: "D:/Code/shop/public",
      secure: true,
      source: "link",
      parked_in: null,
      php: { version: "8.4.27", pinned: null, from_project: false, fell_back: false },
      in_hosts: true,
      project: "D:/Code/shop",
      framework_version: "12.38.1",
      git_branch: "feature/checkout",
      node: { version: "22.11.0", asked_by: null, asks_for: null, fell_back: false },
    };
    answers["sites.list"] = () => ({ parked: [], sites: [site], proxies: [], skipped: [], warnings: [] });
    answers["php.list"] = () => ({ versions: [{ version: "8.4.27", installed: true }], default: "8.4.27" });
    answers["ca.status"] = () => ({ intermediate_days_left: 20 });
    answers["services.list"] = () => ({
      supervisor_running: true,
      instances: [
        { name: "mysql-8.4", kind: "mysql", version: "8.4.13", ports: { mysql: 3306 }, used_by: ["shop.test"], web: null, databases: true, main_port: 3306, enabled: true, running: true, project: null, env: [] },
        { name: "queue-shop", kind: "queue", version: "12.38.1", ports: {}, used_by: [], web: null, databases: false, main_port: null, enabled: true, running: true, project: site.project, env: [] },
      ],
    });
    const hours = Array.from({ length: 24 }, (_, i) => (i === 23 ? 5 : i === 20 ? 2 : 0));
    answers["requests.get"] = ({ host }) => ({
      log: "C:/k/caddy/access.log",
      sites: [
        {
          host,
          // More than the day's: its log goes back further.
          count: 1900,
          failures: 4,
          median_ms: 12.5,
          p95_ms: 240,
          since: 1794570330,
          slowest: [],
          hours,
          failing_hours: hours.map((_, i) => (i === 20 ? 1 : 0)),
          statuses: { "2xx": 1895, "3xx": 0, "4xx": 1, "5xx": 4 },
        },
      ],
    });
    const went: string[] = [];
    shell(<SitePage host="shop.test" go={(page) => went.push(page)} />);
    const runs = await screen.findByRole("region", { name: "How it runs" });
    // Before everything else on the page.
    expect(screen.getAllByRole("region")[0]).toBe(runs);
    // The day's failures, not all the log's; the median says since when.
    await vi.waitFor(() => expect(runs.textContent).toMatch(/7 in the last 24 hours, 1 failed\. Median 12\.5 ms since /));
    expect(runs.textContent).toContain("PHP 8.4.27");
    expect(screen.queryByText("3 h ago: 2 requests, 1 failed")).toBeNull();

    // Its services once, each leading to its own page.
    await userEvent.click(await screen.findByRole("button", { name: "mysql-8.4" }));
    expect(went).toEqual(["service:mysql-8.4"]);
    expect(screen.getAllByText(/mysql-8\.4/)).toHaveLength(1);

    await userEvent.click(within(runs).getByRole("button", { name: "Show them" }));
    const bar = (await screen.findByText("3 h ago: 2 requests, 1 failed")).closest("li")!;
    // One of its two requests failed: half of the bar is red, not all of it.
    expect((bar.querySelector("[data-bad]") as HTMLElement).style.height).toBe("50%");
    expect(document.querySelectorAll("[data-bad]")).toHaveLength(1);
    expect(screen.getByText(`${(1895).toLocaleString()} fine (2xx), 1 refused or not found (4xx), 4 failed (5xx)`)).toBeTruthy();
  });
});

describe("site groups (ADR 0074)", () => {
  it("shows a group's sites in a section of its own, above the rest", async () => {
    const site = (host: string, group: string | null) => ({
      host,
      url: `http://${host}`,
      driver: "laravel",
      framework: "laravel",
      document_root: `D:/Code/${host}/public`,
      secure: false,
      source: "link",
      parked_in: null,
      php: { version: "8.4.27", pinned: null, from_project: false, fell_back: false },
      in_hosts: true,
      project: `D:/Code/${host}`,
      framework_version: "12.38.1",
      group,
      node: { version: null, asked_by: null, asks_for: null, fell_back: false },
    });
    answers["sites.list"] = () => ({
      parked: [],
      sites: [site("admin.orbit.test", "Orbit Labs"), site("blog.orbit.test", "Orbit Labs"), site("shop.test", null)],
      proxies: [],
      skipped: [],
      warnings: [],
    });
    shell(<SitesPage go={() => {}} />);
    const group = await screen.findByRole("region", { name: "Orbit Labs" });
    expect(group.textContent).toContain("admin.orbit.test");
    expect(group.textContent).toContain("blog.orbit.test");
    expect(group.textContent).not.toContain("shop.test");
    expect(screen.getByRole("region", { name: "Linked" }).textContent).toContain("shop.test");
  });

  it("lists phpMyAdmin and Adminer with the proxies, not as linked projects, and removes them as tools", async () => {
    const site = (host: string, tool: { name: string; display: string } | null) => ({
      host,
      url: `http://${host}`,
      driver: "php",
      document_root: `D:/x/${host}`,
      secure: false,
      source: "link",
      parked_in: null,
      php: { version: "8.5.1", pinned: null, from_project: false, fell_back: false },
      in_hosts: true,
      project: `D:/x/${host}`,
      framework_version: null,
      group: null,
      tool,
      node: { version: "25.0.0", asked_by: null, asks_for: null, fell_back: false },
    });
    answers["sites.list"] = () => ({
      parked: [],
      sites: [site("shop.test", null), site("pma.test", { name: "phpmyadmin", display: "phpMyAdmin" }), site("adminer.test", { name: "adminer", display: "Adminer" })],
      proxies: [{ host: "pgadmin.test", url: "http://pgadmin.test", target: "127.0.0.1:5050", in_hosts: true }],
      skipped: [],
      warnings: [],
    });
    shell(<SitesPage go={() => {}} />);
    const linked = await screen.findByRole("region", { name: "Linked" });
    expect(linked.textContent).toContain("shop.test");
    expect(linked.textContent).not.toMatch(/pma|adminer/);
    const tools = screen.getByRole("region", { name: "Proxies and tools" });
    for (const name of ["pma.test", "phpMyAdmin", "adminer.test", "Adminer", "pgadmin.test"]) expect(tools.textContent).toContain(name);
    expect(tools.textContent).not.toContain("Node");
    await userEvent.click(screen.getByRole("button", { name: "Remove pma.test" }));
    expect((await screen.findByRole("dialog")).textContent).toContain("Your databases stay as they are");
  });

  it("takes plain names only", () => {
    expect(groupName(" Acme Corp ")).toBe("Acme Corp");
    expect(groupName("orbit-labs_2.0")).toBe("orbit-labs_2.0");
    expect(groupName("")).toBeNull();
    expect(groupName("a/b")).toBeNull();
    expect(groupName("x".repeat(41))).toBeNull();
  });
});

describe("a site's Git (ADR 0075)", () => {
  it("won't switch over uncommitted changes, and lists its worktrees with their sites", async () => {
    const site = {
      host: "shop.test",
      url: "http://shop.test",
      driver: "laravel",
      framework: "laravel",
      document_root: "D:/Code/shop/public",
      secure: false,
      source: "link",
      parked_in: null,
      php: { version: "8.4.27", pinned: null, from_project: false, fell_back: false },
      in_hosts: true,
      project: "D:/Code/shop",
      framework_version: "12.38.1",
      node: { version: null, asked_by: null, asks_for: null, fell_back: false },
    };
    answers["sites.list"] = () => ({ parked: [], sites: [site], proxies: [], skipped: [], warnings: [] });
    answers["php.list"] = () => ({ versions: [], default: null });
    answers["ca.status"] = () => ({ intermediate_days_left: 20 });
    answers["services.list"] = () => ({ supervisor_running: true, instances: [] });
    answers["git.branches"] = () => ({
      host: "shop.test",
      current: "main",
      branches: ["feature/checkout", "main"],
      dirty: true,
      worktrees: [{ path: "D:/Code/shop-feature-checkout", branch: "feature/checkout", host: "feature-checkout.shop.test" }],
    });
    shell(<SitePage host="shop.test" go={() => {}} />);
    const git = await screen.findByRole("region", { name: "Git" });
    await vi.waitFor(() => expect(git.textContent).toContain("uncommitted changes"));
    expect(git.textContent).toContain("feature-checkout.shop.test");
    await userEvent.selectOptions(screen.getByLabelText("Branch"), "feature/checkout");
    expect((screen.getByRole("button", { name: "Switch" }) as HTMLButtonElement).disabled).toBe(true);
  });

  const shopSite = {
    host: "shop.test",
    url: "http://shop.test",
    driver: "laravel",
    framework: "laravel",
    document_root: "D:/Code/shop/public",
    secure: false,
    source: "link",
    parked_in: null,
    php: { version: "8.4.27", pinned: null, from_project: false, fell_back: false },
    in_hosts: true,
    project: "D:/Code/shop",
    framework_version: "12.38.1",
    node: { version: null, asked_by: null, asks_for: null, fell_back: false },
  };
  /** The site's page, with this from `git.branches`, and jobs that end this way. */
  const page = (git: object, last: object = { type: "result" }) => {
    answers["sites.list"] = () => ({ parked: [], sites: [shopSite], proxies: [], skipped: [], warnings: [] });
    answers["php.list"] = () => ({ versions: [], default: null });
    answers["ca.status"] = () => ({ intermediate_days_left: 20 });
    answers["services.list"] = () => ({ supervisor_running: true, instances: [] });
    answers["settings.get"] = () => ({ tld: "test", wildcard_dns: true });
    answers["git.branches"] = () => ({ host: "shop.test", current: "main", branches: ["feature/x", "main"], dirty: false, worktrees: [], ...git });
    const ok = (last as { type: string }).type === "result";
    answers["jobs.start"] = () => ({ job: 1 });
    answers["jobs.get"] = () => ({ running: false, finished: { job: 1, ok, exit: ok ? 0 : 1, needs_confirmation: false, last }, events: [] });
    shell(<SitePage host="shop.test" go={() => {}} />);
  };
  const started = () => asked.filter((a) => a.key === "jobs.start").map((a) => a.args.args);

  it("makes a worktree with the database asked for, and keeps the dialog open when it fails (ADR 0098)", async () => {
    page({ database: { on: "mysql-9.7", name: "shop" }, shared_only: null }, { type: "error", message: "composer install failed (exit code 1)\nnothing of it was kept." });
    await userEvent.click(await screen.findByRole("button", { name: "New worktree…" }));
    const dialog = await screen.findByRole("dialog");
    await userEvent.type(screen.getByLabelText("Branch", { selector: "input" }), "feature/y");
    expect((screen.getByLabelText("Database") as HTMLSelectElement).value).toBe("shared");
    expect(dialog.textContent).toContain("shop.test sees too");
    await userEvent.selectOptions(screen.getByLabelText("Database"), "copy");
    await userEvent.click(screen.getByRole("switch", { name: "Install its packages" }));
    await userEvent.click(screen.getByRole("button", { name: "Make it" }));
    expect((await screen.findByRole("alert")).textContent).toContain("composer install failed");
    expect(started()).toEqual([["git", "worktree", "add", "shop.test", "feature/y", "--new", "--db", "copy", "--no-install"]]);
    expect((screen.getByLabelText("Branch", { selector: "input" }) as HTMLInputElement).value).toBe("feature/y");
  });

  it("says why a worktree can only share the database", async () => {
    page({ database: null, shared_only: "its .env sets DB_URL, which counts before DB_DATABASE" });
    await userEvent.click(await screen.findByRole("button", { name: "New worktree…" }));
    expect((await screen.findByRole("dialog")).textContent).toContain("its .env sets DB_URL");
    expect(screen.queryByLabelText("Database")).toBeNull();
  });

  it("deletes a worktree's database only when switched on, and offers only one Kiln made", async () => {
    const tree = { path: "D:/Code/shop-feature-x", branch: "feature/x", host: "feature-x.shop.test" };
    page({ worktrees: [{ ...tree, database: { on: "mysql-9.7", name: "shop_feature_x" } }] });
    await userEvent.click(await screen.findByRole("button", { name: "Remove the worktree of feature/x" }));
    // A column for everything in the row: without one, Remove… dropped to a line of its own.
    const row = screen.getByText("feature-x.shop.test").closest("li")!;
    expect(row.style.gridTemplateColumns.replace(/\([^)]*\)/g, "").split(" ")).toHaveLength(row.children.length);
    const drop = await screen.findByRole("switch", { name: "Delete its database too (shop_feature_x on mysql-9.7)" });
    expect(drop.getAttribute("aria-checked")).toBe("false");
    await userEvent.click(drop);
    await userEvent.click(screen.getByRole("button", { name: "Remove" }));
    await vi.waitFor(() => expect(started()).toEqual([["git", "worktree", "remove", "shop.test", "feature/x", "--delete-database"]]));
    cleanup();
    asked.length = 0;
    page({ worktrees: [{ ...tree, database: null }] });
    await userEvent.click(await screen.findByRole("button", { name: "Remove the worktree of feature/x" }));
    await screen.findByRole("dialog");
    expect(screen.queryByRole("switch", { name: /Delete its database/ })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Remove" }));
    await vi.waitFor(() => expect(started()).toEqual([["git", "worktree", "remove", "shop.test", "feature/x"]]));
  });
});

describe("Tinker (ADR 0079)", () => {
  it("runs the code in the site's app and shows what it printed", async () => {
    const site = {
      host: "shop.test",
      url: "http://shop.test",
      driver: "laravel",
      framework: "laravel",
      document_root: "D:/Code/shop/public",
      secure: false,
      source: "link",
      parked_in: null,
      php: { version: "8.4.27", pinned: null, from_project: false, fell_back: false },
      in_hosts: true,
      project: "D:/Code/shop",
      framework_version: "12.38.1",
      node: { version: null, asked_by: null, asks_for: null, fell_back: false },
    };
    answers["sites.list"] = () => ({ parked: [], sites: [site], proxies: [], skipped: [], warnings: [] });
    answers["php.list"] = () => ({ versions: [], default: null });
    answers["ca.status"] = () => ({ intermediate_days_left: 20 });
    answers["services.list"] = () => ({ supervisor_running: true, instances: [] });
    answers["jobs.start"] = () => ({ job: 7 });
    answers["jobs.get"] = () => ({
      running: false,
      finished: { job: 7, ok: true, exit: 0, needs_confirmation: false, last: { type: "result", data: { host: "shop.test", output: "= 42\n", exit: 0 } } },
      events: [],
    });
    shell(<SitePage host="shop.test" go={() => {}} />);
    await userEvent.click(await screen.findByRole("tab", { name: "Commands" }));
    await userEvent.type(screen.getByLabelText("PHP to run in shop.test's app"), "User::count()");
    await userEvent.click(screen.getByRole("button", { name: "Run the code" }));
    expect(await screen.findByText("= 42")).toBeTruthy();
    expect(asked.find((a) => a.key === "jobs.start")?.args).toMatchObject({ args: ["tinker", "shop.test", "User::count()"], mode: "apply" });
  });
});

describe("a site's checks (ADR 0081)", () => {
  it("shows what needs a look and previews a fix of Kiln's before running it", async () => {
    const site = {
      host: "shop.test",
      url: "http://shop.test",
      driver: "laravel",
      framework: "laravel",
      document_root: "D:/Code/shop/public",
      secure: false,
      source: "link",
      parked_in: null,
      php: { version: "8.4.27", pinned: null, from_project: false, fell_back: false },
      in_hosts: true,
      project: "D:/Code/shop",
      framework_version: "12.38.1",
      node: { version: null, asked_by: null, asks_for: null, fell_back: false },
    };
    answers["sites.list"] = () => ({ parked: [], sites: [site], proxies: [], skipped: [], warnings: [] });
    answers["php.list"] = () => ({ versions: [], default: null });
    answers["ca.status"] = () => ({ intermediate_days_left: 20 });
    answers["services.list"] = () => ({ supervisor_running: true, instances: [] });
    answers["site.doctor"] = () => ({
      findings: [
        { area: "project", status: "ok", message: "PHP 8.4.27 meets composer.json's \"^8.2\"" },
        { area: "packages", status: "fail", message: "vendor/ is missing: Composer hasn't installed its packages", fix: "kiln init D:/Code/shop", run: ["init", "D:/Code/shop"] },
        { area: "envfile", status: "warn", message: "1 key in .env.example that .env lacks: STRIPE_KEY", fix: "add them to .env" },
      ],
    });
    answers["jobs.start"] = () => ({ job: 3 });
    answers["jobs.get"] = () => ({
      running: false,
      finished: { job: 3, ok: true, exit: 0, needs_confirmation: true, last: { type: "confirm", question: "Set it up?" } },
      events: [{ type: "confirm", question: "Set it up?" }],
    });
    shell(<SitePage host="shop.test" go={() => {}} />);
    await userEvent.click(await screen.findByRole("tab", { name: "Check" }));
    expect(await screen.findByText(/vendor\/ is missing/)).toBeTruthy();
    expect(screen.getByText("2 things need a look.")).toBeTruthy();
    expect(screen.queryByText(/meets composer.json/)).toBeNull();
    expect(screen.getByRole("region", { name: "Environment file" })).toBeTruthy();
    expect(asked.find((a) => a.key === "site.doctor")?.args).toEqual({ host: "shop.test" });
    // Only the finding Kiln can run has a Fix button; it previews first.
    const fixes = screen.getAllByRole("button", { name: "Fix" });
    expect(fixes).toHaveLength(1);
    await userEvent.click(fixes[0]);
    expect(asked.find((a) => a.key === "jobs.start")?.args).toMatchObject({ args: ["init", "D:/Code/shop"], mode: "preview" });
  });
});

describe("a site's other names (ADR 0083)", () => {
  it("lists Kiln's names with Remove and kiln.toml's as such, and adds one", async () => {
    const site = {
      host: "shop.test",
      url: "http://shop.test",
      driver: "laravel",
      framework: "laravel",
      document_root: "D:/Code/shop/public",
      secure: false,
      source: "link",
      parked_in: null,
      php: { version: "8.4.27", pinned: null, from_project: false, fell_back: false },
      in_hosts: true,
      project: "D:/Code/shop",
      framework_version: "12.38.1",
      node: { version: null, asked_by: null, asks_for: null, fell_back: false },
      aliases: [
        { host: "admin.test", from: "kiln" },
        { host: "team.test", from: "kiln.toml" },
      ],
    };
    answers["sites.list"] = () => ({ parked: [], sites: [site], proxies: [], skipped: [], warnings: [] });
    answers["php.list"] = () => ({ versions: [], default: null });
    answers["ca.status"] = () => ({ intermediate_days_left: 20 });
    answers["services.list"] = () => ({ supervisor_running: true, instances: [] });
    answers["settings.get"] = () => ({ wildcard_dns: true });
    answers["jobs.start"] = () => ({ job: 9 });
    answers["jobs.get"] = () => ({
      running: false,
      finished: { job: 9, ok: true, exit: 0, needs_confirmation: false, last: { type: "result" } },
      events: [],
    });
    shell(<SitePage host="shop.test" go={() => {}} />);
    const names = await screen.findByRole("region", { name: "Other names" });
    expect(names.textContent).toContain("admin.test");
    expect(names.textContent).toContain("team.test");
    expect(screen.getAllByRole("button", { name: "Remove" })).toHaveLength(1);
    await userEvent.type(screen.getByLabelText("Add a name"), "api");
    expect(screen.getByText(/at api\.test too/)).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Add" }));
    expect(asked.find((a) => a.key === "jobs.start")?.args).toMatchObject({ args: ["domain", "add", "shop.test", "api"], mode: "apply" });
  });
});

describe("a site's commands (ADR 0084)", () => {
  it("offers the site's suggestions and runs one, showing its output", async () => {
    const site = {
      host: "shop.test",
      url: "http://shop.test",
      driver: "laravel",
      framework: "laravel",
      document_root: "D:/Code/shop/public",
      secure: false,
      source: "link",
      parked_in: null,
      php: { version: "8.4.27", pinned: null, from_project: false, fell_back: false },
      in_hosts: true,
      project: "D:/Code/shop",
      framework_version: "12.38.1",
      node: { version: null, asked_by: null, asks_for: null, fell_back: false },
    };
    answers["sites.list"] = () => ({ parked: [], sites: [site], proxies: [], skipped: [], warnings: [] });
    answers["php.list"] = () => ({ versions: [], default: null });
    answers["ca.status"] = () => ({ intermediate_days_left: 20 });
    answers["services.list"] = () => ({ supervisor_running: true, instances: [] });
    answers["site.commands"] = () => ({
      host: "shop.test",
      artisan: true,
      scripts: ["test"],
      tools: ["pest", "pint"],
      suggested: [
        { label: "Run the tests", args: ["artisan", "test"], warn: "phpunit.xml sets no test database." },
        { label: "Migrations", args: ["artisan", "migrate:status"] },
      ],
    });
    answers["jobs.start"] = () => ({ job: 11 });
    answers["jobs.get"] = () => ({
      running: false,
      finished: { job: 11, ok: true, exit: 0, needs_confirmation: false, last: { type: "result", data: { exit: 0 } } },
      events: [
        { type: "step", text: "artisan migrate:status in shop.test (PHP 8.4.27)" },
        { type: "note", text: "Migration name .... Batch / Status" },
        { type: "note", text: "0001_01_01_000000_create_users_table .... [1] Ran" },
      ],
    });
    shell(<SitePage host="shop.test" go={() => {}} />);
    await userEvent.click(await screen.findByRole("tab", { name: "Commands" }));
    expect(await screen.findByRole("button", { name: "composer test" })).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Migrations" }));
    expect(await screen.findByText(/create_users_table/)).toBeTruthy();
    expect(screen.getByText("Done (exit code 0).")).toBeTruthy();
    expect(asked.find((a) => a.key === "jobs.start")?.args).toEqual({ args: ["run", "shop.test", "artisan", "migrate:status"], mode: "apply" });
    expect(asked.find((a) => a.key === "site.commands")?.args).toEqual({ host: "shop.test" });
    // The tests ask first when phpunit.xml sets no test database.
    const starts = asked.filter((x) => x.key === "jobs.start").length;
    await userEvent.click(screen.getByRole("button", { name: "Run the tests" }));
    expect(screen.getByText("phpunit.xml sets no test database.")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(asked.filter((x) => x.key === "jobs.start").length).toBe(starts);
    // A command Kiln won't run can't be started.
    await userEvent.type(screen.getByLabelText("Command"), "php -v");
    expect(screen.getByRole("button", { name: "Run" }).hasAttribute("disabled")).toBe(true);
  });
});

describe("opening a site in the editor (ADR 0085)", () => {
  it("names the editor Kiln found and opens the site in it", async () => {
    const site = {
      host: "shop.test",
      url: "http://shop.test",
      driver: "laravel",
      framework: "laravel",
      document_root: "D:/Code/shop/public",
      secure: false,
      source: "link",
      parked_in: null,
      php: { version: "8.4.27", pinned: null, from_project: false, fell_back: false },
      in_hosts: true,
      project: "D:/Code/shop",
      framework_version: "12.38.1",
      node: { version: null, asked_by: null, asks_for: null, fell_back: false },
    };
    answers["sites.list"] = () => ({ parked: [], sites: [site], proxies: [], skipped: [], warnings: [] });
    answers["php.list"] = () => ({ versions: [], default: null });
    answers["ca.status"] = () => ({ intermediate_days_left: 20 });
    answers["services.list"] = () => ({ supervisor_running: true, instances: [] });
    answers["editor.get"] = () => ({ chosen: null, using: "zed", found: [{ id: "zed", name: "Zed", exe: "C:/Zed/Zed.exe" }], known: [{ id: "zed", name: "Zed" }] });
    answers["jobs.start"] = () => ({ job: 21 });
    answers["jobs.get"] = () => ({ running: false, finished: { job: 21, ok: true, exit: 0, needs_confirmation: false, last: { type: "result" } }, events: [] });
    shell(<SitePage host="shop.test" go={() => {}} />);
    await userEvent.click(await screen.findByRole("button", { name: "Open in Zed" }));
    expect(asked.find((a) => a.key === "jobs.start")?.args).toEqual({ args: ["code", "shop.test"], mode: "apply" });
  });
});

describe("Notifications (ADR 0087)", () => {
  it("lists kilnd's notifications newest first, and clears them", async () => {
    const { NotificationsPage } = await import("./Notifications");
    let list = [
      { id: 2, at: Date.now() / 1000 - 30, kind: "mail", title: "Mail caught: Welcome!", body: "From hi@shop.test to a@x.test, in mailpit-1" },
      { id: 1, at: Date.now() / 1000 - 600, kind: "process", title: "queue-shop failed", body: "Kiln's supervisor restarts it." },
    ];
    answers["notifications.list"] = () => ({ notifications: list });
    answers["notifications.clear"] = () => {
      list = [];
      return { cleared: true };
    };
    shell(<NotificationsPage />);
    expect(await screen.findByText("Mail caught: Welcome!")).toBeTruthy();
    expect(screen.getByText("queue-shop failed")).toBeTruthy();
    expect(screen.getByText("10 min ago")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Clear" }));
    expect(await screen.findByText("None yet.")).toBeTruthy();
  });
});

describe("editing a config file (ADR 0089)", () => {
  it("stages the text, then previews kiln config save with its token", async () => {
    const { ConfigEditor } = await import("./ConfigEditor");
    answers["config.show"] = () => ({ label: ".env of shop.test", path: "D:/Code/shop/.env", exists: true, text: "APP_NAME=Shop\n", backups: ["20261115-093000.bak"] });
    answers["config.stage"] = ({ text }) => {
      expect(text).toBe("APP_NAME=Shop\nAPP_DEBUG=true\n");
      return { token: "0123456789abcdef0123456789abcdef" };
    };
    answers["jobs.start"] = () => ({ job: 31 });
    answers["jobs.get"] = () => ({ running: false, finished: { job: 31, ok: false, exit: 3, needs_confirmation: true, last: { type: "result", ok: false, needs_confirmation: true } }, events: [{ type: "confirm", question: "Save .env of shop.test?" }] });
    shell(<ConfigEditor target="env:shop.test" onClose={() => {}} />);
    const box = await screen.findByLabelText(".env of shop.test");
    expect(screen.getByRole("button", { name: "Show the changes" }).hasAttribute("disabled")).toBe(true);
    await userEvent.click(box);
    await userEvent.keyboard("{Control>}{End}{/Control}APP_DEBUG=true{Enter}");
    await userEvent.click(screen.getByRole("button", { name: "Show the changes" }));
    expect((await screen.findAllByText("Save .env of shop.test?")).length).toBeGreaterThan(0);
    expect(asked.find((a) => a.key === "jobs.start")?.args).toEqual({ args: ["config", "save", "env:shop.test", "--staged", "0123456789abcdef0123456789abcdef"], mode: "preview" });
  });
});

describe("adding a service (ADR 0092 §5)", () => {
  it("says where its data goes, and makes it in another folder when changed", async () => {
    answers["services.list"] = () => ({ instances: [] });
    answers["sites.list"] = () => ({ sites: [], proxies: [] });
    answers["services.updates"] = () => ({ instances: [] });
    answers["services.catalog"] = () => ({
      kinds: [
        { kind: "mysql", name: "MySQL", license: "GPL-2.0-only", versions: ["9.7"], ports: [], runs_in_project: false },
        { kind: "queue", name: "Queue worker", license: "", versions: [], ports: [], runs_in_project: true },
      ],
    });
    answers["settings.get"] = () => ({ tld: "test", http: { port: 80, auto: true }, https: { port: 443, auto: true }, php_workers: 4, services_data_folder: "E:/KilnData", services_data_default: "C:/k/services" });
    answers.pick_folder = () => "F:/Databases";
    answers["jobs.start"] = () => ({ job: 1 });
    shell(<ServicesPage go={() => {}} />);
    await userEvent.click(await screen.findByRole("button", { name: "Add a service" }));
    await userEvent.click(screen.getByRole("menuitem", { name: "Add a service…" }));
    // A site's processes are added on its page, not here.
    expect(await screen.findByRole("radio", { name: /MySQL/ })).toBeTruthy();
    expect(screen.queryByRole("radio", { name: /Queue worker/ })).toBeNull();
    await userEvent.click(screen.getByRole("radio", { name: /MySQL/ }));
    expect(await screen.findByText("E:/KilnData")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Change…" }));
    expect(await screen.findByText("F:/Databases")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Add MySQL" }));
    await vi.waitFor(() => expect(asked.find((a) => a.key === "jobs.start")?.args).toMatchObject({ args: ["service", "add", "mysql", "--version", "9.7", "--data-folder", "F:/Databases"] }));
  });
});
