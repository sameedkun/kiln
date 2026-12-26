import { beforeEach, describe, expect, it, vi } from "vitest";

// Tauri, mocked: `invoke` answers from `answers`, `listen` keeps the handler so tests can
// send the daemon's events.
const answers: Record<string, (args: Record<string, unknown>) => unknown> = {};
let handler: ((e: { payload: unknown }) => void) | null = null;
let reconnected: (() => void) | null = null;
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (command: string, args: Record<string, unknown>) => {
    const key = command === "api" ? (args.method as string) : command;
    const answer = answers[key];
    if (!answer) throw new Error(`no answer for ${key}`);
    return answer(command === "api" ? ((args.params as Record<string, unknown>) ?? {}) : args);
  }),
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async (name: string, h: (e: { payload: unknown }) => void) => {
    if (name === "kiln-reconnected") {
      reconnected = () => h({ payload: null });
      return () => (reconnected = null);
    }
    handler = h;
    return () => (handler = null);
  }),
}));

const { runJob } = await import("./api");
const { trayState } = await import("./MainApp");
const { mainPort } = await import("./Home");

const send = (method: string, params: Record<string, unknown>) => handler?.({ payload: { method, params } });

beforeEach(() => {
  for (const key of Object.keys(answers)) delete answers[key];
  handler = null;
});

describe("runJob", () => {
  it("passes on the job's lines and resolves with how it finished", async () => {
    answers["jobs.start"] = () => {
      // The job's first lines can arrive before its id does.
      queueMicrotask(() => send("job.event", { job: 7, event: { type: "note", text: "Started mailpit-1." } }));
      return { job: 7 };
    };
    answers["jobs.get"] = () => {
      setTimeout(() => {
        send("job.event", { job: 8, event: { type: "note", text: "another job" } });
        send("job.finished", { job: 7, ok: true, exit: 0, needs_confirmation: false, last: { type: "result" } });
      });
      return { running: true, finished: null, events: [] };
    };
    const lines: string[] = [];
    const end = await runJob(["service", "start", "mailpit-1"], "apply", (e) => lines.push(e.text ?? ""));
    expect(end.ok).toBe(true);
    expect(lines).toEqual(["Started mailpit-1."]);
    expect(handler).toBeNull();
  });

  it("takes the end from the job's record when it finished before its events came", async () => {
    answers["jobs.start"] = () => ({ job: 3 });
    answers["jobs.get"] = () => ({
      running: false,
      finished: { job: 3, ok: false, exit: 3, needs_confirmation: true, last: { type: "result" } },
      events: [{ type: "preview", summary: "Undo #12" }, { type: "confirm", question: "Undo it?" }],
    });
    const lines: string[] = [];
    const end = await runJob(["undo", "12"], "preview", (e) => lines.push(e.type));
    expect(end.needs_confirmation).toBe(true);
    expect(lines).toEqual(["preview", "confirm"]);
  });

  it("asks again after kilnd was away: its end isn't told twice, and one started anew doesn't know it", async () => {
    const finished = { job: 3, ok: true, exit: 0, needs_confirmation: false, last: { type: "result" } };
    const away = async (then: () => unknown) => {
      answers["jobs.start"] = () => ({ job: 3 });
      answers["jobs.get"] = () => ({ running: true, started: "10:00", finished: null, events: [] });
      const end = runJob(["undo", "12"], "apply");
      await new Promise((r) => setTimeout(r));
      answers["jobs.get"] = then;
      reconnected?.();
      return end;
    };
    expect(await away(() => ({ running: false, started: "10:00", finished, events: [] }))).toEqual(finished);
    expect(reconnected).toBeNull();
    await expect(
      away(() => {
        throw "no job 3";
      }),
    ).rejects.toThrow("started again");
    await expect(away(() => ({ running: false, started: "11:00", finished, events: [] }))).rejects.toThrow("started again");
  });

  it("asks now and then, so a lost event leaves nothing waiting (I-193)", async () => {
    const finished = { job: 3, ok: true, exit: 0, needs_confirmation: false, last: { type: "result" } };
    answers["jobs.start"] = () => ({ job: 3 });
    let asks = 0;
    answers["jobs.get"] = () => (++asks < 3 ? { running: true, started: "10:00", finished: null, events: [] } : { running: false, started: "10:00", finished, events: [{ type: "note", text: "Attached." }] });
    vi.useFakeTimers();
    try {
      const lines: string[] = [];
      const end = runJob(["service", "attach", "mysql"], "apply", (e) => lines.push(e.text ?? ""));
      await vi.advanceTimersByTimeAsync(6100);
      expect(await end).toEqual(finished);
      expect(lines).toEqual(["Attached."]);
      await vi.advanceTimersByTimeAsync(10_000);
      expect(asks).toBe(3);
    } finally {
      vi.useRealTimers();
    }
  });

  it("stops listening when the daemon refuses the job", async () => {
    answers["jobs.start"] = () => {
      throw "`kiln uninstall` can't be run through the API";
    };
    await expect(runJob(["uninstall"], "apply")).rejects.toContain("can't be run");
    expect(handler).toBeNull();
  });
});

