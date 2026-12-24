// A fake kilnd for the dev harness (see main.ts): the read methods answer from a small
// world, and `jobs.start` plays a change as kilnd's jobs do: its lines as `job.event`, a
// download's progress, a preview and its question, then `job.finished` and `state.changed`.
// Shapes follow api.ts (the CLI's `--json` data). It models what the pages need, not Kiln.
import { emit } from "@tauri-apps/api/event";
import type {
  AppSettings,
  Instance,
  JobEvent,
  JobFinished,
  KilnSettings,
  Operation,
  Proxy,
  SetupStatus,
  Site,
} from "../app/api";
import { demoEnvUse, demoHistory, demoInstances, demoProxies, demoReads, demoSites } from "./demo";

type Scenario = "shopchan" | "demo" | "fresh";

interface World {
  parked: string[];
  sites: Site[];
  proxies: Proxy[];
  instances: Instance[];
  settings: KilnSettings;
  app: AppSettings;
  /** Names in Kiln's hosts-file block. */
  hosts: string[];
  web: { installed: boolean; running: boolean };
  php: string[];
  composer: boolean;
  ca: { exists: boolean; trusted: boolean | null };
  shims: boolean;
  login: "app" | "daemon" | "other" | "none";
  history: Operation[];
  notifications: { id: number; at: number; kind: string; title: string; body: string }[];
}

/** This Kiln, and a newer one when asked now or the page is opened with `?update`. */
const kilnUpdate = (now: boolean) => {
  const newer = now || new URLSearchParams(location.search).has("update");
  return { version: "0.1.2", checking: true, latest: newer ? "v0.1.3" : "v0.1.2", update: newer, can_install: true, error: null, page: "https://github.com/sameedkun/kiln/releases" };
};

interface Script {
  /** Lines it prints first. */
  lines?: JobEvent[];
  /** A download: its label and size in bytes. */
  download?: { label: string; total: number };
  /** A command that asks first: what it would change. */
  preview?: { summary: string; changes: { target: string; before: string | null; after: string | null }[] };
  question?: string;
  /** Makes the change; may return the result's data. */
  apply?: () => unknown;
  fail?: string;
}

const DIR = "C:\\Users\\you\\AppData\\Local\\Kiln";
const SHOP = "D:\\Code\\shopchan";
const PATH_BEFORE = [
  "C:\\Users\\you\\AppData\\Local\\Microsoft\\WindowsApps",
  "C:\\Users\\you\\AppData\\Local\\Programs\\Microsoft VS Code\\bin",
  "C:\\Users\\you\\AppData\\Roaming\\npm",
  "C:\\Users\\you\\.cargo\\bin",
  "C:\\Users\\you\\AppData\\Local\\Programs\\Git\\cmd",
  "C:\\Users\\you\\.dotnet\\tools",
  "C:\\Users\\you\\go\\bin",
];

function site(host: string, project: string, extra: Partial<Site> = {}): Site {
  return {
    host,
    url: `https://${host}`,
    driver: "laravel",
    framework: "laravel",
    document_root: `${project}\\public`,
    secure: true,
    source: "link",
    parked_in: null,
    php: { version: "8.5.1", pinned: null, from_project: false, fell_back: false },
    in_hosts: true,
    project,
    framework_version: "13.2.0",
    git_branch: "main",
    group: null,
    domain: false,
    aliases: [],
    node: { version: "24.11.0", asked_by: null, asks_for: null, fell_back: false },
    ...extra,
  };
}

function instance(name: string, kind: string, extra: Partial<Instance> = {}): Instance {
  return { name, kind, version: "", ports: {}, main_port: null, used_by: [], web: null, databases: false, enabled: true, running: true, project: null, env: [], ...extra };
}

