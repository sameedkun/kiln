// The dev harness's demo data (dev.html?scenario=demo): a few made-up projects, for the
// README's screenshots (scripts/screenshots.mjs). Nobody's real names or folders. It fills the
// fake daemon's world and answers a few reads with more to look at.
import type { Instance, Operation, Proxy, Site } from "../app/api";

const CODE = "D:\\Code";
const HOUR = 3_600_000;

export const demoSites = (site: (host: string, project: string, extra?: Partial<Site>) => Site): Site[] => [
  site("shop.test", `${CODE}\\shop`, { framework_version: "13.8.0", git_branch: "main", aliases: [{ host: "admin.shop.test", from: "kiln" }] }),
  site("admin.shop.test", `${CODE}\\shop`, { source: "alias", alias_of: "shop.test", domain: true }),
  site("api.test", `${CODE}\\api`, { framework_version: "13.8.0", git_branch: "feature/invoices", php: { version: "8.4.29", pinned: "8.4", from_project: true, fell_back: false } }),
  site("journal.test", `${CODE}\\journal`, { driver: "wordpress", framework: "wordpress", framework_version: "7.0", git_branch: null, document_root: `${CODE}\\journal` }),
  site("docs.test", `${CODE}\\docs`, { driver: "static", framework: "static", framework_version: null, git_branch: "main", php: null, document_root: `${CODE}\\docs` }),
];

export const demoProxies: Proxy[] = [
  { host: "mailpit.test", url: "https://mailpit.test", target: "http://127.0.0.1:8025", in_hosts: true },
  { host: "rustfs.test", url: "https://rustfs.test", target: "http://127.0.0.1:9001", in_hosts: true },
];

export const demoInstances = (instance: (name: string, kind: string, extra?: Partial<Instance>) => Instance): Instance[] => {
  const project = `${CODE}\\shop`;
  return [
    instance("mysql-9.7", "mysql", { version: "9.7.4", ports: { mysql: 3306 }, main_port: 3306, used_by: ["shop.test", "journal.test"], databases: true, env: [["DB_CONNECTION", "mysql"], ["DB_HOST", "127.0.0.1"], ["DB_PORT", "3306"]] }),
    instance("postgres-18", "postgres", { version: "18.4", ports: { postgres: 5432 }, main_port: 5432, used_by: ["api.test"], databases: true }),
    instance("redis-8.10", "redis", { version: "8.10.3", ports: { redis: 6379 }, main_port: 6379, used_by: ["shop.test"], env: [["REDIS_CLIENT", "phpredis"], ["REDIS_HOST", "127.0.0.1"], ["REDIS_PORT", "6379"]] }),
    instance("mailpit-1", "mailpit", { version: "1.31.6", ports: { smtp: 1025, http: 8025 }, main_port: 1025, used_by: ["shop.test"], web: "mailpit.test" }),
    instance("rustfs-1", "rustfs", { version: "1.0.4", ports: { s3: 9000, console: 9001 }, main_port: 9000, used_by: ["shop.test"], web: "rustfs.test" }),
    instance("queue-shop", "queue", { version: "13.8.0", project }),
    instance("queue-shop-2", "queue", { version: "13.8.0", project }),
    instance("scheduler-shop", "scheduler", { version: "13.8.0", project }),
    instance("vite-shop", "vite", { version: "8.3.8", project, ports: { vite: 5173 } }),
  ];
};

export const demoHistory = (now: number): Operation[] =>
  [
    [21, 0.2, "php.ini.extension", "PHP 8.5.1: imagick turned on"],
    [20, 0.4, "project.env.keys", `${CODE}\\shop\\.env: CACHE_STORE, SESSION_DRIVER, QUEUE_CONNECTION`],
    [19, 2, "project.env.keys", `${CODE}\\api\\.env: DB_CONNECTION, DB_HOST, DB_PORT, DB_DATABASE and 2 more`],
    [18, 3, "daemon.autostart", "Kiln's app (in the tray) starts at login (HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run)"],
    [17, 26, "env.user_path.prepend", "C:\\Users\\you\\AppData\\Local\\Kiln\\bin\\shims first on your user PATH"],
    [16, 26.1, "nrpt_rule", "every .test name answered by Kiln (Windows name resolution policy)"],
    [15, 26.2, "trust.ca.user", "trusted for your account: CN=Kiln Local Development CA"],
  ].map(([id, hours, kind, description]) => ({ id: Number(id), at_ms: now - Number(hours) * HOUR, state: "in effect", kind: String(kind), description: String(description) }));

/** What `kiln env use` shows before it writes, for api.test and Redis. */
export const demoEnvUse = {
  summary: `Set 3 key(s) in ${CODE}\\api\\.env`,
  changes: [
    { target: "CACHE_STORE", before: "database", after: "redis" },
    { target: "SESSION_DRIVER", before: "database", after: "redis" },
    { target: "QUEUE_CONNECTION", before: "database", after: "redis" },
  ],
};