describe("the tray icon", () => {
  const instance = (name: string, enabled: boolean, running: boolean) => ({ name, kind: "x", version: "1", ports: {}, main_port: null, used_by: [], web: null, databases: false, enabled, running, project: null, env: [] as [string, string][] });

  it("is stopped without the daemon, and says why", () => {
    expect(trayState("unreachable")).toEqual({ state: "stopped", tooltip: "Kiln: not running" });
    expect(trayState("too-old").tooltip).toContain("update Kiln");
  });

  it("asks for attention when a service that should run doesn't", () => {
    const services = { supervisor_running: true, instances: [instance("mysql-8.4", true, true), instance("redis-8", true, false), instance("pg", false, false)] };
    expect(trayState("running", services)).toEqual({ state: "attention", tooltip: "Kiln: redis-8 not running" });
  });

  it("is quiet when everything that should run does", () => {
    const services = { supervisor_running: true, instances: [instance("mysql-8.4", true, true), instance("pg", false, false)] };
    expect(trayState("running", services)).toEqual({ state: "running", tooltip: "Kiln: 1 service running" });
  });
});

describe("a service's port", () => {
  it("is the one apps connect to, not the first by name", () => {
    const mailpit = { name: "mailpit-1", kind: "mailpit", version: "1.31.6", ports: { http: 8025, smtp: 1025 }, main_port: 1025, used_by: [], web: null, databases: false, enabled: true, running: true, project: null, env: [] as [string, string][] };
    expect(mainPort(mailpit)).toBe(1025);
  });
});

describe("names and targets typed in the app (ADR 0055 §3)", async () => {
  const { siteName, proxyTarget } = await import("./api");

  it("takes site names that no command line could read as an option", () => {
    expect(siteName("Shop")).toBe("shop");
    expect(siteName("my-shop.test")).toBe("my-shop");
    for (const bad of ["-x", "--json", "a b", "shop/../x", "", "-", "a-"]) expect(siteName(bad), bad).toBeNull();
  });

  it("takes a proxy's target as a port or a loopback address with one", () => {
    expect(proxyTarget("5173")).toBe("5173");
    expect(proxyTarget("127.0.0.1:3000")).toBe("127.0.0.1:3000");
    expect(proxyTarget("http://localhost:8080")).toBe("http://localhost:8080");
    for (const bad of ["0", "70000", "example.com:80", "10.0.0.5:80", "--confirmed", "5173; rm"]) expect(proxyTarget(bad), bad).toBeNull();
  });
});

describe("a site's framework", async () => {
  const { framework } = await import("./SitesPage");
  const site = (driver: string, framework_version: string | null) =>
    ({ driver, framework_version }) as unknown as Parameters<typeof framework>[0];

  it("is a word, with its version when Kiln read one", () => {
    expect(framework(site("laravel", "12.38.1"))).toBe("Laravel 12.38");
    expect(framework(site("wordpress", "6.8.3"))).toBe("WordPress 6.8");
    expect(framework(site("php-public", null))).toBe("PHP");
  });
});

describe("the Services page's helpers (ADR 0056)", async () => {
  const { categoryOf, databaseName } = await import("./ServicesPage");

  it("groups each kind", () => {
    expect(categoryOf("mariadb")).toBe("databases");
    expect(categoryOf("redis")).toBe("cache");
    expect(categoryOf("reverb")).toBe("realtime");
    expect(categoryOf("something-new")).toBe("other");
  });

  it("leaves a site's processes to its page, and keeps Reverb a service (ADR 0092 §4)", async () => {
    const { isDevProcess } = await import("./api");
    expect(["queue", "scheduler", "vite", "dumps", "stripe", "tunnel"].every((kind) => isDevProcess({ kind }))).toBe(true);
    expect(isDevProcess({ kind: "reverb" })).toBe(false);
    expect(isDevProcess({ kind: "mysql" })).toBe(false);
  });

  it("takes database names, never options or paths", () => {
    expect(databaseName(" shop ")).toBe("shop");
    expect(databaseName("shop_test")).toBe("shop_test");
    for (const bad of ["--all", "-x", "a b", "../x", "x;drop"]) expect(databaseName(bad), bad).toBeNull();
  });
});