function world(scenario: Scenario, dns: boolean): World {
  const base: World = {
    parked: [],
    sites: [],
    proxies: [],
    instances: [],
    settings: { tld: "test", http: { port: 80, auto: true }, https: { port: 443, auto: true }, php_workers: 4, mcp_allow_changes: false, check_kiln_updates: true, wildcard_dns: dns, services_data_folder: null as string | null, services_data_default: `${DIR}\\services` },
    app: { start_in: "window", close_notice_shown: true, onboarding_dismissed: scenario !== "fresh", toasts_off: false },
    hosts: [],
    web: { installed: false, running: false },
    php: [],
    composer: false,
    ca: { exists: false, trusted: null },
    shims: false,
    login: "none",
    history: [],
    notifications: [],
  };
  if (scenario === "fresh") return base;
  const now = Date.now();
  const ready = { web: { installed: true, running: true }, composer: true, ca: { exists: true, trusted: true }, shims: true, login: "app" as const };
  if (scenario === "demo") {
    return { ...base, ...ready, sites: demoSites(site), proxies: demoProxies, instances: demoInstances(instance), php: ["8.5.1", "8.4.29", "8.3.36"], history: demoHistory(now) };
  }
  return {
    ...base,
    sites: [
      site("shopchan.test", SHOP, { aliases: [{ host: "admin.shopchan.test", from: "kiln" }] }),
      site("admin.shopchan.test", SHOP, { source: "alias", alias_of: "shopchan.test", domain: true, aliases: [] }),
      site("pma.test", `${DIR}\\tools\\phpmyadmin\\phpMyAdmin-5.2.3-english`, { secure: false, url: "http://pma.test", driver: "php", framework: "php", framework_version: null, git_branch: null, tool: { name: "phpmyadmin", display: "phpMyAdmin" } }),
      site("adminer.test", `${DIR}\\tools\\adminer\\adminer-6.2.0`, { secure: false, url: "http://adminer.test", driver: "php", framework: "php", framework_version: null, git_branch: null, tool: { name: "adminer", display: "Adminer" } }),
    ],
    proxies: [
      { host: "mailpit.test", url: "https://mailpit.test", target: "127.0.0.1:8025", in_hosts: true },
      { host: "pgadmin.test", url: "http://pgadmin.test", target: "127.0.0.1:5050", in_hosts: true },
    ],
    instances: [
      instance("mysql-9.7", "mysql", {
        version: "9.7.0",
        ports: { mysql: 3306 },
        main_port: 3306,
        used_by: ["shopchan.test"],
        databases: true,
        env: [
          ["DB_CONNECTION", "mysql"],
          ["DB_HOST", "127.0.0.1"],
          ["DB_PORT", "3306"],
        ],
      }),
      instance("mailpit-1", "mailpit", { version: "1.27.10", ports: { smtp: 1025, http: 8025 }, main_port: 1025, web: "mailpit.test" }),
      instance("queue-shopchan", "queue", { version: "13.2.0", project: SHOP, running: false }),
      // Its artisan exits at once, so the supervisor keeps restarting it (I-94).
      instance("queue-shopchan-2", "queue", { version: "13.2.0", project: SHOP, running: false, failing: true }),
      instance("scheduler-shopchan", "scheduler", { version: "13.2.0", project: SHOP }),
    ],
    hosts: ["shopchan.test", "admin.shopchan.test", "mailpit.test"],
    web: { installed: true, running: true },
    php: ["8.5.1"],
    composer: true,
    ca: { exists: true, trusted: true },
    shims: true,
    login: "app",
    history: [
      { id: 14, at_ms: now - 600_000, state: "in effect", kind: "service_add", description: "Run scheduler-shopchan for D:\\Code\\shopchan" },
      { id: 13, at_ms: now - 900_000, state: "in effect", kind: "hosts_block", description: "Point 3 name(s) under .test at this computer" },
      { id: 12, at_ms: now - 3_600_000, state: "in effect", kind: "link", description: "Link shopchan.test" },
    ],
    notifications: [{ id: 1, at: now / 1000 - 120, kind: "mail", title: "Mail caught: Welcome to Shopchan", body: "From hello@shopchan.test to a@example.test, in mailpit-1" }],
  };
}

/** Every name Kiln serves: what the hosts file would need. */
const names = (w: World) => [...w.sites.map((s) => s.host), ...w.proxies.map((p) => p.host)];
const resolves = (w: World, host: string) => w.settings.wildcard_dns === true || w.hosts.includes(host);
const block = (list: string[]) => (list.length ? list.map((n) => `127.0.0.1 ${n}`).join("\n") : null);

function setup(w: World): SetupStatus {
  const all = names(w);
  return {
    ready: w.web.installed && w.web.running && w.php.length > 0,
    web: w.web,
    php: { versions: w.php, default: w.php[0] ?? null },
    composer: w.composer,
    node: 1,
    ca: w.ca,
    hosts: { sites: all.length, missing: all.filter((n) => !resolves(w, n)) },
    wildcard_dns: w.settings.wildcard_dns,
    shims_on_path: w.shims,
    login_item: w.login,
  };
}

