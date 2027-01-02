// A fake kilnd for the dev harness (see main.ts): the read methods answer from a small
// world, and `jobs.start` plays a change as kilnd's jobs do: its lines as `job.event`, a
// download's progress, a preview and its question, then `job.finished` and `state.changed`.
// Shapes follow api.ts (the CLI's `--json` data). It models what the pages need, not Kiln.
import { emit } from "@tauri-apps/api/event";
import type {
  AppSettings,
  CopyItem,
  CopyPlan,
  FailedJob,
  HerdItem,
  HerdPlan,
  Instance,
  JobEvent,
  JobFinished,
  JobRecord,
  KilnSettings,
  Operation,
  Proxy,
  SetupStatus,
  Site,
} from "../app/api";
import { joinWords, toToml, type Definition } from "../app/definition";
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
  /** Names that came over from Herd and don't resolve yet. */
  migrated?: string[];
}

/** This Kiln, and a newer one when asked now or the page is opened with `?update`. */
const kilnUpdate = (now: boolean) => {
  const newer = now || new URLSearchParams(location.search).has("update");
  return { version: "0.1.2", checking: true, latest: newer ? "v0.1.3" : "v0.1.2", update: newer, can_install: true, error: null, page: "https://github.com/sameedkun/kiln/releases" };
};

/** What Herd serves here, made up: some of each kind, and one that can't come. */
const herdItem = (kind: HerdItem["kind"], id: string, more: Partial<HerdItem> = {}): HerdItem => ({ id, kind, folder: null, target: null, names: [], https: false, php: null, lacks_php: null, https_waits: false, state: "ready", does: [], notes: [], why: [], ...more });
const herds = (): HerdItem[] => [
  herdItem("folder", "D:\\Projects", { names: ["bakery.test", "clinic.test", "library.test", "museum.test", "theatre.test"], does: ["its 5 projects become sites"] }),
  herdItem("folder", "C:\\Users\\dev\\Herd", { does: ["each project put in it becomes a site"] }),
  herdItem("site", "bakery.test", { https: true, names: ["api.bakery.test", "admin.bakery.test"], does: ["HTTPS", "also as api.bakery.test, admin.bakery.test"], notes: ["admin.bakery.test gets HTTPS too, which Herd didn't give it"] }),
  herdItem("site", "legacy.test", { folder: "D:\\Old\\legacy", lacks_php: "7.4", does: ["opens D:\\Old\\legacy"] }),
  herdItem("site", "clinic.test", { names: ["portal.clinic.test"], php: "8.5", does: ["PHP 8.5", "also as portal.clinic.test"] }),
  herdItem("proxy", "storybook.test", { target: "http://localhost:6006", does: ["goes on to http://localhost:6006"] }),
  herdItem("site", "archive.test", { state: "blocked", why: ["its folder D:\\Projects\\archive is gone"] }),
  herdItem("site", "shopchan.test", { state: "blocked", why: ["Kiln already serves shopchan.test from D:\\Code\\shopchan"] }),
];

/** The databases of the other tools' servers, and what happens to each when it is copied. */
interface Theirs {
  name: string;
  bytes: number;
  tables: number;
  used_by: string[];
  blocked?: string;
  note?: string;
  ends?: "differs" | "fails";
}
const theirs: Theirs[] = [
  { name: "shopchan", bytes: 48_234_496, tables: 31, used_by: [] },
  { name: "journal", bytes: 12_582_912, tables: 12, used_by: [] },
  { name: "customer_portal_staging_2025", bytes: 5_242_880, tables: 18, used_by: [] },
  { name: "analytics", bytes: 734_003_200, tables: 9, used_by: [], note: "the table hits has no transactions, so stop what writes to it while copying" },
  { name: "legacy", bytes: 3_145_728, tables: 44, used_by: [], ends: "differs" },
  { name: "reports", bytes: 1_048_576, tables: 6, used_by: [], ends: "fails" },
  { name: "geo", bytes: 88_080_384, tables: 3, used_by: [], blocked: "it uses the collation utf8mb4_uca1400_ai_ci, which MySQL 9.7 lacks" },
  { name: "my shop (old)", bytes: 0, tables: 0, used_by: [] },
];

/** A Redis's numbered databases (ADR 0113). */
interface Numbered {
  name: string;
  keys: number;
  bytes: number;
  blocked?: string;
}
const numbered: Numbered[] = [
  { name: "0", keys: 1_204, bytes: 402_000 },
  { name: "1", keys: 18_332, bytes: 9_400_000 },
  { name: "5", keys: 40, bytes: 88_000, blocked: "it has 3 key(s) of the kind vectorset, which Kiln can't compare, so it isn't copied" },
];