describe("first-run onboarding (ADR 0057)", async () => {
  const { steps, nextStep } = await import("./Onboarding");
  const fresh = {
    ready: false,
    web: { installed: false, running: false },
    php: { versions: [], default: null },
    composer: false,
    node: 0,
    ca: { exists: false, trusted: null },
    hosts: { sites: 0, missing: [] },
    shims_on_path: false,
    login_item: "none" as const,
  };
  const at = (id: string) => steps.findIndex((s) => s.id === id);

  it("walks every step on a fresh PC", () => {
    expect(steps.map((s) => s.id)).toEqual(["server", "names", "projects", "windows", "done"]);
    expect(nextStep(fresh, at("server"))).toBe(at("names"));
    expect(nextStep(fresh, at("names"))).toBe(at("projects"));
  });

  it("skips what's already done", () => {
    const halfway = { ...fresh, web: { installed: true, running: true }, php: { versions: ["8.4.27"], default: "8.4.27" }, ca: { exists: true, trusted: true } };
    // Site names come next: Kiln answering every name, offered before any project (point 11).
    expect(nextStep(halfway, at("server"))).toBe(at("names"));
    expect(nextStep({ ...halfway, wildcard_dns: true }, at("server"))).toBe(at("projects"));
    const finished = { ...halfway, wildcard_dns: true, hosts: { sites: 2, missing: [] }, shims_on_path: true, login_item: "app" as const };
    expect(nextStep(finished, at("server"))).toBe(at("done"));
    // One of a step's two changes isn't the step.
    expect(nextStep({ ...finished, login_item: "none" as const }, at("server"))).toBe(at("windows"));
  });

  it("doesn't count HTTPS done while Windows doesn't trust the CA", () => {
    const names = steps[at("names")];
    expect(names.done({ ...fresh, wildcard_dns: true, ca: { exists: true, trusted: false } })).toBe(false);
    expect(names.done({ ...fresh, wildcard_dns: true, ca: { exists: true, trusted: true } })).toBe(true);
  });
});

describe("history, doctor and settings (ADR 0058)", async () => {
  const { byDay, dayOf, byArea } = await import("./HistoryDoctor");
  const { portError } = await import("./Pages");
  const now = new Date(2026, 10, 13, 15, 0);
  const op = (id: number, at: Date | null) => ({ id, at_ms: at ? at.getTime() : null, state: "in effect", kind: "x", description: `op ${id}` });

  it("names days relative to today", () => {
    expect(dayOf(new Date(2026, 10, 13, 0, 5).getTime(), now)).toBe("Today");
    expect(dayOf(new Date(2026, 10, 12, 23, 59).getTime(), now)).toBe("Yesterday");
    expect(dayOf(null, now)).toBe("Earlier");
  });

  it("groups operations by day, keeping their order", () => {
    const groups = byDay([op(3, new Date(2026, 10, 13, 9)), op(2, new Date(2026, 10, 13, 8)), op(1, new Date(2026, 10, 12, 8))], now);
    expect(groups.map(([day, ops]) => [day, ops.map((o) => o.id)])).toEqual([
      ["Today", [3, 2]],
      ["Yesterday", [1]],
    ]);
  });

  it("groups findings by area in the doctor's order", () => {
    const f = (area: string, message: string) => ({ area, status: "ok" as const, message });
    expect(byArea([f("web", "a"), f("php", "b"), f("web", "c")]).map(([a, g]) => [a, g.length])).toEqual([
      ["web", 2],
      ["php", 1],
    ]);
  });

  it("checks a typed port", () => {
    expect(portError("8080")).toBeUndefined();
    expect(portError("0")).toBeDefined();
    expect(portError("70000")).toBeDefined();
    expect(portError("80a")).toBeDefined();
    expect(portError("")).toBeDefined();
  });
});