/** A service or process's log, as the supervisor writes it. */
/** A dev process's log in Kiln's processes folder, a service's beside its data (ADR 0092 §3). */
function logPath(i: { name: string; project: string | null }): string {
  return `${DIR}\\${i.project ? "processes" : "services"}\\${i.name}\\${i.name}.log`;
}

function logLines(name: string): string[] {
  if (name.startsWith("queue")) {
    return [
      "  2026-12-07 10:41:02 App\\Jobs\\SendWelcomeMail ............ RUNNING",
      "  2026-12-07 10:41:02 App\\Jobs\\SendWelcomeMail ............ 38.21ms DONE",
      "  2026-12-07 10:44:19 App\\Jobs\\SyncInventory .............. RUNNING",
      "  2026-12-07 10:44:21 App\\Jobs\\SyncInventory .............. 1s FAIL",
      "[kiln] queue-shopchan exited with code 1; restarting in 2 s",
    ];
  }
  if (name.startsWith("scheduler")) {
    return ["  2026-12-07 10:45:00 Running ['artisan' inventory:sync] ... 1s DONE", "  2026-12-07 10:46:00 No scheduled commands are ready to run."];
  }
  return [
    "2026-12-07T10:30:01.123456Z 0 [System] [MY-010116] [Server] mysqld (mysqld 9.7.0) starting as process 4120",
    "2026-12-07T10:30:02.884210Z 0 [System] [MY-010931] [Server] mysqld: ready for connections. Version: '9.7.0'  port: 3306",
  ];
}

