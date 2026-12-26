import { act, cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { CopyItem, JobEvent } from "./api";

// Moving databases in (ADR 0099), and dialogs that stay open when their command fails.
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
const send = (name: string, payload: unknown = null) => act(async () => handlers.get(name)?.forEach((h) => h({ payload })));
const says = (job: number, event: JobEvent) => send("kiln-event", { method: "job.event", params: { job, event } });

const { ToastProvider } = await import("../components/Toast");
const { ChangeProvider } = await import("./Change");
const { copyArgs, copyShare, copyStep, copyVerdict, fits, freeName, MigratePage, noCopy } = await import("./Migrate");
const { Onboarding, steps } = await import("./Onboarding");
const { DumpDialog, RestoreDialog, ServicesPage } = await import("./ServicesPage");

const shell = (page: ReactNode) =>
  render(
    <ToastProvider>
      <ChangeProvider>{page}</ChangeProvider>
    </ToastProvider>,
  );
const instance = (name: string, extra = {}) => ({ name, kind: "mysql", version: "9.7.4", ports: { mysql: 3306 }, main_port: 3306, used_by: [], web: null, databases: true, enabled: true, running: true, project: null, env: [], ...extra });
const ours = instance("mysql-9.7");
const old = instance("old", { ports: { mysql: 3307 }, main_port: 3307, external: true, version: "external" });
const item = (database: string, state: CopyItem["state"], extra = {}): JobEvent => ({ type: "item", item: { database, to: database, bytes: 10_485_760, state, ...extra } });
const args = ["migrate", "databases", "old", "mysql-9.7", "--", "shop", "blog"];
let started = 0;
const record = (events: JobEvent[] = [], finished: unknown = null) => ({ job: 5, args, mode: "apply", started: `2026-12-25 10:00:${started}`, running: !finished, finished, events });
/** Each `jobs.start`'s arguments, in order. */
const commands = () => asked.filter((a) => a.key === "jobs.start").map((a) => a.args);

beforeEach(() => {
  for (const key of Object.keys(answers)) delete answers[key];
  asked.length = 0;
  handlers.clear();
  started += 1;
  answers["jobs.list"] = () => [];
  answers["services.list"] = () => ({ supervisor_running: true, instances: [ours, old] });
  answers["sites.list"] = () => ({ parked: [], sites: [], proxies: [], skipped: [], warnings: [] });
  answers["services.updates"] = () => ({ instances: [] });
  answers["migrate.scan"] = () => ({ servers: [{ kind: "mysql", port: 3307, version: "8.4.2", program: "DBngin (mysqld.exe)", attached: "old" }], dbngin: [], dbngin_error: null, stopped: [], tools: [] });
});
afterEach(cleanup);

describe("a copy's words and figures", () => {
  it("names each database after --, and a renamed one with --as", () => {
    expect(copyArgs("old", "mysql-9.7", [{ database: "shop", to: "shop_2" }, { database: "-odd", to: "odd" }, { database: "blog", to: "blog" }])).toEqual(
      ["migrate", "databases", "old", "mysql-9.7", "--as", "shop=shop_2", "--as", "-odd=odd", "--", "shop", "-odd", "blog"],
    );
  });

  it("offers a name that is free and that Kiln can use", () => {
    expect(freeName("shop", ["shop", "SHOP_2"])).toBe("shop_3");
    expect(freeName("my shop (old)", [])).toBe("my_shop_old");
    expect(freeName("日本", ["copy"])).toBe("copy_2");
  });

  it("offers only servers that read each other's databases", () => {
    expect([fits("mysql", "mariadb"), fits("mariadb", "mysql"), fits("postgres", "postgres")]).toEqual([true, true, true]);
    expect([fits("mysql", "postgres"), fits("postgres", "mysql"), fits("mysql", "redis"), fits("redis", "mariadb")]).toEqual([false, false, false, false]);
    expect(fits("redis", "redis")).toBe(true);
  });

  it("moves on with the size of what is done, and a line seen twice changes nothing", () => {
    const lines: JobEvent[] = [item("shop", "waiting", { bytes: 30_000_000 }), item("blog", "waiting", { bytes: 10_000_000 }), item("shop", "reading"), { type: "progress", done: 5, total: 10 }];
    const half = lines.reduce(copyStep, noCopy);
    expect(copyShare(half)).toBeGreaterThan(0);
    const done = [item("shop", "verified", { bytes: 30_000_000 }), item("blog", "reading", { bytes: 10_000_000 })];
    const later = done.reduce(copyStep, half);
    expect(copyShare(later)).toBeCloseTo(0.75);
    expect([...done, ...done].reduce(copyStep, half)).toEqual(later);
    expect(copyShare(noCopy)).toBe(0);
  });

  it("calls only what was compared verified", () => {
    const of = (...states: CopyItem["state"][]) => copyVerdict(states.map((state, n) => ({ database: `db${n}`, to: `db${n}`, state })));
    expect(of("verified")).toBe("db0 is copied and verified");
    expect(of("verified", "verified")).toBe("All 2 databases are copied and verified");
    expect(of("copied")).toBe("1 copied, not verified");
    expect(of("verified", "copied", "failed", "skipped")).toBe("1 copied and verified · 1 copied, not verified · 2 not copied");
  });
});

describe("the Migrate page", () => {
  it("stops when asked, after saying what stays, and shows how each database ended", async () => {
    answers["jobs.list"] = () => [{ ...record(), stoppable: true, events: undefined }];
    answers["jobs.get"] = () => ({ ...record([item("shop", "verified", { tables: 3, rows: 7 }), item("blog", "loading"), item("crm", "waiting")]), stoppable: true });
    answers["jobs.stop"] = () => ({ stopped: true });
    shell(<MigratePage go={() => {}} />);
    await userEvent.click(await screen.findByRole("button", { name: "Stop…" }));
    expect(screen.getByText(/^What is copied stays\. What this copy has put into blog is taken away again\. The databases that wait aren't begun\. .* is as it was\.$/)).toBeTruthy();
    expect(asked.some((a) => a.key === "jobs.stop")).toBe(false);
    await userEvent.click(screen.getByRole("button", { name: "Stop" }));
    await vi.waitFor(() => expect(asked.find((a) => a.key === "jobs.stop")?.args).toEqual({ job: 5 }));
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "Stopping…" }).disabled).toBe(true);
  });

  it("doesn't begin as if no copy ran when kilnd can't say, and asks again", async () => {
    answers["jobs.list"] = () => {
      throw new Error("the pipe is busy");
    };
    shell(<MigratePage go={() => {}} />);
    expect((await screen.findByRole("alert")).textContent).toContain("Couldn't read whether a copy is running: the pipe is busy");
    expect(asked.some((a) => a.key === "migrate.scan")).toBe(false);
    answers["jobs.list"] = () => [];
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(await screen.findByRole("button", { name: "Scan again" })).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("says that looking for servers failed, and looks again", async () => {
    const scan = answers["migrate.scan"];
    answers["migrate.scan"] = () => {
      throw new Error("access denied");
    };
    shell(<MigratePage go={() => {}} />);
    expect((await screen.findByRole("alert")).textContent).toContain("Couldn't read the database servers on this PC: access denied");
    answers["migrate.scan"] = scan;
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(await screen.findByRole("button", { name: "Choose databases from old" })).toBeTruthy();
  });

  it("says what to do about a container that can't be reached, and nothing about one that can", async () => {
    const container = { in: "Docker", kind: "postgres", image: "postgres:17", running: true, port: null };
    answers["migrate.scan"] = () => ({
      servers: [{ kind: "mysql", port: 3307, version: "8.4.2", program: "the container \"shop-db\" (Docker)", attached: null }],
      dbngin: [],
      dbngin_error: null,
      containers: [{ ...container, name: "shop-db", kind: "mysql", port: 3307 }, { ...container, name: "hidden" }, { ...container, name: "old", in: "Podman", running: false }],
      stopped: [],
      tools: [],
    });
    shell(<MigratePage go={() => {}} />);
    expect(await screen.findByText("the container \"shop-db\" (Docker)")).toBeTruthy();
    expect(screen.queryByText("shop-db")).toBeNull();
    expect(screen.getByText("Publish its port on this PC")).toBeTruthy();
    expect(screen.getByText("Start it in Podman")).toBeTruthy();
  });

  it("finds a copy started before the page was opened, follows it, and says how each database ended", async () => {
    answers["jobs.list"] = () => [{ ...record(), events: undefined }];
    answers["jobs.get"] = () => record([item("shop", "waiting"), item("blog", "waiting"), item("crm", "waiting"), item("shop", "verified", { tables: 3, rows: 7 }), item("blog", "loading")]);
    answers["sites.list"] = () => ({ parked: [], sites: [{ host: "shop.test", project: "D:/Code/shop", driver: "laravel", source: "link" }], proxies: [], skipped: [], warnings: [] });
    answers["services.databases"] = () => ({ databases: [{ name: "shop", bytes: 1, used_by: [] }] });
    shell(<MigratePage go={() => {}} />);
    expect(await screen.findByText("Loading blog")).toBeTruthy();
    expect(screen.getByRole("meter").getAttribute("aria-valuetext")).toBe("1 of 3");
    expect(screen.getByText("3 tables, 7 rows")).toBeTruthy();
    expect(screen.getByText("Waiting")).toBeTruthy();
    // Nothing was started, and no server was looked for.
    expect(commands()).toEqual([]);
    expect(asked.some((a) => a.key === "migrate.scan")).toBe(false);

    await says(5, item("blog", "checking"));
    expect(screen.getByText("Checking blog")).toBeTruthy();
    // One failed, so the command ends in an error: its report is read all the same.
    await send("kiln-event", {
      method: "job.finished",
      params: {
        job: 5,
        ok: false,
        exit: 1,
        needs_confirmation: false,
        last: {
          type: "error",
          message: "2 of 3 not copied and verified; old is as it was",
          data: {
            from: "old",
            to: "mysql-9.7",
            databases: [
              { database: "shop", to: "shop", state: "verified", tables: 3, rows: 7, sites: ["shop.test"], notes: ["2 view(s) ran as an account of old"] },
              { database: "blog", to: "blog", state: "copied", differences: ["posts: 1 of 9 rows differs"], dump: "C:/k/blog.sql", sites: ["blog.test"] },
              { database: "crm", to: "crm", state: "failed", why: "mysqldump failed", sites: [] },
            ],
          },
        },
      },
    });
    expect(screen.getByRole("heading", { name: "1 copied and verified · 1 copied, not verified · 1 not copied" })).toBeTruthy();
    expect(screen.queryByRole("meter")).toBeNull();
    expect(screen.getByText("posts: 1 of 9 rows differs")).toBeTruthy();
    expect(screen.getByText("C:/k/blog.sql")).toBeTruthy();
    expect(screen.getByText("mysqldump failed")).toBeTruthy();
    expect(screen.getByText("2 view(s) ran as an account of old.")).toBeTruthy();
    // Only the verified copy's sites are offered to move, to the copy by its name.
    const sites = await screen.findByRole("region", { name: "Sites that used them" });
    expect(within(sites).queryByText("blog.test")).toBeNull();
    await userEvent.click(await within(sites).findByRole("button", { name: "Point shop.test at the copy" }));
    expect((screen.getByRole("textbox", { name: "Database" }) as HTMLInputElement).value).toBe("shop");
  });

  it("asks again when kilnd doesn't answer at first", async () => {
    answers["jobs.list"] = () => [{ ...record(), events: undefined }];
    let asks = 0;
    answers["jobs.get"] = () => {
      if (++asks === 1) throw "kilnd isn't answering";
      return record([item("shop", "loading")]);
    };
    shell(<MigratePage go={() => {}} />);
    expect(await screen.findByText("Loading shop", {}, { timeout: 4000 })).toBeTruthy();
  });

  it("doesn't guess how a copy ended that kilnd no longer knows", async () => {
    answers["jobs.list"] = () => [{ ...record(), events: undefined }];
    answers["jobs.get"] = () => record([item("shop", "verified", { tables: 3, rows: 7 }), item("blog", "loading")]);
    shell(<MigratePage go={() => {}} />);
    expect(await screen.findByText("Loading blog")).toBeTruthy();
    answers["jobs.get"] = () => {
      throw "no job 5";
    };
    await send("kiln-reconnected");
    expect(await screen.findByText("Kiln can't say how this copy ended")).toBeTruthy();
    expect(screen.getByText("Not known")).toBeTruthy();
    expect(screen.getAllByText("Copied and verified")).toHaveLength(1);
  });

  it("asks for another name only where one is taken, shows the plan, and copies what can be", async () => {
    answers["services.databases"] = ({ name }) => ({
      databases:
        name === "old"
          ? ["shop", "blog", "half", "geo"].map((n) => ({ name: n, bytes: 1_048_576, used_by: n === "shop" ? ["shop.test"] : [] }))
          : [{ name: "Shop", bytes: 1, used_by: [] }, { name: "half", bytes: 1, used_by: [], unfinished: true }],
    });
    const plan = (database: string, to: string, state: string, why: string[] = []) => ({ database, to, bytes: 1_048_576, tables: 2, state, why, notes: [] });
    let job = 0;
    answers["jobs.start"] = () => ({ job: ++job });
    answers["jobs.get"] = () =>
      job === 1
        ? {
            running: false,
            events: [],
            finished: {
              job: 1,
              ok: false,
              exit: 3,
              needs_confirmation: true,
              last: {
                type: "result",
                data: { from: "old", to: "mysql-9.7", source: "MySQL 8.4", destination: "MySQL 9.7", notes: [], databases: [plan("shop", "shop_2", "ready"), plan("blog", "blog", "ready"), plan("half", "half", "replaces"), plan("geo", "geo", "blocked", ["it uses the extension postgis"])] },
              },
            },
          }
        : record([]);
    shell(<MigratePage go={() => {}} />);
    await userEvent.click(await screen.findByRole("button", { name: "Choose databases from old" }));

    // There already, under other capitals: left out until it's wanted again, then under a name.
    const shop = (await screen.findByRole("checkbox", { name: "shop" })) as HTMLInputElement;
    expect(shop.checked).toBe(false);
    expect((screen.getByRole("checkbox", { name: "half" }) as HTMLInputElement).checked).toBe(true);
    await userEvent.click(shop);
    const name = screen.getByRole("textbox", { name: /copy it as/ }) as HTMLInputElement;
    expect(name.value).toBe("shop_2");
    await userEvent.clear(name);
    await userEvent.type(name, "BLOG");
    expect(screen.getByText("Another copy gets that name.")).toBeTruthy();
    expect((screen.getByRole("button", { name: "Show what will happen" }) as HTMLButtonElement).disabled).toBe(true);
    await userEvent.clear(name);
    await userEvent.type(name, "shop_2");
    await userEvent.click(screen.getByRole("button", { name: "Show what will happen" }));
    expect(commands()[0]).toEqual({ args: ["migrate", "databases", "old", "mysql-9.7", "--as", "shop=shop_2", "--", "shop", "blog", "half", "geo"], mode: "preview" });

    const blocked = await screen.findByRole("region", { name: "Can't be copied" });
    expect(within(blocked).getByText("It uses the extension postgis")).toBeTruthy();
    expect(screen.getByText(/Replaces Kiln's own copy that never finished/)).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Copy 3 databases" }));
    expect(commands()[1]).toEqual({ args: ["migrate", "databases", "old", "mysql-9.7", "--as", "shop=shop_2", "--", "shop", "blog", "half"], mode: "apply" });
    expect(await screen.findByText("Asking both servers…")).toBeTruthy();
  });

  it("copies between two of Kiln's own servers, chosen here or on the server's page", async () => {
    const older = instance("mysql-8.4", { version: "8.4.8", ports: { mysql: 3308 }, main_port: 3308 });
    const newest = instance("mysql-10.1", { version: "10.1.0", ports: { mysql: 3309 }, main_port: 3309 });
    const other = instance("postgres-18", { kind: "postgres", ports: { postgres: 5432 }, main_port: 5432 });
    answers["services.list"] = () => ({ supervisor_running: true, instances: [ours, older, newest, other, old] });
    answers["services.databases"] = ({ name }) => ({ databases: name === "mysql-8.4" ? [{ name: "shop", bytes: 1_048_576, used_by: ["shop.test"] }] : [] });
    answers["jobs.start"] = () => ({ job: 1 });
    answers["jobs.get"] = () => ({ running: true, events: [] });
    const go = vi.fn();
    shell(<MigratePage go={go} />);
    const own = await screen.findByRole("region", { name: "Kiln's own" });
    // PostgreSQL has no other one its databases could go into.
    expect(within(own).queryByText("postgres-18")).toBeNull();
    await userEvent.click(within(own).getByRole("button", { name: "Choose databases from mysql-8.4" }));
    const into = (await screen.findByRole("combobox", { name: "Into" })) as HTMLSelectElement;
    // Never into itself, nor into a server Kiln doesn't run; the newest first.
    expect([...into.options].map((o) => o.value)).toEqual(["mysql-10.1", "mysql-9.7"]);
    expect(screen.queryByRole("radio", { name: "Leave them there" })).toBeNull();
    cleanup();

    // From the server's page, past the result of an earlier copy, and back there.
    answers["jobs.list"] = () => [{ ...record([], { ok: true }), events: undefined }];
    shell(<MigratePage go={go} from="mysql-8.4" />);
    await userEvent.click(await screen.findByRole("button", { name: "Show what will happen" }));
    expect(commands()[0]).toEqual({ args: ["migrate", "databases", "mysql-8.4", "mysql-10.1", "--", "shop"], mode: "preview" });
    await userEvent.click(screen.getByRole("button", { name: "Back to the databases" }));
    await userEvent.click(await screen.findByRole("button", { name: "Back to mysql-8.4" }));
    expect(go).toHaveBeenLastCalledWith("service:mysql-8.4");
  });

  it("copies Redis's databases by number, only into free ones, and moves a site with all it uses", async () => {
    const cache = instance("cache", { kind: "redis", ports: { redis: 6380 }, main_port: 6380, external: true, databases: false });
    const redis = instance("redis-8.10", { kind: "redis", ports: { redis: 6379 }, main_port: 6379, databases: false });
    answers["services.list"] = () => ({ supervisor_running: true, instances: [ours, cache, redis] });
    const site = (host: string) => ({ host, project: `D:/Code/${host}`, driver: "laravel", source: "link" });
    answers["sites.list"] = () => ({ parked: [], sites: [site("shop.test"), site("blog.test")], proxies: [], skipped: [], warnings: [] });
    const numbered = (name: string, keys: number, used_by: string[] = []) => ({ name, keys, bytes: 0, used_by });
    answers["services.databases"] = ({ name }) => ({ databases: name === "cache" ? [numbered("0", 1204, ["shop.test", "blog.test"]), numbered("1", 1, ["blog.test"])] : [numbered("1", 3)] });
    answers["jobs.start"] = () => ({ job: 1 });
    answers["jobs.get"] = () => ({ running: true, events: [] });
    shell(<MigratePage go={() => {}} from="cache" />);
    const into = (await screen.findByRole("combobox", { name: "Into" })) as HTMLSelectElement;
    expect([...into.options].map((o) => o.value)).toEqual(["redis-8.10"]);
    expect(await screen.findByText("1,204 keys")).toBeTruthy();
    // Number 1 has keys there: left out, and then only another number will do.
    const one = screen.getByRole("checkbox", { name: "Database 1" }) as HTMLInputElement;
    expect(one.checked).toBe(false);
    await userEvent.click(one);
    const number = screen.getByRole("textbox", { name: /copy it into number/ }) as HTMLInputElement;
    expect(number.value).toBe("2");
    await userEvent.clear(number);
    await userEvent.type(number, "16");
    expect(screen.getByText("A number, 0 to 15.")).toBeTruthy();
    await userEvent.click(one);
    await userEvent.click(screen.getByRole("button", { name: "Show what will happen" }));
    expect(commands()[0]).toEqual({ args: ["migrate", "databases", "cache", "redis-8.10", "--", "0"], mode: "preview" });
    cleanup();

    const databases = [{ database: "0", to: "0", state: "verified", keys: 1200, expired: 4, sites: ["shop.test", "blog.test"] }];
    answers["jobs.list"] = () => [{ ...record(), events: undefined }];
    answers["jobs.get"] = () => record([], { job: 5, ok: true, exit: 0, needs_confirmation: false, last: { type: "result", data: { from: "cache", to: "redis-8.10", databases } } });
    shell(<MigratePage go={() => {}} />);
    expect(await screen.findByRole("heading", { name: "Database 0 is copied and verified" })).toBeTruthy();
    expect(screen.getByText("1,200 keys; 4 more expired meanwhile")).toBeTruthy();
    const sites = await screen.findByRole("region", { name: "Sites that used them" });
    expect(await within(sites).findByRole("button", { name: "Point shop.test at the copy" })).toBeTruthy();
    expect(within(sites).queryByRole("button", { name: "Point blog.test at the copy" })).toBeNull();
    expect(within(sites).getByText("also uses database 1 on cache, which isn't copied")).toBeTruthy();
  });

  it("says what a MongoDB's databases hold in its own words", async () => {
    const databases = [{ database: "shop", to: "shop_2", state: "verified", collections: 7, documents: 1, sites: ["shop.test"] }];
    answers["jobs.list"] = () => [{ ...record(), events: undefined }];
    answers["jobs.get"] = () => record([], { job: 5, ok: true, exit: 0, needs_confirmation: false, last: { type: "result", data: { from: "old", to: "mongodb-9", databases } } });
    shell(<MigratePage go={() => {}} />);
    expect(await screen.findByText("7 collections, 1 document")).toBeTruthy();
    expect(screen.getByText("as shop_2")).toBeTruthy();
    expect(screen.getByText(/every collection has the same documents and indexes\./)).toBeTruthy();
    // Its .env names the database apart from the address: pointing it there would lead to another `shop`.
    expect(await screen.findByText(/its \.env has to say shop_2 instead of shop/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Point shop.test at the copy" })).toBeNull();
  });

  it("says once what is worth knowing of every copy alike", async () => {
    const note = "Kiln can't tell whether something wrote to old meanwhile";
    const one = (database: string, notes: string[]) => ({ database, to: database, state: "verified", collections: 1, documents: 1, sites: [], notes });
    const databases = [one("shop", [note, "only here"]), one("blog", [note]), { database: "crm", to: "crm", state: "failed", why: "mongodump failed", sites: [], notes: [] }];
    answers["jobs.list"] = () => [{ ...record(), events: undefined }];
    answers["jobs.get"] = () => record([], { job: 5, ok: false, exit: 1, needs_confirmation: false, last: { type: "error", message: "1 of 3", data: { from: "old", to: "mongodb-9", databases } } });
    shell(<MigratePage go={() => {}} />);
    expect(await screen.findByText("Only here.")).toBeTruthy();
    expect(screen.getAllByText(`${note}.`)).toHaveLength(1);
  });

  it("starts the server to copy from when it is one of Kiln's that is stopped", async () => {
    answers["services.list"] = () => ({ supervisor_running: true, instances: [ours, instance("mysql-8.4", { running: false, enabled: false })] });
    answers["jobs.start"] = () => ({ job: 1 });
    answers["jobs.get"] = () => ({ running: true, events: [] });
    shell(<MigratePage go={() => {}} from="mysql-8.4" />);
    await userEvent.click(await screen.findByRole("button", { name: "Start mysql-8.4" }));
    expect(commands()[0].args).toEqual(["service", "start", "mysql-8.4"]);
    expect(asked.some((a) => a.key === "services.databases")).toBe(false);
  });

  it("is reached from Services, which leads back to a running copy, and from onboarding", async () => {
    const go = vi.fn();
    answers["jobs.list"] = () => [{ ...record(), events: undefined }];
    shell(<ServicesPage go={go} />);
    await userEvent.click(await screen.findByRole("button", { name: "See the running copy" }));
    expect(go).toHaveBeenCalledWith("migrate");
    cleanup();

    answers["setup.status"] = () => ({ ready: true, web: { installed: true, running: true }, php: { versions: ["8.5"], default: "8.5" }, composer: true, node: 1, ca: { exists: true, trusted: true }, hosts: { sites: 0, missing: [] }, shims_on_path: true, login_item: "app" });
    const onMigrate = vi.fn();
    shell(<Onboarding onClose={() => {}} onMigrate={onMigrate} />);
    await userEvent.click(screen.getByRole("button", { name: new RegExp(`${steps.find((s) => s.id === "projects")!.title}$`) }));
    await userEvent.click(await screen.findByRole("button", { name: "Move databases in…" }));
    expect(onMigrate).toHaveBeenCalled();
  });
});

describe("a dialog whose command failed", () => {
  const ends = (last: unknown, needs = false) => {
    answers["jobs.start"] = () => ({ job: 9 });
    answers["jobs.get"] = () => ({ running: false, events: needs ? [{ type: "preview", summary: "Load it", changes: [{ target: "shop", before: "a", after: "b" }] }, { type: "confirm", question: "Load it?" }] : [], finished: { job: 9, ok: false, exit: 1, needs_confirmation: needs, last } });
  };

  it("keeps a server's login as typed when attaching fails, and says why", async () => {
    answers["config.stage"] = () => ({ token: "ab" });
    ends({ type: "error", message: "Kiln couldn't log in to 127.0.0.1:3307 as app" });
    answers["migrate.scan"] = () => ({ servers: [{ kind: "mariadb", port: 3307, version: "11.4", program: "XAMPP (mysqld.exe)", attached: null }], dbngin: [], dbngin_error: null, stopped: [], tools: [] });
    shell(<MigratePage go={() => {}} />);
    await userEvent.click(await screen.findByRole("button", { name: "Connect to MariaDB on port 3307" }));
    await userEvent.type(screen.getByRole("textbox", { name: "User" }), "app");
    await userEvent.type(screen.getByLabelText("Password"), "wrong");
    await userEvent.click(screen.getByRole("button", { name: "Connect" }));
    expect(await screen.findByText(/couldn't log in/)).toBeTruthy();
    // The password went staged, never as an argument.
    expect(commands()[0].args).toEqual(["service", "attach", "mariadb", "--port", "3307", "--user", "app", "--password-staged", "ab"]);
    expect((screen.getByRole("textbox", { name: "User" }) as HTMLInputElement).value).toBe("app");
    expect((screen.getByLabelText("Password") as HTMLInputElement).value).toBe("wrong");
  });

  it("stays when a dump fails or no file is chosen", async () => {
    const onClose = vi.fn();
    answers.pick_save = () => null;
    shell(<DumpDialog instance={ours} onClose={onClose} />);
    await userEvent.type(screen.getByRole("textbox", { name: "Database" }), "shop");
    await userEvent.click(screen.getByRole("button", { name: "Choose where to save…" }));
    expect(commands()).toEqual([]);
    answers.pick_save = () => "D:/shop.sql";
    ends({ type: "error", message: "mysqldump failed" });
    await userEvent.click(await screen.findByRole("button", { name: "Choose where to save…" }));
    expect(await screen.findByText("mysqldump failed")).toBeTruthy();
    expect(onClose).not.toHaveBeenCalled();
    ends({ type: "result" });
    answers["jobs.get"] = () => ({ running: false, events: [], finished: { job: 9, ok: true, exit: 0, needs_confirmation: false, last: { type: "result" } } });
    await userEvent.click(screen.getByRole("button", { name: "Choose where to save…" }));
    await vi.waitFor(() => expect(onClose).toHaveBeenCalled());
    // The failure's words went with the retry.
    expect(screen.queryByText("mysqldump failed")).toBeNull();
  });

  it("comes back to a restore that was called off at its question", async () => {
    const onClose = vi.fn();
    answers.pick_sql = () => "D:/shop.sql";
    ends({ type: "result" }, true);
    shell(<RestoreDialog instance={ours} onClose={onClose} />);
    await userEvent.type(screen.getByRole("textbox", { name: "Into the database" }), "shop");
    await userEvent.click(screen.getByRole("button", { name: "Choose the .sql file…" }));
    const question = await screen.findByRole("dialog", { name: "Restore into shop?" });
    await userEvent.click(await within(question).findByRole("button", { name: "Cancel" }));
    expect(await screen.findByRole("button", { name: "Choose the .sql file…" })).toBeTruthy();
    expect(onClose).not.toHaveBeenCalled();
    expect((screen.getByRole("textbox", { name: "Into the database" }) as HTMLInputElement).value).toBe("shop");
  });
});