describe("log lines (ADR 0059)", async () => {
  const { parseLine, parseLines, levelOf } = await import("./LogsPage");

  it("reads Caddy's JSON", () => {
    const line = parseLine('{"level":"error","ts":1794570330.03,"logger":"http","msg":"listen failed","address":":80"}');
    expect(line?.level).toBe("error");
    expect(line?.text).toBe("http: listen failed  address=:80");
    expect(line?.time).toMatch(/^\d\d:\d\d:\d\d$/);
  });

  it("reads Laravel's lines and joins its stack traces", () => {
    const lines = parseLines(["[2026-11-13 10:00:01] local.ERROR: Boom {\"exception\":\"x\"}", "[stacktrace]", "#0 /app/index.php(1): run()", "#1 {main}", '"}', "[2026-11-13 10:00:02] local.INFO: fine"]);
    expect(lines).toHaveLength(2);
    expect(lines[0]).toMatchObject({ time: "10:00:01", level: "error" });
    expect(lines[0].text.split("\n")).toHaveLength(5);
    expect(lines[1]).toMatchObject({ level: "info", text: "fine" });
  });

  it("reads PHP's error log", () => {
    expect(parseLine("[13-Nov-2026 10:00:00 UTC] PHP Warning:  Undefined variable $x in /a.php on line 3")?.level).toBe("warn");
    expect(parseLine("[13-Nov-2026 10:00:00 UTC] PHP Fatal error:  Uncaught Error")?.level).toBe("error");
    expect(parseLine("[13-Nov-2026 10:00:00 UTC] PHP Deprecated:  old")?.level).toBe("info");
  });

  it("reads Kiln's own logs and timestamped service lines", () => {
    expect(parseLine("2026-11-13 11:57:55.123456789 +00:00:00 repaired: the web server")?.text).toBe("repaired: the web server");
    expect(parseLine("1794570330 8.4 :9200 failed (non-zero exit); restarting in 500 ms")?.text).toMatch(/^8\.4 :9200/);
    expect(parseLine("2026-11-13T10:00:00.123456Z 0 [Warning] [MY-010068] [Server] CA certificate is self signed.")?.level).toBe("warn");
    expect(parseLine("2026-11-13T10:00:00.123456Z 0 [System] [MY-010931] ready for connections.")?.level).toBe("info");
    expect(parseLine("1234:M 13 Nov 2026 10:00:00.123 # WARNING overcommit")?.level).toBe("warn");
  });

  it("shows anything else as it is", () => {
    expect(parseLine("plain words")).toEqual({ time: "", level: "info", text: "plain words" });
    expect(parseLine("something ERROR happened")?.level).toBe("error");
    expect(levelOf("CRITICAL")).toBe("error");
    expect(levelOf("notice")).toBe("info");
  });
});