export function fakeDaemon({ scenario, dns, webStopped = false }: { scenario: Scenario; dns: boolean; webStopped?: boolean }) {
  const w = world(scenario, dns);
  if (webStopped) w.web.running = false;
  let nextJob = 1;
  let nextOp = 100;
  const jobs = new Map<number, { running: boolean; finished: JobFinished | null; events: JobEvent[] }>();

  const note = (method: string, params: Record<string, unknown>) => emit("kiln-event", { method, params });
  const changed = () => note("state.changed", {});
  const record = (kind: string, description: string) => w.history.unshift({ id: nextOp++, at_ms: Date.now(), state: "in effect", kind, description });
  const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
  const find = (name: string) => w.instances.find((i) => i.name === name);

  // A site's names follow it; in_hosts is whether each resolves.
  const refresh = () => {
    for (const s of w.sites) s.in_hosts = resolves(w, s.host);
    for (const p of w.proxies) p.in_hosts = resolves(w, p.host);
  };

  const hostsSync = (): Script => {
    const want = names(w);
    // As kiln does since the third run: no question when nothing would change.
    if (block(w.hosts) === block(want)) return { lines: [{ type: "note", text: "The hosts file already has every name Kiln serves: nothing to change." }] };
    return {
      preview: {
        summary: want.length ? `Point ${want.length} name(s) under .test at this computer in C:\\Windows\\System32\\drivers\\etc\\hosts` : "Remove Kiln's block from C:\\Windows\\System32\\drivers\\etc\\hosts",
        changes: [{ target: "C:\\Windows\\System32\\drivers\\etc\\hosts", before: block(w.hosts), after: block(want) }],
      },
      question: "Apply this change? Windows asks for administrator approval.",
      apply: () => {
        w.hosts = want;
        record("hosts_block", `Point ${want.length} name(s) under .test at this computer`);
      },
    };
  };

  function script(args: string[]): Script {
    const [a, b, c] = args;
    const flag = (name: string) => {
      const i = args.indexOf(name);
      return i >= 0 ? args[i + 1] : undefined;
    };
    if (a === "hosts" && b === "sync") return hostsSync();
    if (scenario === "demo" && a === "env" && b === "use") return { preview: demoEnvUse, question: "Change the .env?" };
    if (a === "dns") {
      const on = b === "on";
      return {
        preview: {
          summary: on ? "Answer every name under .test on this PC (a Name Resolution Policy rule)" : "Remove Kiln's name resolution rule for .test",
          changes: [{ target: "Windows' Name Resolution Policy Table", before: on ? null : ".test → 127.0.0.1 (Kiln)", after: on ? ".test → 127.0.0.1 (Kiln)" : null }],
        },
        question: "Apply this change? Windows asks for administrator approval.",
        apply: () => {
          w.settings.wildcard_dns = on;
          record("nrpt_rule", on ? "Answer every name under .test" : "Use the hosts file for .test again");
        },
      };
    }
    if (a === "service" && b === "add") {
      const kind = c;
      const project = flag("--project") ?? null;
      const version = flag("--version");
      const folder = project?.split("\\").pop() ?? "";
      const name = flag("--name") ?? (project ? `${kind}-${folder}` : `${kind}-${version}`);
      const inProject = ["queue", "scheduler", "vite", "dumps", "reverb"].includes(kind);
      return {
        lines: [{ type: "step", text: `Adding ${name}` }],
        download: inProject ? undefined : { label: `Downloading ${kind}-${version}.zip`, total: 120 * 1_048_576 },
        apply: () => {
          w.instances.push(instance(name, kind, { version: version ?? "13.2.0", project, ports: kind === "vite" ? { http: 5173 } : {} }));
          record("service_add", `Run ${name}${project ? ` for ${project}` : ""}`);
        },
      };
    }
    if (a === "service" && (b === "start" || b === "stop" || b === "restart")) {
      const i = find(c);
      if (!i) return { fail: `no service named ${c}` };
      return {
        lines: [{ type: "step", text: `${b === "stop" ? "Stopping" : "Starting"} ${c}` }],
        apply: () => {
          i.enabled = b !== "stop";
          i.running = b !== "stop";
        },
      };
    }
    if (a === "service" && b === "data-folder") {
      const folder = c === "--default" ? null : c;
      return {
        lines: [{ type: "note", text: `New services keep their data in ${folder ?? w.settings.services_data_default}.` }],
        apply: () => {
          w.settings.services_data_folder = folder;
        },
      };
    }
    if (a === "service" && b === "remove") {
      return { lines: [{ type: "step", text: `Removing ${c}` }], apply: () => (w.instances = w.instances.filter((i) => i.name !== c)) };
    }
    if (a === "domain" && b === "add") {
      const main = w.sites.find((s) => s.host === c);
      const host = `${args[3]}.test`;
      return {
        apply: () => {
          if (!main) return;
          main.aliases = [...(main.aliases ?? []), { host, from: "kiln" }];
          w.sites.push(site(host, main.project, { source: "alias", alias_of: main.host, domain: true }));
          record("domain", `Serve ${main.host} at ${host} too`);
        },
      };
    }
    if (a === "domain" && b === "remove") {
      const host = args[3].endsWith(".test") ? args[3] : `${args[3]}.test`;
      return {
        apply: () => {
          w.sites = w.sites.filter((s) => s.host !== host);
          for (const s of w.sites) s.aliases = s.aliases?.filter((x) => x.host !== host);
        },
      };
    }
    if (a === "link") {
      const folder = flag("--path") ?? `D:\\Code\\${b}`;
      return {
        lines: [{ type: "note", text: `Detected laravel: serving ${folder}\\public` }],
        apply: () => {
          w.sites.push(site(`${b}.test`, folder));
          record("link", `Link ${b}.test`);
        },
      };
    }
    if (a === "unlink") return { apply: () => (w.sites = w.sites.filter((s) => s.host !== b && s.host !== `${b}.test`)) };
    if (a === "web" && b === "install") return { download: { label: "Downloading caddy-2.10.2.zip", total: 16 * 1_048_576 }, apply: () => (w.web.installed = true) };
    if (a === "web" && b === "start") return { lines: [{ type: "step", text: "Starting the web server" }], apply: () => (w.web.running = true) };
    if (a === "php" && b === "install") {
      return { download: { label: `Downloading php-${c}.zip`, total: 32 * 1_048_576 }, apply: () => (w.php = [...w.php, `${c}.1`]) };
    }
    if (a === "composer" && b === "install") return { download: { label: "Downloading composer.phar", total: 3 * 1_048_576 }, apply: () => (w.composer = true) };
    if (a === "ca" && b === "init") return { lines: [{ type: "note", text: "Kiln's certificate authority is made." }], apply: () => (w.ca = { exists: true, trusted: false }) };
    if (a === "ca" && b === "trust") {
      return {
        preview: { summary: "Trust Kiln's root certificate for your account", changes: [{ target: "Current user's Trusted Root Certification Authorities", before: null, after: "Kiln Local CA (ab12…ef90), valid for .test only" }] },
        question: "Apply this change? Windows shows a security prompt.",
        apply: () => (w.ca.trusted = true),
      };
    }
    if (a === "shims" && b === "install") {
      const shims = `${DIR}\\bin\\shims`;
      return {
        preview: { summary: `Put ${shims} first on your user PATH`, changes: [{ target: "HKCU\\Environment\\Path (your user PATH)", before: PATH_BEFORE.join(";"), after: [shims, ...PATH_BEFORE].join(";") }] },
        question: "Apply this change?",
        apply: () => (w.shims = true),
      };
    }
    if (a === "app" && b === "enable") {
      return {
        preview: { summary: "Start Kiln's app when you sign in", changes: [{ target: "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\\Kiln", before: null, after: `"${DIR}\\kiln-desktop.exe" --tray` }] },
        question: "Apply this change?",
        apply: () => (w.login = "app"),
      };
    }
    if (a === "park") {
      return {
        apply: () => {
          w.parked.push(b);
          for (const name of ["blog", "docs"]) w.sites.push(site(`${name}.test`, `${b}\\${name}`, { source: "parked", parked_in: b }));
        },
      };
    }
    return { lines: [{ type: "note", text: `(fake) kiln ${args.join(" ")}` }] };
  }

  async function play(id: number, args: string[], mode: "preview" | "apply") {
    const job = jobs.get(id)!;
    const say = async (event: JobEvent) => {
      job.events.push(event);
      await note("job.event", { job: id, event });
    };
    const end = async (finished: Omit<JobFinished, "job">) => {
      job.running = false;
      job.finished = { job: id, ...finished };
      await note("job.finished", job.finished as unknown as Record<string, unknown>);
    };
    const s = script(args);
    await sleep(150);
    for (const line of s.lines ?? []) {
      await say(line);
      await sleep(250);
    }
    if (s.fail) return end({ ok: false, exit: 1, needs_confirmation: false, last: { type: "error", message: s.fail } });
    if (s.preview) {
      await say({ type: "preview", summary: s.preview.summary, changes: s.preview.changes });
      if (mode === "preview") {
        await say({ type: "confirm", question: s.question ?? "Apply this change?" });
        await say({ type: "note", text: "Nothing was changed." });
        return end({ ok: true, exit: 0, needs_confirmation: true, last: { type: "result" } });
      }
    }
    if (s.download) {
      const total = s.download.total;
      for (let done = 0; done < total; done += total / 12) {
        await say({ type: "progress", label: s.download.label, done, total });
        await sleep(200);
      }
      await say({ type: "progress", label: s.download.label, done: total, total });
    }
    const data = s.apply?.();
    refresh();
    changed();
    await end({ ok: true, exit: 0, needs_confirmation: false, last: { type: "result", data } });
  }

  const reads: Record<string, (p: Record<string, unknown>) => unknown> = {
    "sites.list": () => ({ parked: w.parked, sites: w.sites, proxies: w.proxies, skipped: [], warnings: [] }),
    "services.list": () => ({ supervisor_running: true, instances: w.instances }),
    "settings.get": () => w.settings,
    "setup.status": () => setup(w),
    "history.list": () => ({ operations: w.history, hidden: 0 }),
    "doctor.report": () => ({
      findings: [
        w.web.running
          ? { area: "web", status: "ok", message: "Caddy 2.10.2 installed and running" }
          : { area: "web", status: "info", message: "the web server isn't running", fix: "kiln web start", run: ["web", "start"] },
        { area: "shims", status: "info", message: "`php` on this terminal's PATH is C:\\Users\\you\\.config\\herd\\bin\\php.bat, not Kiln's shim", fix: "kiln shims install  (puts Kiln's shims first on your user PATH)", run: ["shims", "install"] },
        { area: "php", status: "ok", message: "PHP 8.5.1 answers on 4 workers" },
      ],
    }),
    "site.doctor": () => ({ findings: [{ area: "project", status: "ok", message: 'PHP 8.5.1 meets composer.json\'s "^8.3"' }] }),
    "notifications.list": () => ({ notifications: w.notifications }),
    "notifications.clear": () => {
      w.notifications = [];
      return { cleared: true };
    },
    "logs.sources": () => ({
      sources: [
        { id: "kiln", group: "Kiln", label: "Kiln's daemon", path: `${DIR}\\logs\\kilnd.log`, exists: true, bytes: 48_000, modified_ms: Date.now() },
        { id: "web", group: "Kiln", label: "Web server", path: `${DIR}\\logs\\caddy.log`, exists: true, bytes: 210_000, modified_ms: Date.now() },
        ...w.instances.map((i) => ({
          id: `service:${i.name}`,
          group: i.project ? "Dev processes" : "Services",
          label: i.name,
          path: logPath(i),
          exists: true,
          bytes: 12_000,
          modified_ms: Date.now(),
          older: i.name === "queue-shopchan" ? `${logPath(i)}.1` : null,
        })),
      ],
    }),
    "logs.tail": ({ source }) => {
      const id = String(source);
      const lines = id.startsWith("service:")
        ? logLines(id.slice(8))
        : ['{"level":"info","ts":1796640000.1,"logger":"http","msg":"serving initial configuration"}', '{"level":"warn","ts":1796640003.2,"logger":"tls","msg":"stapling OCSP","error":"no OCSP server"}'];
      const instance = w.instances.find((i) => `service:${i.name}` === id);
      return { source: id, path: instance ? logPath(instance) : `${DIR}\\logs\\${id}.log`, lines, offset: 1000, reset: false };
    },
    "services.logs": ({ name }) => ({ files: [{ path: logPath(w.instances.find((i) => i.name === name) ?? { name: String(name), project: null }), lines: logLines(String(name)) }] }),
    "services.catalog": () => ({
      kinds: [
        { kind: "mysql", name: "MySQL", license: "GPL-2.0-only (with the Universal FOSS Exception)", versions: ["9.7", "8.4"], ports: [{ role: "mysql", usual: 3306, what: "SQL" }], runs_in_project: false },
        { kind: "mariadb", name: "MariaDB", license: "GPL-2.0-only", versions: ["11.8"], ports: [], runs_in_project: false },
        { kind: "postgres", name: "PostgreSQL", license: "PostgreSQL", versions: ["18", "17"], ports: [], runs_in_project: false },
        { kind: "redis", name: "Redis", license: "AGPL-3.0-only", versions: ["8.2"], ports: [], runs_in_project: false },
        { kind: "mailpit", name: "Mailpit", license: "MIT", versions: ["1.27"], ports: [], runs_in_project: false },
        { kind: "queue", name: "Queue worker", license: "", versions: [], ports: [], runs_in_project: true },
        { kind: "vite", name: "Vite", license: "", versions: [], ports: [], runs_in_project: true },
      ],
    }),
    "services.updates": () => ({ instances: w.instances.filter((i) => !i.project).map((i) => ({ name: i.name, kind: i.kind, version: i.version, newer: null, previous: null })) }),
    "services.databases": () => ({ databases: [{ name: "shopchan", bytes: 48_234_496, used_by: ["shopchan.test"] }] }),
    "services.snapshots": () => ({ folder: `${DIR}\\snapshots`, snapshots: [] }),
    "php.list": () => ({ default: w.php[0] ?? null, versions: w.php.map((v) => ({ version: v, dir: `${DIR}\\php\\${v}`, installed: true, system: false, xdebug: false, xdebug_available: true })) }),
    "php.available": () => ({ releases: ["8.5", "8.4", "8.3"].map((line) => ({ line, version: `${line}.1`, archive: `php-${line}.1-nts-Win32-vs17-x64.zip`, installed: false })) }),
    "php.extensions": ({ php }) => ({ php, ini: `${DIR}\\php\\${php}\\php.ini`, static_build: false, toggles: [{ name: "xdebug", on: false }, { name: "intl", on: true }], built_in: ["mbstring"], distribution: ["intl", "xdebug"] }),
    "xdebug.status": () => ({ on: [], modes: ["debug"], output_dir: `${DIR}\\xdebug`, files: [] }),
    "node.list": () => ({ default: "24.11.0", versions: [{ version: "24.11.0", lts: "Krypton", dir: `${DIR}\\node\\24.11.0` }] }),
    "node.available": () => ({ releases: [{ line: 24, version: "24.11.0", lts: "Krypton", date: "2026-11-01", installed: true }] }),
    "footprint.get": () => ({
      processes: [
        { label: "Web server", count: 1, memory_bytes: 38_000_000, cpu_percent: 0.1 },
        { label: "PHP 8.5.1 workers", count: 4, memory_bytes: 92_000_000, cpu_percent: 0.3 },
        { label: "Kiln's app (WebView2)", count: 7, memory_bytes: 123_000_000, cpu_percent: 0.4 },
      ],
      memory_bytes: 253_000_000,
      folders: [{ label: "Download cache", path: `${DIR}\\downloads`, bytes: 104_857_600 }],
      disk_bytes: 104_857_600,
      cache_bytes: 104_857_600,
    }),
    "updates.check": () => ({ php: [], kiln: kilnUpdate(false) }),
    "updates.kiln": () => ({ kiln: kilnUpdate(false) }),
    "updates.check_now": () => ({ kiln: kilnUpdate(true) }),
    "snapshots.settings": () => ({ auto: true, daily: false, keep: 10 }),
    "editor.get": () => ({ chosen: null, using: "code", found: [{ id: "code", name: "VS Code", exe: "code.exe" }], known: [{ id: "code", name: "VS Code" }] }),
    "ca.status": () => ({ intermediate_days_left: 300 }),
    "git.branches": ({ host }) => ({ host, current: "main", branches: ["main"], dirty: false, worktrees: [] }),
    "requests.get": ({ host }) => ({
      log: `${DIR}\\logs\\access.log`,
      sites: [{ host, count: 42, failures: 1, median_ms: 18, p95_ms: 160, since: Date.now() / 1000 - 86_400, slowest: [], hours: Array.from({ length: 24 }, (_, i) => (i > 18 ? 6 : 0)), failing_hours: Array(24).fill(0), statuses: { "2xx": 40, "3xx": 1, "4xx": 0, "5xx": 1 } }],
    }),
    "site.commands": ({ host }) => ({ host, artisan: true, scripts: ["dev"], tools: ["pest", "pint"], suggested: [{ label: "Migrations", args: ["artisan", "migrate:status"] }] }),
    "env.show": ({ project }) => ({ path: `${project}\\.env`, keys: [{ key: "APP_URL", value: "https://shopchan.test", secret: false, kiln: true }, { key: "DB_PORT", value: "3306", secret: false, kiln: true }] }),
    "config.show": () => ({ label: ".env of shopchan.test", path: `${SHOP}\\.env`, exists: true, text: "APP_NAME=Shopchan\n", backups: [] }),
    "config.stage": () => ({ token: "0123456789abcdef0123456789abcdef" }),
    "jobs.list": () => [],
    "jobs.get": ({ job }) => jobs.get(Number(job)) ?? { running: false, finished: null, events: [] },
    "jobs.stop": () => ({ stopped: true }),
    "jobs.start": ({ args, mode }) => {
      const id = nextJob++;
      jobs.set(id, { running: true, finished: null, events: [] });
      // After the answer, as kilnd does: the page subscribes before it asks.
      setTimeout(() => play(id, args as string[], mode as "preview" | "apply"), 0);
      return { job: id };
    },
  };

  if (scenario === "demo") Object.assign(reads, demoReads(DIR));

  const commands: Record<string, (p: Record<string, unknown>) => unknown> = {
    daemon_state: () => "running",
    settings_get: () => w.app,
    login_item: () => w.login,
    set_onboarding_dismissed: ({ dismissed }) => (w.app.onboarding_dismissed = Boolean(dismissed)),
    set_start_in: ({ startIn }) => (w.app.start_in = startIn as "window" | "tray"),
    set_toasts: ({ on }) => (w.app.toasts_off = !on),
    close_notice_read: () => (w.app.close_notice_shown = true),
    open_site: ({ host }) => {
      if (!resolves(w, String(host))) throw `not-in-hosts: ${host}`;
      console.info(`[kiln dev] open ${host}`);
    },
    pick_folder: () => "D:\\Code\\newshop",
    pick_sql: () => null,
    pick_save: () => null,
  };

  return {
    world: w,
    changed,
    handle(command: string, payload?: unknown): unknown {
      const p = (payload ?? {}) as Record<string, unknown>;
      if (command === "api") {
        const method = String(p.method);
        const answer = reads[method];
        if (!answer) throw `the fake daemon has no answer for ${method}`;
        return answer((p.params as Record<string, unknown>) ?? {});
      }
      const answer = commands[command];
      // Window and tray commands (set_tray, window_action, fit_popup…) do nothing here.
      return answer ? answer(p) : null;
    },
    /** Says the daemon is up, as the app's Rust side does once it connects. */
    attach() {
      setTimeout(() => emit("kiln-daemon", "running"), 50);
    },
  };
}