interface Script {
  /** Its own way of going on once confirmed, with the data and error it ends in. */
  play?: (say: (event: JobEvent) => Promise<void>, sleep: (ms: number) => Promise<unknown>) => Promise<{ data: unknown; error?: string }>;
  /** What its preview's end carries. */
  plan?: unknown;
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
    settings: { tld: "test", http: { port: 80, auto: true }, https: { port: 443, auto: true }, php_workers: 4, mcp_allow_changes: false, mcp_access: "read", check_kiln_updates: true, wildcard_dns: dns, services_data_folder: null as string | null, services_data_default: `${DIR}\\services` },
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
      site("stock.test", "D:\\Code\\stock", {
        driver: "go",
        framework: "go",
        framework_version: "1.26",
        php: null,
        document_root: "D:\\Code\\stock",
        app: { command: "go run ./cmd/web", from_file: false, scripts: [], env: [], problem: null, instance: null, port: null, state: "stopped", agreed: false },
      }),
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
    hosts: ["stock.test", "shopchan.test", "admin.shopchan.test", "mailpit.test"],
    web: { installed: true, running: true },
    php: ["8.5.1"],
    composer: true,
    ca: { exists: true, trusted: true },
    shims: true,
    login: "app",
    history: [
      { id: 14, at_ms: now - 600_000, state: "in effect", kind: "project.env.keys", description: "D:\\Code\\shopchan\\.env: DB_CONNECTION, DB_HOST, DB_PORT, DB_DATABASE" },
      { id: 13, at_ms: now - 900_000, state: "in effect", kind: "dns.hosts.block", description: "hosts file: shopchan.test, admin.shopchan.test, mailpit.test" },
      { id: 12, at_ms: now - 3_600_000, state: "in effect", kind: "trust.ca.user", description: "trusted for your account: CN=Kiln Local Development CA" },
    ],
    notifications: [{ id: 1, at: now / 1000 - 120, kind: "mail", title: "Mail caught: Welcome to Shopchan", body: "From hello@shopchan.test to a@example.test, in mailpit-1" }],
  };
}

/** A definition's file (ADR 0110), as far as the form writes it. */
function readToml(text: string): Definition {
  const said: Record<string, unknown> = {};
  let into = said;
  for (const line of text.split("\n")) {
    const table = /^\[(\w+)\]$/.exec(line)?.[1];
    if (table) into = said[table] = {};
    const [, key, value] = /^([\w-]+) = (.*)$/.exec(line) ?? [];
    if (!key) continue;
    const words = [...value.matchAll(/'([^']*)'|"(?:[^"\\]|\\.)*"/g)].map((m) => m[1] ?? (JSON.parse(m[0]) as string));
    into[key] = value.startsWith("[") ? words : (words[0] ?? Number(value));
  }
  return { version: null, args: [], dotenv: {}, variables: {}, stop: null, web: null, license: null, download: null, ...said, ports: Object.entries(said.ports ?? {}) } as unknown as Definition;
}
/** What the question shows of one. */
const definitionLines = (kind: string, d: Definition): [string, string][] => {
  const pairs = (of: Record<string, string>) => Object.entries(of).map(([k, v]) => `${k}=${v}`).join("; ");
  return ([
    ["Runs", joinWords([d.program, ...d.args])],
    ["Ports", d.ports.map((p) => p.join(" ")).join(", ")],
    ["With", pairs(d.variables)],
    ["Stopped by", d.stop ? joinWords(d.stop) : ""],
    [".env of a project", pairs(d.dotenv)],
    ["Its page", d.web ? `${kind}.test, from its port ${d.web}` : ""],
    ["Called", d.name],
  ] as [string, string][]).filter(([, v]) => v);
};
const nats: Definition = {
  name: "NATS",
  version: null,
  program: "D:\\Tools\\nats-server.exe",
  args: ["--addr", "127.0.0.1", "--port", "{port}", "-m", "{port.http}", "--store_dir", "{data}"],
  ports: [["main", 4222], ["http", 8222]],
  dotenv: { NATS_URL: "nats://127.0.0.1:{port}" },
  variables: {},
  stop: ["{program}", "--signal", "quit"],
  web: "http",
  license: null,
  download: null,
};