describe("fixes from the user's run (P4C-01)", async () => {
  const { parseLine } = await import("./LogsPage");
  const { fewNames } = await import("./hooks");
  const { addsNames, progressText } = await import("./Change");

  it("reads artisan's queue and schedule lines", () => {
    expect(parseLine("   INFO  Processing jobs from the [default] queue.")).toEqual({ time: "", level: "info", text: "Processing jobs from the [default] queue." });
    expect(parseLine("  2026-11-14 10:00:00 App\\Jobs\\Send ........ 12ms FAIL")).toMatchObject({ time: "10:00:00", level: "error" });
    expect(parseLine("  2026-11-14 10:00:00 App\\Jobs\\Send ........ RUNNING")?.text).toBe("App\\Jobs\\Send · RUNNING");
  });

  it("lists two names and a count", () => {
    expect(fewNames(["a.test"])).toBe("a.test");
    expect(fewNames(["a.test", "b.test", "c.test"])).toBe("a.test, b.test, c.test");
    expect(fewNames(["a.test", "b.test", "c.test", "d.test", "e.test"])).toBe("a.test, b.test and 3 more");
  });

  it("knows which changes add names for the hosts file", () => {
    expect(addsNames(["link", "shop", "--path", "D:\\shop"])).toBe(true);
    expect(addsNames(["park", "D:\\Laravel"])).toBe(true);
    expect(addsNames(["tool", "add", "adminer"])).toBe(true);
    expect(addsNames(["tool", "remove", "adminer"])).toBe(false);
    expect(addsNames(["service", "stop", "mysql-9.7"])).toBe(false);
    // A dev process has no name of its own (the third run's point 13); a service may.
    expect(addsNames(["service", "add", "queue", "--project", "D:\\shop", "--name", "queue-shop-2"])).toBe(false);
    expect(addsNames(["service", "add", "mailpit", "--version", "1.27"])).toBe(true);
  });

  it("never asks about a preview that changes nothing", async () => {
    const { changesNothing } = await import("./Change");
    const preview = (before: string | null, after: string | null) => [{ type: "preview" as const, summary: "s", changes: [{ target: "hosts", before, after }] }];
    expect(changesNothing([{ type: "confirm", question: "Load it?" }])).toBe(false);
    expect(changesNothing(preview(null, null))).toBe(true);
    expect(changesNothing(preview("127.0.0.1 a.test", "127.0.0.1 a.test"))).toBe(true);
    expect(changesNothing(preview("127.0.0.1 a.test", "127.0.0.1 a.test\n127.0.0.1 b.test"))).toBe(false);
  });

  it("says what a change of nothing found, instead of a dialog (P4G-05)", async () => {
    const { nothingText } = await import("./Change");
    const note = (text: string) => ({ type: "note" as const, text });
    expect(nothingText([note("D:\\Code\\blatui\\.env already points at mysql-9.7."), note("The database blatui is already on mysql-9.7.")])).toBe(
      "D:\\Code\\blatui\\.env already points at mysql-9.7. The database blatui is already on mysql-9.7.",
    );
    expect(nothingText([note("Nothing was changed.")])).toBe("Nothing needs changing.");
    expect(nothingText([])).toBe("Nothing needs changing.");
  });

  it("shows a list's change as what it adds and removes", async () => {
    const { listChange } = await import("./Change");
    const path = listChange({ target: "HKCU\\Environment\\Path (your user PATH)", before: "C:\\a;C:\\b", after: "C:\\kiln\\shims;C:\\a;C:\\b" });
    expect(path).toEqual({ added: ["C:\\kiln\\shims"], removed: [], moved: false, after: ["C:\\kiln\\shims", "C:\\a", "C:\\b"] });
    const hosts = listChange({ target: "C:\\Windows\\System32\\drivers\\etc\\hosts", before: "127.0.0.1 a.test\n127.0.0.1 old.test", after: "127.0.0.1 a.test\n127.0.0.1 b.test" });
    expect(hosts).toMatchObject({ added: ["127.0.0.1 b.test"], removed: ["127.0.0.1 old.test"] });
    expect(listChange({ target: "C:\\shop\\.env", before: "APP_URL=http://shop.test", after: "APP_URL=https://shop.test" })).toBeNull();
    expect(listChange({ target: "PATH", before: "C:\\a;C:\\b", after: "C:\\b;C:\\a" })?.moved).toBe(true);
  });

  it("says a download's progress in a few words", () => {
    expect(progressText({ type: "progress", label: "Downloading mysql.zip", done: 34 * 1_048_576, total: 120 * 1_048_576 })).toBe("Downloading mysql.zip · 34 of 120 MB");
  });
});

describe("a site's processes (ADR 0069)", async () => {
  const { siteInstances, nextWorkerName } = await import("./SitePage");
  const inst = (name: string, kind: string, project = "D:/shop") => ({ name, kind, version: "1", ports: {}, main_port: null, used_by: [], web: null, databases: false, enabled: true, running: true, project, env: [] as [string, string][] });

  it("names a site's processes in order, numbering extra queue workers", () => {
    const all = [inst("queue-shop-10", "queue"), inst("vite-shop", "vite"), inst("queue-shop-2", "queue"), inst("queue-shop", "queue"), inst("queue-blog", "queue", "D:/blog")];
    expect(siteInstances(all, "D:/shop").map((p) => [p.instance.name, p.label])).toEqual([
      ["queue-shop", "Queue worker"],
      ["queue-shop-2", "Queue worker 2"],
      ["queue-shop-10", "Queue worker 3"],
      ["vite-shop", "Vite"],
    ]);
  });

  it("picks the next free worker name, up to eight", () => {
    expect(nextWorkerName([])).toBeNull();
    expect(nextWorkerName([inst("queue-shop", "queue")])).toBe("queue-shop-2");
    expect(nextWorkerName([inst("queue-shop", "queue"), inst("queue-shop-3", "queue")])).toBe("queue-shop-2");
    const eight = [inst("queue-shop", "queue"), ...[2, 3, 4, 5, 6, 7, 8].map((n) => inst(`queue-shop-${n}`, "queue"))];
    expect(nextWorkerName(eight)).toBeNull();
  });
});