const appLog = [
  "[2026-12-22 14:02:11] local.INFO: Order #1042 placed {\"total\":129.5}",
  "[2026-12-22 14:02:12] local.INFO: Receipt queued for ada@example.test",
  "[2026-12-22 14:05:40] local.WARNING: Payment retried {\"order\":1043,\"attempt\":2}",
  "[2026-12-22 14:05:43] local.INFO: Order #1043 placed {\"total\":48}",
  "[2026-12-22 14:09:27] local.ERROR: Stock service timed out after 5 s {\"sku\":\"MUG-01\"}",
  "[2026-12-22 14:09:32] local.INFO: Stock service answered {\"sku\":\"MUG-01\",\"left\":17}",
];

/** Reads the demo answers in place of the fake daemon's own. */
export function demoReads(dir: string): Record<string, (p: Record<string, unknown>) => unknown> {
  return {
    "php.list": () => ({
      default: "8.5.1",
      versions: ["8.5.1", "8.4.29", "8.3.36"].map((version) => ({ version, dir: `${dir}\\php\\${version}`, installed: true, system: false, xdebug: version === "8.4.29", xdebug_available: true })),
    }),
    "php.available": () => ({ releases: ["8.5", "8.4", "8.3", "8.2"].map((line) => ({ line, version: { "8.5": "8.5.1", "8.4": "8.4.29", "8.3": "8.3.36", "8.2": "8.2.33" }[line], archive: "", installed: line !== "8.2" })) }),
    "requests.get": ({ host }) => ({
      log: `${dir}\\logs\\access.log`,
      sites: [
        {
          host,
          count: 1284,
          failures: 3,
          median_ms: 24,
          p95_ms: 182,
          since: Date.now() / 1000 - 86_400,
          slowest: [],
          hours: [0, 0, 0, 0, 0, 2, 14, 38, 61, 92, 118, 84, 47, 96, 131, 142, 109, 88, 73, 41, 22, 64, 48, 14],
          failing_hours: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0],
          statuses: { "2xx": 1201, "3xx": 74, "4xx": 6, "5xx": 3 },
        },
      ],
    }),
    "env.show": ({ project }) => ({
      path: `${project}\\.env`,
      keys: [
        { key: "APP_URL", value: "https://shop.test", secret: false, kiln: true },
        { key: "DB_CONNECTION", value: "mysql", secret: false, kiln: true },
        { key: "DB_DATABASE", value: "shop", secret: false, kiln: true },
      ],
    }),
    "logs.sources": () => ({
      sources: [
        { id: "app:shop.test", group: "Apps", label: "shop.test", path: `${CODE}\\shop\\storage\\logs\\laravel.log`, exists: true, bytes: 48_000, modified_ms: Date.now() },
        { id: "app:api.test", group: "Apps", label: "api.test", path: `${CODE}\\api\\storage\\logs\\laravel.log`, exists: true, bytes: 12_000, modified_ms: Date.now() },
        { id: "service:mysql-9.7", group: "Services", label: "mysql-9.7", path: `${dir}\\services\\mysql-9.7\\error.log`, exists: true, bytes: 9_000, modified_ms: Date.now() },
        { id: "service:queue-shop", group: "Dev processes", label: "queue-shop", path: `${dir}\\processes\\queue-shop\\queue-shop.log`, exists: true, bytes: 9_000, modified_ms: Date.now() },
        { id: "web", group: "Kiln", label: "Web server", path: `${dir}\\logs\\caddy.log`, exists: true, bytes: 21_000, modified_ms: Date.now() },
      ],
    }),
    "logs.tail": ({ source }) => ({ source: String(source), path: `${CODE}\\shop\\storage\\logs\\laravel.log`, lines: appLog, offset: 1000, reset: false }),
    "doctor.report": () => ({
      findings: [
        { area: "sites", status: "warn", message: "docs.test: its folder has no index.html, so its home page answers 404" },
        { area: "php", status: "info", message: "PHP 8.3 gets security fixes only, until 31 Dec 2027" },
        { area: "web", status: "ok", message: "Caddy 2.10.2 installed and running" },
        { area: "certificates", status: "ok", message: "Kiln's certificate authority is trusted; 26 days left on the intermediate" },
        { area: "dns", status: "ok", message: "Kiln answers every .test name" },
        { area: "services", status: "ok", message: "5 of 5 services answer" },
      ],
    }),
    "git.branches": ({ host }) => ({ host, current: "main", branches: ["main", "feature/checkout"], dirty: false, worktrees: [], database: { on: "mysql-9.7", name: "shop" }, shared_only: null }),
  };
}