/** Every name Kiln serves: what the hosts file would need. */
const names = (w: World) => [...w.sites.map((s) => s.host), ...w.proxies.map((p) => p.host), ...(w.migrated ?? [])];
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
  const jobs = new Map<number, JobRecord & { events: JobEvent[] }>();
  // The user's own kinds of service (ADR 0110), and a text the app staged. `?own`: there is one; `?own=wrong`: and a
  // file that can't be read.
  const own = new Map<string, Definition>(new URLSearchParams(location.search).has("own") ? [["nats", nats]] : []);
  const wrongOwn = new Map<string, string>(new URLSearchParams(location.search).get("own") === "wrong" ? [["broker", "line 2: invalid type: integer `1`, expected a string"]] : []);
  let staged = "";
  // A Laravel app's own queue (ADR 0107).
  let waitingJobs = 4;
  let failedJobs: FailedJob[] = [
    { id: "6f0c2a4e-0000-4000-8000-000000000003", job: "App\\Jobs\\SendInvoice", connection: "database", queue: "mail", at: Date.now() / 1000 - 600, error: "Symfony\\Component\\Mailer\\Exception\\TransportException: Connection could not be established with host \"smtp.example.com:587\"" },
    { id: "6f0c2a4e-0000-4000-8000-000000000002", job: "App\\Jobs\\ResizePhoto", connection: "database", queue: "default", at: Date.now() / 1000 - 7_400, error: "RuntimeException: The file \"products/1042.webp\" isn't an image" },
    { id: "6f0c2a4e-0000-4000-8000-000000000001", job: "App\\Jobs\\SendInvoice", connection: "database", queue: "mail", at: Date.now() / 1000 - 90_000, error: "Illuminate\\Database\\Eloquent\\ModelNotFoundException: No query results for model [App\\Models\\Order]." },
  ];
  // What Kiln's servers hold, by server; the copies come here.
  const held: Record<string, { name: string; bytes: number; used_by: string[] }[]> = { "mysql-9.7": [{ name: "shopchan", bytes: 48_234_496, used_by: ["shopchan.test"] }] };
  const using: Record<string, string> = scenario === "demo" ? {} : { "shopchan.test": "shopchan" };
  // `?copying` opens with a copy half way, `?blank` with a PC that has no other server.
  const query = new URLSearchParams(location.search);

  /** `kiln migrate databases` (ADR 0097), with one of each way to end. */
  let stopAsked = false;
  const migrate = (args: string[]): Script => {
    const [, , from, to] = args;
    const names = args.slice(args.indexOf("--") + 1);
    const renamed = Object.fromEntries(args.flatMap((x, i) => (x === "--as" ? [args[i + 1].split("=") as [string, string]] : [])));
    const redis = find(from)?.kind === "redis";
    const mongo = find(from)?.kind === "mongodb";
    const unwatched = `Kiln can't tell whether something wrote to ${from} meanwhile; if something did, copy it again`;
    const chosen: (Theirs & { keys?: number })[] = names.map((n) => (redis ? { tables: 0, used_by: [], ...numbered.find((t) => t.name === n)! } : theirs.find((t) => t.name === n)!));
    const as = (t: Theirs) => renamed[t.name] ?? t.name;
    const plan: CopyPlan = {
      from,
      to,
      source: redis ? "Redis 7.4.0" : mongo ? "MongoDB 7.0.5" : "MySQL 8.4",
      destination: redis ? "Redis 8.10.3" : mongo ? "MongoDB 9.0.4" : "MySQL 9.7",
      notes: mongo ? [`stop what writes to ${from} first: MongoDB's tools read it one document after the other, and Kiln can't tell whether something changed meanwhile`, "MongoDB's own tools for this (46 MB, Apache-2.0) are downloaded from MongoDB first"] : [],
      databases: chosen.map((t) => ({ database: t.name, to: as(t), bytes: t.bytes, tables: t.tables, keys: t.keys, collections: mongo ? t.tables : undefined, state: t.blocked ? "blocked" : "ready", why: t.blocked ? [t.blocked] : [], notes: t.note ? [t.note] : [] })),
    };
    return {
      preview: { summary: `Copy databases from ${from} into ${to}`, changes: [] },
      question: `Copy these ${chosen.length} databases into ${to}?`,
      plan,
      play: async (say, wait) => {
        const report: CopyItem[] = [];
        stopAsked = false;
        for (const t of chosen) await say({ type: "item", item: { database: t.name, to: as(t), bytes: t.bytes, state: "waiting" } });
        for (const t of chosen) {
          const at = { database: t.name, to: as(t), bytes: t.bytes };
          if (stopAsked) {
            const left: CopyItem = { ...at, state: "skipped", why: ["you stopped it"] };
            await say({ type: "item", item: left });
            report.push(left);
            continue;
          }
          for (const [state, verb] of [["reading", "Reading"], ["loading", "Loading"], ["checking", "Checking"]] as const) {
            await say({ type: "item", item: { ...at, state } });
            for (let i = 1; i <= 6; i++) {
              if (stopAsked) break;
              await wait(query.has("copying") ? 1500 : 160);
              await say({ type: "progress", label: `${verb} ${t.name}`, done: (t.bytes * i) / 6, total: t.bytes });
            }
            if (t.ends === "fails" && state === "loading") break;
          }
          const sites = Object.keys(using).filter((h) => using[h] === t.name);
          const end: CopyItem = stopAsked
            ? { ...at, state: "failed", sites, why: `you stopped it\nNothing of it was kept on ${to}.` }
            : t.ends === "fails"
              ? { ...at, state: "failed", sites, why: "mysql failed (exit code: 1):\nERROR 1146 (42S02) at line 214: Table 'crm.customers' doesn't exist\nNothing of it was kept on mysql-9.7." }
              : t.ends === "differs"
                ? { ...at, state: "copied", ...(mongo ? { notes: [unwatched] } : {}), sites, differences: ["prices: 1 of 1,204 rows differs", "rates: 3 of 88 rows differ"], dump: `${DIR}\\migrations\\mysql-9.7--legacy--20261225-101500.sql` }
                : { ...at, state: "verified", sites, ...(t.keys !== undefined ? { keys: t.keys - 4, expired: 4 } : mongo ? { collections: t.tables, documents: t.tables * 1204, notes: [unwatched] } : { tables: t.tables, rows: t.tables * 1204 }) };
          if (end.state !== "failed") (held[to] ??= []).push({ name: as(t), bytes: t.bytes, used_by: [] });
          await say({ type: "item", item: end });
          report.push(end);
        }
        const unwell = report.filter((r) => r.state !== "verified").length;
        return { data: { from, to, databases: report }, error: unwell ? `${unwell} of ${report.length} not copied and verified; ${from} is as it was` : undefined };
      },
    };
  };

  // Herd's sites (ADR 0101). `?herd=none`: not on this PC; `?herd=slow`: a download to look at.
  let herd = herds();
  const herdPlan = (): HerdPlan => {
    if (query.get("herd") === "none") return { herd: null, items: [], can_undo: false };
    const items = w.ca.exists ? herd : herd.map((i) => (i.https && i.state === "ready" ? { ...i, https: false, https_waits: true } : i));
    return {
      herd: { folder: "C:\\Users\\dev\\.config\\herd", tld: "test" },
      items,
      can_undo: herd.some((i) => i.state === "have"),
      notes: ["Herd's sites run on PHP 8.4 unless they have one of their own, and Kiln's on 8.5.1: `kiln php install 8.4`, then `kiln php default 8.4` makes them the same"],
      php_missing: herd.some((i) => i.lacks_php) ? ["7.4"] : [],
      https_waits: items.some((i) => i.https_waits),
    };
  };
  const migrateSites = (args: string[]): Script => {
    if (args.includes("--undo"))
      return {
        preview: { summary: "Take what was brought over from Laravel Herd out of Kiln.", changes: [{ target: "Brought over from Herd", before: "storybook.test: proxy\napi.bakery.test: extra name\nbakery.test: site\nD:\\Projects: parked folder", after: null }] },
        question: "Take these out of Kiln?",
        apply: () => {
          herd = herds();
        },
      };
    const all = herd.filter((i) => i.state === "ready").map((i) => i.id);
    const chosen = args.includes("--") ? args.slice(args.indexOf("--") + 1) : all;
    // Without its folder, another name goes: something the full plan didn't say.
    const plan = herdPlan();
    const alone = chosen.includes("clinic.test") && !chosen.includes("D:\\Projects");
    return {
      plan: { ...plan, items: plan.items.filter((i) => chosen.includes(i.id)), notes: [...(plan.notes ?? []), ...(alone ? ["old-clinic.test stops being a site in Kiln (today it opens D:\\Projects\\clinic)"] : [])] },
      preview: { summary: "Bring Laravel Herd's sites into Kiln.", changes: [] },
      question: `Bring these ${chosen.length} into Kiln?`,
      play: async (say, wait) => {
        if (args.includes("--install-php"))
          for (let i = 1; i <= 8; i++) {
            await wait(query.get("herd") === "slow" ? 2500 : 200);
            await say({ type: "progress", label: "Downloading php-7.4.33-nts-Win32-vc15-x64.zip", done: i * 3_400_000, total: 27_200_000 });
          }
        const items: HerdItem[] = herd.filter((i) => chosen.includes(i.id)).map((i) => (i.id === "legacy.test" && !args.includes("--install-php") ? { ...i, state: "failed", partly: true, why: ["PHP 7.4 isn't installed; run `kiln php install 7.4` first"] } : { ...i, state: "done" }));
        for (const item of items) await say({ type: "item", item });
        herd = herd.map((i) => (chosen.includes(i.id) ? { ...i, state: "have", lacks_php: null } : i));
        const missing = w.settings.wildcard_dns ? [] : items.flatMap((i) => (i.kind === "folder" ? i.names : [i.id, ...i.names]));
        w.migrated = missing;
        return { data: { items, names_missing: missing, https_waits: false, address: "https://bakery.test:8443/" }, error: items.some((i) => i.state !== "done") ? "1 not brought over, or not all of it; Herd is as it was" : undefined };
      },
    };
  };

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
        record("dns.hosts.block", `hosts file: ${want.join(", ") || "Kiln's block removed"}`);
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
    if (a === "migrate" && b === "sites") return migrateSites(args);
    if (a === "migrate") return migrate(args);
    if (a === "queue") {
      const gone = () => {
        const back = failedJobs.filter((f) => args[3] === "all" || f.id === args[3]);
        if (b === "retry") waitingJobs += back.length;
        failedJobs = failedJobs.filter((f) => !back.includes(f));
      };
      if (b === "retry") return { apply: gone };
      const which = args[3] === "all" ? `its ${failedJobs.length} failed jobs` : `the failed job ${failedJobs.find((f) => f.id === args[3])?.job}`;
      return { preview: { summary: `Delete ${which} of ${c}`, changes: [{ target: `${c}'s failed jobs`, before: which, after: null }] }, question: `Delete ${which}? A deleted job can't be run again.`, apply: gone };
    }
    if (a === "service" && b === "define") {
      const kind = flag("--kind")!;
      const d = readToml(staged);
      if (/\{(?!port|data|program)\w+\}/.test(d.args.join(" "))) return { fail: `"${d.args.find((x) => /\{(?!port|data|program)/.test(x))}": Kiln has nothing called that; there are {port}, {port.<name>}, {data} and {program}` };
      const was = own.get(kind);
      const before = was ? new Map(definitionLines(kind, was)) : null;
      return {
        lines: [
          ...(d.program.includes("missing") ? [{ type: "note" as const, text: `There is no ${d.program} now: it can't be added before there is.` }] : []),
          { type: "note", text: "It runs as you, with all you may do. Kiln knows of it only what this says." },
        ],
        preview: { summary: was ? `${d.name} (${kind}), changed` : `${d.name} (${kind}), a service of your own`, changes: definitionLines(kind, d).map(([target, after]) => ({ target, before: before?.get(target) ?? null, after })) },
        question: "Keep this service?",
        apply: () => {
          own.set(kind, d);
          wrongOwn.delete(kind);
        },
      };
    }
    if (a === "service" && b === "undefine") {
      const uses = w.instances.filter((i) => i.kind === c).map((i) => i.name);
      if (uses.length) return { fail: `${uses.join(", ")} still uses it: \`kiln service remove\` first` };
      const d = own.get(c);
      return {
        preview: { summary: `Forget the service ${c}`, changes: d ? definitionLines(c, d).map(([target, before]) => ({ target, before, after: null })) : [{ target: `${DIR}\\services\\${c}.toml`, before: "its file", after: null }] },
        question: `Delete ${DIR}\\services\\${c}.toml?`,
        apply: () => {
          own.delete(c);
          wrongOwn.delete(c);
        },
      };
    }
    if (a === "service" && b === "attach") {
      const name = flag("--name") ?? `${c}-${flag("--port")}`;
      if (flag("--user") === "nobody") return { fail: `Kiln couldn't log in to 127.0.0.1:${flag("--port")} as nobody: Access denied for user 'nobody'@'localhost'` };
      return {
        apply: () => {
          const port = Number(flag("--port"));
          w.instances.push(instance(name, c, { version: "external", ports: { [c]: port }, main_port: port, databases: c !== "redis", external: true, env: [["DB_PORT", String(port)]] }));
        },
      };
    }
    if (scenario !== "demo" && a === "env" && b === "use" && flag("--database")) {
      const at = w.sites.find((s) => s.project === flag("--project") && s.source !== "alias")!;
      const database = flag("--database")!;
      const port = String(find(c)?.main_port ?? "");
      return {
        preview: { summary: `Set 2 key(s) in ${at.project}\\.env`, changes: [{ target: "DB_PORT", before: "3307", after: port }, { target: "DB_DATABASE", before: using[at.host] ?? null, after: database }] },
        question: `Point this project at ${c}?`,
        apply: () => {
          for (const list of Object.values(held)) for (const d of list) d.used_by = d.used_by.filter((h) => h !== at.host);
          held[c]?.find((d) => d.name === database)?.used_by.push(at.host);
        },
      };
    }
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
          record("nrpt_rule", on ? "every .test name answered by Kiln (Windows name resolution policy)" : ".test names from the hosts file again (Kiln's rule removed)");
        },
      };
    }
    if (a === "service" && b === "add") {
      const kind = c;
      const project = flag("--project") ?? null;
      const version = flag("--version");
      const folder = project?.split("\\").pop() ?? "";
      const name = flag("--name") ?? (project ? `${kind}-${folder}` : own.has(kind) ? kind : `${kind}-${version}`);
      const inProject = ["queue", "scheduler", "vite", "dumps", "reverb"].includes(kind);
      return {
        lines: [{ type: "step", text: `Adding ${name}` }],
        download: inProject || own.has(kind) ? undefined : { label: `Downloading ${kind}-${version}.zip`, total: 120 * 1_048_576 },
        apply: () => {
          w.instances.push(instance(name, kind, { version: version ?? "13.2.0", project, ports: kind === "vite" ? { http: 5173 } : {} }));
        },
      };
    }
    if (a === "app" && (b === "start" || b === "stop" || b === "restart")) {
      const at = w.sites.find((s) => s.host === c);
      if (!at?.app) return { fail: `${c} doesn't serve itself` };
      const app = at.app;
      const name = app.instance ?? `app-${c.split(".")[0]}`;
      return {
        preview: b === "stop" ? undefined : { summary: `Run ${c} in ${at.project}`, changes: [{ target: "Command", before: null, after: app.command }] },
        question: b === "stop" ? undefined : "It runs the project's own code, now and at each sign-in, until you stop it. Run it?",
        apply: () => {
          at.app = { ...app, instance: name, agreed: true, port: 7300, state: b === "stop" ? "stopped" : "running" };
          w.instances = [...w.instances.filter((i) => i.name !== name), instance(name, "app", { version: at.driver, project: at.project, ports: { app: 7300 }, main_port: 7300, enabled: b !== "stop", running: b !== "stop" })];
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
          for (const s of w.sites) if (s.app?.instance === c) s.app = { ...s.app, state: b === "stop" ? "stopped" : "running" };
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
        },
      };
    }
    if (a === "unlink") return { apply: () => (w.sites = w.sites.filter((s) => s.host !== b && s.host !== `${b}.test`)) };
    if (a === "web" && b === "install") return { download: { label: "Downloading caddy-2.10.2.zip", total: 16 * 1_048_576 }, apply: () => (w.web.installed = true) };
    if (a === "web" && b === "start") return { lines: [{ type: "step", text: "Starting the web server" }], apply: () => (w.web.running = true) };
    if (a === "php" && b === "install") {
      return { download: { label: `Downloading php-${c}.zip`, total: 32 * 1_048_576 }, apply: () => (w.php = [...w.php, `${c}.1`]) };
    }
    if (a === "php" && b === "update") {
      return { download: { label: "Downloading php-8.5.2.zip", total: 32 * 1_048_576 }, apply: () => (w.php = w.php.map((v) => (v === "8.5.1" ? "8.5.2" : v))) };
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
        return end({ ok: true, exit: 0, needs_confirmation: true, last: { type: "result", data: s.plan } });
      }
    }
    if (s.play) {
      const { data, error } = await s.play(say, sleep);
      changed();
      return end({ ok: !error, exit: error ? 1 : 0, needs_confirmation: false, last: { type: error ? "error" : "result", message: error, data } });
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
        ...[
          ["mongodb", "MongoDB", "SSPL-1.0", "8.2"],
          ["meilisearch", "Meilisearch", "MIT", "1.56"],
          ["opensearch", "OpenSearch", "Apache-2.0", "3.4"],
          ["elasticsearch", "Elasticsearch", "Elastic-2.0", "9.2"],
          ["rustfs", "RustFS", "Apache-2.0", "1.0"],
          ["pgadmin", "pgAdmin 4", "PostgreSQL", "9.11"],
        ].map(([kind, name, license, version]) => ({ kind, name, license, versions: [version], ports: [], runs_in_project: false })),
        { kind: "queue", name: "Queue worker", license: "", versions: [], ports: [], runs_in_project: true },
        { kind: "vite", name: "Vite", license: "", versions: [], ports: [], runs_in_project: true },
        ...[...own].map(([kind, d]) => ({ kind, name: d.name, license: "not said", versions: ["local"], ports: [], runs_in_project: false, defined: true })),
      ],
      wrong: [...wrongOwn].map(([kind, why]) => ({ kind, why })),
    }),
    "services.definition": ({ kind }) => {
      const d = own.get(String(kind)) ?? null;
      return { kind, path: `${DIR}\\services\\${kind}.toml`, text: d ? toToml(d) : "name = 1\n", said: d, wrong: d ? null : (wrongOwn.get(String(kind)) ?? "it isn't there"), instances: w.instances.filter((i) => i.kind === kind).map((i) => i.name) };
    },
    "services.updates": () => ({ instances: w.instances.filter((i) => !i.project).map((i) => ({ name: i.name, kind: i.kind, version: i.version, newer: query.has("update") && i.kind === "mysql" ? "9.7.9" : null, previous: i.kind === "redis" ? "8.10.1" : null })) }),
    "services.databases": ({ name }) => ({
      databases: find(String(name))?.kind === "redis"
        ? (find(String(name))!.external ? numbered : [{ name: "0", keys: 12 }]).map((d) => ({ name: d.name, keys: d.keys, bytes: 0, used_by: [] }))
        : find(String(name))?.external || name === "mysql-8.4"
        ? theirs.map((t) => ({ name: t.name, bytes: t.bytes, used_by: Object.keys(using).filter((h) => using[h] === t.name && !Object.values(held).flat().some((d) => d.used_by.includes(h))) }))
        : (held[String(name)] ?? []),
    }),
    "migrate.sites": herdPlan,
    "migrate.scan": () => {
      const attached = (port: number) => w.instances.find((i) => i.external && i.main_port === port)?.name ?? null;
      return query.has("blank")
        ? { servers: [], dbngin: [], dbngin_error: null, stopped: [], tools: [] }
        : {
            servers: [
              { kind: "mysql", port: 3307, version: "8.4.2", program: "DBngin (mysqld.exe)", attached: attached(3307) },
              { kind: "postgres", port: 5433, version: null, program: "Laravel Herd (postgres.exe)", attached: attached(5433) },
              { kind: "mongodb", port: 27018, version: null, program: "the container \"shop-documents\" (Docker)", attached: attached(27018) },
              { kind: "redis", port: 6380, version: "7.4.0", program: "the container \"shop-cache\" (Docker)", attached: attached(6380) },
            ],
            dbngin: [
              { name: "main", engine: "mysql", kind: "mysql", version: "8.4.2", port: 3307, running: true },
              { name: "old projects", engine: "mysql", kind: "mysql", version: "5.7.44", port: 3308, running: false },
            ],
            dbngin_error: null,
            containers: [
              { name: "blog-db-1", in: "Docker", kind: "mariadb", image: "mariadb:11.8", running: false, port: null },
              { name: "api-postgres", in: "Docker", kind: "postgres", image: "postgres:17", running: true, port: null },
            ],
            stopped: [{ name: "MariaDB", kind: "MariaDB" }],
            tools: [],
          };
    },
    "services.snapshots": () => ({ folder: `${DIR}\\snapshots`, snapshots: [] }),
    "php.list": () => ({ default: w.php[0] ?? null, versions: w.php.map((v) => ({ version: v, dir: `${DIR}\\php\\${v}`, installed: true, system: false, xdebug: false, xdebug_available: true })) }),
    "php.available": () => ({ releases: ["8.5", "8.4", "8.3"].map((line) => ({ line, version: `${line}.1`, archive: `php-${line}.1-nts-Win32-vs17-x64.zip`, installed: false })) }),
    "php.extensions": ({ php }) => ({ php, ini: `${DIR}\\php\\${php}\\php.ini`, static_build: false, toggles: [{ name: "xdebug", on: false }, { name: "intl", on: true }], built_in: ["mbstring"], distribution: ["intl", "xdebug"] }),
    "xdebug.status": () => ({ on: [], modes: ["debug"], output_dir: `${DIR}\\xdebug`, files: [] }),
    "node.list": () => ({ default: "24.11.0", versions: [{ version: "24.11.0", lts: "Krypton", dir: `${DIR}\\node\\24.11.0` }] }),
    "node.available": () => ({ releases: [{ line: 24, version: "24.11.0", lts: "Krypton", date: "2026-11-01", installed: true }] }),
    "footprint.get": () => ({
      processes: [
        { label: "Web server", count: 1, memory_bytes: 38_000_000, private_bytes: 21_000_000, cpu_percent: 0.1 },
        { label: "PHP 8.5.1 workers", count: 4, memory_bytes: 92_000_000, private_bytes: 34_000_000, cpu_percent: 0.3 },
        { label: "Kiln's app (WebView2)", count: 7, memory_bytes: 423_000_000, private_bytes: 160_000_000, cpu_percent: 0.4 },
      ],
      memory_bytes: 553_000_000,
      private_bytes: 215_000_000,
      folders: [{ label: "Download cache", path: `${DIR}\\downloads`, bytes: 104_857_600 }],
      disk_bytes: 104_857_600,
      cache_bytes: 104_857_600,
    }),
    "updates.check": () => ({ php: query.has("update") ? [{ version: w.php[0], newest: "8.5.2", update: w.php[0] !== "8.5.2" }] : [], kiln: kilnUpdate(false) }),
    "updates.kiln": () => ({ kiln: kilnUpdate(false) }),
    "updates.check_now": () => ({ kiln: kilnUpdate(true) }),
    "snapshots.settings": () => ({ auto: true, daily: false, keep: 10 }),
    "editor.get": () => ({ chosen: null, using: "code", found: [{ id: "code", name: "VS Code", exe: "code.exe" }], known: [{ id: "code", name: "VS Code" }] }),
    "ca.status": () => ({ intermediate_days_left: 300 }),
    "git.branches": ({ host }) => ({
      host,
      current: "main",
      branches: ["main", "coupon-field", "fix/checkout"],
      dirty: false,
      // One with a database Kiln made for it, one that shares the site's.
      worktrees: [
        { path: "D:\\Code\\shopchan-coupon-field", branch: "coupon-field", host: `coupon-field.${host}`, database: { on: "mysql-9.7", name: "shop_coupon_field" } },
        { path: "D:\\Code\\shopchan-fix-checkout", branch: "fix/checkout", host: `fix-checkout.${host}`, database: null },
      ],
      database: { on: "mysql-9.7", name: "shop" },
      shared_only: null,
    }),
    // Recording (ADR 0105): on for a site named in &recording, with one request of each kind.
    "queries.get": ({ host, request }) => {
      const now = Math.floor(Date.now() / 1000);
      const one = (id: string, ago: number, uri: string, status: number, took: number, queries: number, more = {}) => ({ id, at: now - ago, method: "GET", uri, route: null, action: null, status, ms: took, queries, sql_ms: took / 3, repeated: 0, slow: 0, http: 0, error: null, ...more });
      const requests = [
        one("a1", 4, "/orders", 200, 412.4, 63, { action: "App\\Http\\Controllers\\OrderController@index", repeated: 58, sql_ms: 231.7, slow: 1 }),
        one("a2", 9, "/", 200, 38.2, 4),
        one("a3", 31, "/checkout?step=2", 500, 121.9, 7, { error: "Illuminate\\Database\\QueryException" }),
        one("a4", 47, "/api/rates", 200, 640.1, 1, { http: 1 }),
      ];
      if (!request) return { host, recording: query.has("recording"), available: true, requests: query.has("recording") ? requests : [] };
      return {
        ...requests.find((r) => r.id === request)!,
        advice:
          request === "a1"
            ? ["The same query ran 58 times (88.4 ms) from app/Http/Controllers/OrderController.php:31: load it all before the loop, as with() does for a relation", "A query took 134.2 ms, from resources/views/orders/index.blade.php"]
            : [],
        memory: 23_068_672,
        more: 0,
        groups: [
          { sql: "select * from `sessions` where `id` = ? limit 1", from: null, on: "mysql", count: 1, ms: 1.2, slowest_ms: 1.2 },
          { sql: "select * from `orders` where `shop_id` = ? order by `created_at` desc limit 60", from: { file: "app/Http/Controllers/OrderController.php", line: 24 }, on: "mysql", count: 1, ms: 6.3, slowest_ms: 6.3 },
          { sql: "select * from `customers` where `customers`.`id` = ? limit 1", from: { file: "app/Http/Controllers/OrderController.php", line: 31 }, on: "mysql", count: 58, ms: 88.4, slowest_ms: 2.9 },
          { sql: "select count(*) as aggregate from `order_lines` inner join `products` on `products`.`id` = `order_lines`.`product_id` where `order_lines`.`order_id` in (?…) and `products`.`archived_at` is null", from: { file: "resources/views/orders/index.blade.php", line: null }, on: "mysql", count: 1, ms: 134.2, slowest_ms: 134.2 },
        ],
        calls: request === "a4" ? [{ method: "GET", url: "https://api.example.com/v1/rates", status: 200, ms: 588.3, from: { file: "app/Services/Rates.php", line: 18 } }] : [],
        cache: { hits: 3, misses: 1 },
        jobs: request === "a1" ? ["App\\Jobs\\SyncStock"] : [],
      };
    },
    "queue.get": ({ host, job }) => {
      if (job) {
        const f = failedJobs.find((x) => x.id === job)!;
        return { ...f, exception: `${f.error} in D:\\Code\\shopchan\\app\\Jobs\\SendInvoice.php:42\nStack trace:\n#0 app\\Jobs\\SendInvoice.php(31): App\\Services\\Mailer->send(Object(App\\Mail\\Invoice))\n#1 vendor\\laravel\\framework\\src\\Illuminate\\Container\\BoundMethod.php(36): App\\Jobs\\SendInvoice->handle()` };
      }
      const worker = w.instances.find((i) => i.kind === "queue" && i.project === SHOP);
      return { host, connection: "database", driver: "database", queues: [{ queue: "default", jobs: waitingJobs }, { queue: "mail", jobs: 1 }], queue_error: null, failed_total: failedJobs.length, failed: failedJobs, failed_error: null, worker: worker ? (worker.enabled ?? true) : null };
    },
    "requests.get": ({ host }) => ({
      log: `${DIR}\\logs\\access.log`,
      sites: [{ host, count: 42, failures: 1, median_ms: 18, p95_ms: 160, since: Date.now() / 1000 - 86_400, slowest: [], hours: Array.from({ length: 24 }, (_, i) => (i > 18 ? 6 : 0)), failing_hours: Array(24).fill(0), statuses: { "2xx": 40, "3xx": 1, "4xx": 0, "5xx": 1 } }],
    }),
    "site.commands": ({ host }) => ({ host, artisan: true, scripts: ["dev"], tools: ["pest", "pint"], suggested: [{ label: "Migrations", args: ["artisan", "migrate:status"] }] }),
    "env.show": ({ project }) => ({ path: `${project}\\.env`, keys: [{ key: "APP_URL", value: "https://shopchan.test", secret: false, kiln: true }, { key: "DB_PORT", value: "3306", secret: false, kiln: true }] }),
    "config.show": () => ({ label: ".env of shopchan.test", path: `${SHOP}\\.env`, exists: true, text: "APP_NAME=Shopchan\n", backups: [] }),
    "config.stage": ({ text }) => {
      staged = String(text);
      return { token: "0123456789abcdef0123456789abcdef" };
    },
    "jobs.list": () => [...jobs.values()].reverse().map((j) => ({ ...j, events: undefined })),
    "jobs.get": ({ job }) => {
      const found = jobs.get(Number(job));
      if (!found) throw `no job ${job}`;
      return found;
    },
    "jobs.stop": () => {
      stopAsked = true;
      return { stopped: true };
    },
    "jobs.start": ({ args, mode }) => {
      const id = nextJob++;
      jobs.set(id, { job: id, args: args as string[], mode: mode as "preview" | "apply", started: new Date().toISOString(), running: true, stoppable: (args as string[])[0] === "migrate" && mode === "apply", finished: null, events: [] });
      // After the answer, as kilnd does: the page subscribes before it asks.
      setTimeout(() => play(id, args as string[], mode as "preview" | "apply"), 0);
      return { job: id };
    },
  };

  if (scenario === "demo") Object.assign(reads, demoReads(DIR));
  // The wired site is on the other tool's server, as before a move, once the Migrate page is looked at.
  if (query.get("page") === "migrate" && held["mysql-9.7"]) held["mysql-9.7"] = [{ name: "journal", bytes: 9_437_184, used_by: [] }];
  if (query.has("mongo")) w.instances.push(instance("mongodb-9", "mongodb", { version: "9.0.4", ports: { mongodb: 27017 }, main_port: 27017 }));
  if (query.has("redis")) w.instances.push(instance("redis-8.10", "redis", { version: "8.10.3", ports: { redis: 6379 }, main_port: 6379 }));
  if (query.has("two")) w.instances.push(instance("mysql-8.4", "mysql", { version: "8.4.8", ports: { mysql: 3308 }, main_port: 3308, databases: true }));
  if (query.has("copying")) reads["jobs.start"]({ args: ["migrate", "databases", "mysql-3307", "mysql-9.7", "--as", "journal=journal_2", "--", "shopchan", "journal", "legacy", "reports"], mode: "apply" });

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
    pick_program: () => "D:\\Tools\\Odd Things\\broker.exe",
    pick_definition: () => ({ kind: "qdrant", text: toToml({ ...nats, name: "Qdrant", program: "D:\\Tools\\qdrant.exe", args: [], ports: [["main", 6333]], dotenv: { QDRANT_HOST: "http://127.0.0.1:{port}" }, stop: null, web: null }) }),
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
        const params = (p.params as Record<string, unknown>) ?? {};
        const delay = Number(query.get("delay") ?? 0);
        const reply = () => {
          if (query.getAll("fail").includes(method)) throw `(fake) ${method} failed: the state database is locked`;
          return answer(params);
        };
        return delay ? sleep(delay).then(reply) : reply();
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