describe("a new site from a template (ADR 0070)", async () => {
  const { newArgs, templates, templateFor, frameworks } = await import("./NewSiteDialog");

  it("offers the CLI's templates, Laravel first", () => {
    expect(templates.map((t) => t.id)).toEqual(["laravel", "react", "vue", "livewire", "symfony", "wordpress", "empty"]);
    expect(frameworks.map((f) => f.id)).toEqual(["laravel", "symfony", "wordpress", "empty"]);
  });

  it("makes a template from a framework, and from Laravel with a starter kit (P4D-03)", () => {
    expect(templateFor("laravel", "")).toBe("laravel");
    expect(templateFor("laravel", "vue")).toBe("vue");
    expect(templateFor("wordpress", "")).toBe("wordpress");
    expect(templateFor("symfony", "react")).toBe("symfony");
    for (const f of frameworks) expect(templates.some((t) => t.id === templateFor(f.id, ""))).toBe(true);
  });

  it("passes only what was chosen", () => {
    expect(newArgs({ name: "shop", template: "laravel", folder: "D:\\Code", php: "", secure: false, db: "" })).toEqual(["new", "shop", "--template", "laravel", "--path", "D:\\Code"]);
    expect(newArgs({ name: "shop", template: "react", folder: "D:\\Code", php: "8.4", secure: true, db: "mysql-8.4" })).toEqual([
      "new",
      "shop",
      "--template",
      "react",
      "--path",
      "D:\\Code",
      "--php",
      "8.4",
      "--secure",
      "--db",
      "mysql-8.4",
    ]);
  });
});

describe("setting up a cloned project (ADR 0080)", async () => {
  const { initArgs } = await import("./SitesPage");
  it("passes only the choices made; a seed only with a database of Kiln's", () => {
    expect(initArgs({ folder: "C:\code\shop", db: "", secure: false, seed: true, build: true })).toEqual(["init", "C:\code\shop"]);
    expect(initArgs({ folder: "C:\code\shop", db: "mysql-8.4", secure: true, seed: true, build: false })).toEqual([
      "init",
      "C:\code\shop",
      "--db",
      "mysql-8.4",
      "--secure",
      "--seed",
      "--no-build",
    ]);
  });
});

describe("a site's checks (ADR 0081)", async () => {
  const { fixWay, worstFirst } = await import("./SiteCheck");
  it("runs init and env use through their preview, the rest after asking", () => {
    expect(fixWay(["init", "C:\code\shop"])).toBe("preview");
    expect(fixWay(["env", "use", "mysql-8.4", "--project", "C:\code\shop"])).toBe("preview");
    expect(fixWay(["service", "start", "mysql-8.4"])).toBe("ask");
    expect(fixWay(["db", "create", "mysql-8.4", "shop"])).toBe("ask");
    // The doctor's fixes: those that ask first show their preview, the rest just run.
    expect(fixWay(["shims", "install"])).toBe("preview");
    expect(fixWay(["hosts", "sync"])).toBe("preview");
    expect(fixWay(["web", "start"])).toBe("ask");
  });
  it("puts problems first, keeping the doctor's order otherwise", () => {
    const f = (message: string, status: "ok" | "info" | "warn" | "fail") => ({ area: "project", status, message });
    expect(worstFirst([f("a", "ok"), f("b", "warn"), f("c", "fail"), f("d", "warn")]).map((x) => x.message)).toEqual(["c", "b", "d", "a"]);
  });
});

describe("wiring a WordPress site (ADR 0082)", async () => {
  const { wireText } = await import("./ServicesPage");
  it("says which file changes", () => {
    expect(wireText("wordpress", "mysql")).toMatch(/^Kiln sets the constants in the site's wp-config.php/);
    expect(wireText("wordpress", "redis")).toMatch(/Redis Object Cache plugin/);
    expect(wireText("wordpress-bedrock", "mariadb")).toMatch(/WordPress's keys in the site's .env/);
    expect(wireText("laravel", "mysql")).toMatch(/^Kiln sets the keys in the site's .env/);
  });
});

describe("a site's other names (ADR 0083)", async () => {
  const { fullName, validName } = await import("./SiteNames");
  const { addsNames } = await import("./Change");
  it("writes a short name under the TLD and checks its labels", () => {
    expect(fullName("Admin", "test")).toBe("admin.test");
    expect(fullName("api.shop.test", "test")).toBe("api.shop.test");
    expect(validName("api.shop")).toBe(true);
    for (const bad of ["-api", "api-", "a b", "a..b", "x_y", ""]) expect(validName(bad)).toBe(false);
  });
  it("offers the hosts file after adding one, not after removing one", () => {
    expect(addsNames(["domain", "add", "shop.test", "admin"])).toBe(true);
    expect(addsNames(["domain", "remove", "shop.test", "admin.test"])).toBe(false);
  });
});

describe("a site's commands (ADR 0084)", async () => {
  const { splitCommand, commandError } = await import("./SiteCommands");
  const has = { host: "shop.test", artisan: true, scripts: ["test"], tools: ["pest", "pint"], suggested: [] };
  it("splits a typed command, keeping quoted words", () => {
    expect(splitCommand(`artisan tinker --execute "User::count()"  `)).toEqual(["artisan", "tinker", "--execute", "User::count()"]);
    expect(splitCommand("")).toEqual([]);
  });
  it("takes artisan, composer and the site's vendor/bin tools only", () => {
    expect(commandError(["artisan", "about"], has)).toBeNull();
    expect(commandError(["composer", "test"], has)).toBeNull();
    expect(commandError(["pest"], has)).toBeNull();
    expect(commandError(["vendor/bin/pint", "--test"], has)).toBeNull();
    expect(commandError(["php", "-v"], has)).toMatch(/artisan, composer or a tool in vendor\/bin \(pest, pint\)/);
    expect(commandError(["artisan"], { ...has, artisan: false })).toBe("This site has no artisan.");
  });
});

describe("how a site's command ended (ADR 0084)", async () => {
  const { endText } = await import("./SiteCommands");
  it("tells done, stopped and failed apart", () => {
    expect(endText({ ok: true, last: { type: "result" } })).toEqual({ tone: "ok", text: "Done (exit code 0)." });
    expect(endText({ ok: false, last: { type: "error", message: "stopped" } })).toEqual({ tone: "neutral", text: "Stopped." });
    expect(endText({ ok: false, last: { type: "error", message: "`artisan test` exited with code 1" } }).tone).toBe("bad");
  });
  it("doesn't repeat the command shown beside it (P4G-03)", () => {
    expect(endText({ ok: false, last: { type: "error", message: "`artisan optimize:clear` exited with code 1" } })).toEqual({ tone: "bad", text: "Failed (exit code 1)." });
    expect(endText({ ok: false, last: { type: "error", message: "no PHP for shop.test" } }).text).toBe("no PHP for shop.test");
  });
});

describe("the fourth run's wording (P4G-08, P4G-09)", async () => {
  const { workersText, toggledText, processLabel } = await import("./SitePage");
  const { downLabel } = await import("./Home");
  const { signIn } = await import("./ServicePage");
  it("says a stopped queue's new worker waits for Start", () => {
    expect(workersText("blatui.test", 2, true)).toBe("blatui.test runs 2 queue workers now.");
    expect(workersText("blatui.test", 2, false)).toBe("blatui.test has 2 queue workers, stopped: Start runs them.");
    expect(workersText("blatui.test", 1, false)).toContain("1 queue worker,");
    // Start on two workers: one toast, not one each (the fifth run's point 9).
    expect(toggledText("Started", ["queue-blatui", "queue-blatui-2"], "queue worker", "blatui.test")).toBe("Started blatui.test's 2 queue workers.");
    expect(toggledText("Stopped", ["queue-blatui"], "queue worker", "blatui.test")).toBe("Stopped queue-blatui.");
    // A worker the supervisor keeps restarting says so (I-94).
    const worker = { name: "queue-blatui", kind: "queue", version: "13", ports: {}, main_port: null, used_by: [], web: null, databases: false, enabled: true, running: false, project: null, env: [] };
    expect(downLabel({ ...worker, failing: true })).toBe("Keeps crashing");
    expect(downLabel(worker)).toBe("Not running");
    expect(processLabel({ ...worker, running: true }, 1, 2)).toBe("1 of 2 keep crashing");
    expect(processLabel(worker, 2, 2)).toBe("Keeps crashing");
    expect(processLabel({ ...worker, running: true }, 0, 2)).toBeUndefined();
  });
  it("shows a console's sign-in only where the keys are its login", () => {
    expect(signIn([["AWS_ACCESS_KEY_ID", "rustfsadmin"], ["AWS_SECRET_ACCESS_KEY", "rustfsadmin"]])).toEqual([["Console sign-in", "rustfsadmin / rustfsadmin"]]);
    expect(signIn([["REDIS_HOST", "127.0.0.1"]])).toEqual([]);
  });
});

describe("file links in a site's log (ADR 0085)", async () => {
  const { linkPaths } = await import("../components/LogView");
  it("picks out a PHP file at a line, either way PHP writes it", () => {
    const line = String.raw`Class not found at C:\Sites\shop\app\X.php:42 then #0 C:\Sites\shop\vendor\y.php(17): z()`;
    const pieces = linkPaths(line);
    const links = pieces.filter((p) => "path" in p);
    expect(links).toEqual([
      { text: String.raw`C:\Sites\shop\app\X.php:42`, path: String.raw`C:\Sites\shop\app\X.php`, line: 42 },
      { text: String.raw`C:\Sites\shop\vendor\y.php(17)`, path: String.raw`C:\Sites\shop\vendor\y.php`, line: 17 },
    ]);
    expect(pieces.map((p) => p.text).join("")).toBe(line);
    const plain = String.raw`no file here, nor C:\x.txt:4`;
    expect(linkPaths(plain)).toEqual([{ text: plain }]);
  });
});

describe("what a snapshot is (ADR 0086)", async () => {
  const { snapshotKind } = await import("./ServicePage");
  it("says yours, kept, or Kiln's and why", () => {
    expect(snapshotKind({ kind: "taken" })).toBe("Yours");
    expect(snapshotKind({})).toBe("Yours");
    expect(snapshotKind({ kind: "kept" })).toBe("Kept");
    expect(snapshotKind({ kind: "auto", reason: "before-migrate" })).toBe("Before migrations");
    expect(snapshotKind({ kind: "auto", reason: "daily" })).toBe("Daily");
  });
});

describe("notifications (ADR 0087)", async () => {
  const { unread, ago } = await import("./Notifications");
  const n = (id: number) => ({ id, at: 0, kind: "mail", title: "", body: "" });
  it("counts the ones newer than the newest seen", () => {
    expect(unread([n(5), n(4), n(3)], 3)).toBe(2);
    expect(unread([n(5)], 5)).toBe(0);
    expect(unread([], 0)).toBe(0);
  });
  it("says how long ago, briefly", () => {
    expect(ago(1000, 1030)).toBe("just now");
    expect(ago(1000, 1000 + 5 * 60)).toBe("5 min ago");
    expect(ago(1000, 1000 + 3 * 3600)).toBe("3 h ago");
  });
});

describe("Xdebug's modes (ADR 0088)", async () => {
  const { toggledModes } = await import("./RuntimePages");
  it("toggles one mode, in Kiln's order", () => {
    expect(toggledModes(["debug"], "profile", true)).toEqual(["debug", "profile"]);
    expect(toggledModes(["trace", "debug"], "profile", true)).toEqual(["debug", "profile", "trace"]);
    expect(toggledModes(["debug", "profile"], "debug", false)).toEqual(["profile"]);
  });
});

describe("config backups (ADR 0089)", async () => {
  const { backupTime } = await import("./ConfigEditor");
  it("reads a backup's name as its time", () => {
    const there = new Date(Date.UTC(2026, 10, 15, 9, 30));
    const local = `2026-11-${there.getDate()} ${String(there.getHours()).padStart(2, "0")}:${String(there.getMinutes()).padStart(2, "0")}:00`;
    expect(backupTime("20261115-093000.bak")).toBe(local);
    expect(backupTime("20261115-093000-2.bak")).toBe(local);
    expect(backupTime("odd.bak")).toBe("odd.bak");
  });
});

describe("attaching a server Kiln doesn't run (ADR 0091)", async () => {
  const { attachArgs } = await import("./ServicesPage");
  it("passes only what's given, and never the password itself", () => {
    expect(attachArgs({ kind: "mysql", port: "3306", name: "", user: "" }, null)).toEqual(["service", "attach", "mysql", "--port", "3306"]);
    const full = attachArgs({ kind: "postgres", port: "5432", name: "herd-pg", user: "postgres" }, "abc");
    expect(full).toEqual(["service", "attach", "postgres", "--port", "5432", "--name", "herd-pg", "--user", "postgres", "--password-staged", "abc"]);
    expect(full.join(" ")).not.toMatch(/--password /);
  });
});

describe("aliases under their project (the third run's point 15)", async () => {
  const { mainSites } = await import("./SitesPage");
  const site = (host: string, extra: Record<string, unknown> = {}) =>
    ({ host, source: "link", aliases: [], ...extra }) as unknown as import("./api").Site;
  it("lists a main site once, its other names under it", () => {
    const all = [site("shop.test", { aliases: [{ host: "admin.shop.test", from: "kiln" }] }), site("admin.shop.test", { source: "alias", alias_of: "shop.test" })];
    expect(mainSites(all).map((s) => s.host)).toEqual(["shop.test"]);
  });
  it("keeps an alias whose main site isn't listed", () => {
    expect(mainSites([site("lost.test", { source: "alias", alias_of: "gone.test" })]).map((s) => s.host)).toEqual(["lost.test"]);
  });
});
