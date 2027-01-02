// The app's way into Kiln (ADR 0054 §3): every read and change is a call to `kilnd` through
// the app's Rust side, and the daemon's events come back as Tauri events. The shapes are
// the CLI's `--json` data (ADR 0053 §3).
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/** Whether the page runs inside the app, not in a plain browser. */
export const inApp = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export type DaemonState = "starting" | "running" | "too-old" | "unreachable";

/** The app of a project that serves itself (ADR 0102): what runs it, and how it is doing. */
export interface SiteApp {
  /** Its command as it would run; null when Kiln can't tell it (`problem` says why). */
  command: string | null;
  /** The command is its kiln.toml's. */
  from_file: boolean;
  scripts: { name: string; text: string }[];
  env: string[];
  problem: string | null;
  /** The process that runs it, once it was started. */
  instance: string | null;
  port: number | null;
  state: "stopped" | "starting" | "running" | "crashing" | "down";
  /** The user has agreed to this command: it starts without asking. */
  agreed: boolean;
}
export interface Site {
  host: string;
  url: string;
  driver: string;
  document_root: string;
  secure: boolean;
  source: "parked" | "link" | "alias";
  parked_in: string | null;
  php: { version: string | null; pinned: string | null; from_project: boolean; /** `pin`, `kiln.toml`, `.php-version` or `composer.json` (ADR 0106). */ asked_by?: string | null; fell_back: boolean } | null;
  in_hosts: boolean;
  /** The project's folder (ADR 0055 §1). */
  project: string;
  /** What it's built on (P4C-04): `laravel`, `statamic`, `symfony`, … `php`, `static`. */
  framework?: string;
  /** Its own app, when the project serves itself (ADR 0102); absent from an older kiln. */
  app?: SiteApp | null;
  /** The Git branch checked out in its folder, or the commit when detached (P4C-05). */
  git_branch?: string | null;
  /** Its address on the LAN while shared there (ADR 0076 §4). */
  lan_url?: string | null;
  /** The group it's shown in (ADR 0074). */
  group?: string | null;
  /** The main site, for another name of it (ADR 0083). */
  alias_of?: string | null;
  /** An extra name Kiln keeps (ADR 0083). */
  domain?: boolean;
  /** A main site's other names, and where each is kept (ADR 0083 §3). */
  aliases?: { host: string; from: "kiln" | "kiln.toml" }[];
  /** A database tool Kiln serves (ADR 0043), not a project: `phpmyadmin`, shown as "phpMyAdmin". */
  tool?: { name: string; display: string } | null;
  framework_version: string | null;
  node: { version: string | null; asked_by: string | null; asks_for: string | null; fell_back: boolean; /** False when nothing in the project runs on Node; absent from an older kiln. */ used?: boolean };
}
export interface Proxy {
  host: string;
  url: string;
  target: string | null;
  in_hosts: boolean;
}
export interface SitesList {
  parked: string[];
  sites: Site[];
  proxies: Proxy[];
  skipped: { folder: string; reason: string }[];
  warnings: string[];
}
/**
 * A site's own processes (ADR 0060, 0076): shown on its page, not with the services (ADR 0092
 * §4). Reverb runs in a project too, but sites connect to it like a server, so it is a service.
 */
export const devProcessKinds = ["queue", "scheduler", "vite", "dumps", "stripe", "tunnel", "app"];
export const isDevProcess = (i: { kind: string }) => devProcessKinds.includes(i.kind);

export interface Instance {
  name: string;
  kind: string;
  version: string;
  ports: Record<string, number>;
  /** The port apps connect to (for Mailpit, SMTP, not its web page). */
  main_port: number | null;
  /** The sites whose .env points at it (ADR 0056 §1). */
  used_by: string[];
  /** The host of the site serving its web page, such as mailpit.test. */
  web: string | null;
  /** It holds databases: dump, restore and browse. */
  databases: boolean;
  enabled: boolean;
  running: boolean;
  /** It keeps exiting soon after each start, and the supervisor keeps restarting it (I-94); absent from an older kiln. */
  failing?: boolean;
  project: string | null;
  /** A tunnel's public address, once it's up (ADR 0076). */
  shared_url?: string | null;
  /** What `kiln env use` writes into a site's .env (ADR 0068 §3). */
  env: [string, string][];
  /** A server Kiln doesn't run, attached for wiring, dumps and snapshots (ADR 0091). */
  external?: boolean;
}
/** `git.branches` (ADR 0075). */
export interface GitBranches {
  host: string;
  current: string;
  branches: string[];
  dirty: boolean;
  worktrees: { path: string; branch: string | null; host: string | null; /** Made by Kiln for it (ADR 0098). */ database?: SiteDatabase | null }[];
  /** The database a worktree would share, or why it can't get one of its own. */
  database?: SiteDatabase | null;
  shared_only?: string | null;
}
/** A database on a service (`on`: its name), or an SQLite file (`on`: "sqlite", `name`: the file). */
export interface SiteDatabase {
  on: string;
  name: string;
}
/** `editor.get` (ADR 0085 §2): the editors Kiln finds, and the one sites open in. */
export interface EditorInfo {
  chosen: string | null;
  using: string | null;
  found: { id: string; name: string; exe: string }[];
  known: { id: string; name: string }[];
}
/** `snapshots.settings` (ADR 0086 §5). */
export interface SnapshotSettings {
  auto: boolean;
  daily: boolean;
  keep: number;
}
/** `xdebug.status` (ADR 0088 §2). */
export interface XdebugStatus {
  on: string[];
  modes: string[];
  output_dir: string;
  files: { name: string; bytes: number; at: number }[];
}
/** `services.updates` (ADR 0090): each instance's version, a newer pinned patch, the one before. */
export interface ServiceUpdates {
  instances: { name: string; kind: string; version: string; newer: string | null; previous: string | null }[];
}
/** `site.commands` (ADR 0084 §3): what a site can run. */
export interface SiteCommands {
  host: string;
  artisan: boolean;
  scripts: string[];
  tools: string[];
  suggested: { label: string; args: string[]; warn?: string | null }[];
}
/** `services.snapshots` (ADR 0079). */
export interface ServiceSnapshotsList {
  folder: string;
  snapshots: { file: string; database: string; bytes: number; kind?: "taken" | "auto" | "kept"; reason?: string | null }[];
}
/** `services.databases` (ADR 0068 §1). */
export interface ServiceDatabases {
  /** `unfinished`: a copy of Kiln's that was cut off; the next one of its name replaces it. */
  databases: { name: string; bytes: number; used_by: string[]; unfinished?: boolean; /** Redis (ADR 0113): how many keys; it doesn't say how much they take. */ keys?: number }[];
  /** Loads that were cut off (ADR 0116), oldest first for each database; `database` null: of the whole server. Only `before` the
   * first was it surely whole. */
  left?: { database: string | null; attempts: { what: string; before: string | null; began: string }[] }[];
}
/** `migrate.scan` (ADR 0097 §1): the database servers other tools have on this PC. */
export interface MigrateScan {
  servers: { kind: string | null; port: number; version: string | null; program: string; attached: string | null }[];
  dbngin: { name: string; engine: string; kind: string | null; version: string; port: number; running: boolean }[];
  dbngin_error: string | null;
  /** Those of Docker and Podman (ADR 0108); one that runs with a port is among the servers too. */
  containers?: { name: string; in: string; kind: string; image: string; running: boolean; paused?: boolean; port: number | null }[];
  stopped: { name: string; kind: string }[];
  tools: { name: string; folder: string }[];
}
/** What `kiln migrate databases` would do, in its preview's result (ADR 0099 §2). */
export interface CopyPlan {
  from: string;
  to: string;
  source: string;
  destination: string;
  notes: string[];
  databases: { database: string; to: string; bytes: number; tables: number; /** Redis. */ keys?: number; /** MongoDB. */ collections?: number; state: "ready" | "replaces" | "blocked"; why: string[]; notes: string[] }[];
}
/** A database being copied: where it is, then how it ended. Only `verified` was compared and is the same. */
export interface CopyItem {
  database: string;
  to: string;
  state: "waiting" | "reading" | "loading" | "checking" | "verified" | "copied" | "failed" | "skipped";
  bytes?: number;
  tables?: number;
  rows?: number;
  /** Redis: those that are the same, and those whose time was up meanwhile. */
  keys?: number;
  expired?: number;
  /** MongoDB. */
  collections?: number;
  documents?: number;
  /** The sites that used the original when it was copied. */
  sites?: string[];
  differences?: string[];
  /** What is worth knowing of the copy: accounts and collations that aren't on the new server. */
  notes?: string[];
  dump?: string;
  why?: string | string[];
}
/** Something Herd serves (ADR 0101): a parked folder, a project with its names, or a proxy. */
export interface HerdItem {
  /** The folder's path, or the site's name: what the command takes. */
  id: string;
  kind: "folder" | "site" | "proxy";
  folder: string | null;
  target: string | null;
  /** A site's other names, or a folder's sites. */
  names: string[];
  https: boolean;
  php: string | null;
  /** Its PHP version in Herd, when Kiln doesn't have it. */
  lacks_php: string | null;
  https_waits: boolean;
  state: "ready" | "have" | "blocked" | "done" | "failed";
  does: string[];
  notes: string[];
  why: string[];
  /** It failed, and some of it is in Kiln all the same. */
  partly?: boolean;
}
/** `migrate.sites`: what Kiln would do with Herd's sites. `herd` null: it isn't on this PC. */
export interface HerdPlan {
  herd: { folder: string; tld: string } | null;
  items: HerdItem[];
  /** An earlier import can be taken back. */
  can_undo: boolean;
  notes?: string[];
  php_missing?: string[];
  https_waits?: boolean;
}
/** How an import ended. */
export interface HerdReport {
  items: HerdItem[];
  names_missing?: string[];
  address?: string | null;
}
/** `jobs.list`'s rows, and `jobs.get` with the lines so far. */
export interface JobRecord {
  job: number;
  args: string[];
  mode: "preview" | "apply";
  started: string;
  running: boolean;
  /** `jobs.stop` works on it: `kiln run`, and a copy of databases (ADR 0109). */
  stoppable?: boolean;
  finished: JobFinished | null;
  events?: JobEvent[];
}
export interface ServicesList {
  supervisor_running: boolean;
  instances: Instance[];
}
export interface Operation {
  id: number;
  at_ms: number | null;
  state: string;
  kind: string;
  description: string;
}
export interface HistoryList {
  operations: Operation[];
  hidden: number;
}

export interface Finding {
  area: string;
  status: "ok" | "info" | "warn" | "fail";
  message: string;
  fix?: string;
  /** The fix as kiln's arguments, when the app can run it (ADR 0081 §6). */
  run?: string[];
}
export interface DoctorReport {
  findings: Finding[];
}
export interface PortSetting {
  port: number;
  auto: boolean;
}
export interface KilnSettings {
  tld: string;
  http: PortSetting;
  https: PortSetting;
  php_workers: number;
  mcp_allow_changes?: boolean;
  /** How far AI assistants may go (ADR 0100). */
  mcp_access?: "read" | "isolate" | "change";
  check_kiln_updates?: boolean;
  /** Kiln answers every name under its TLD; the hosts file isn't needed (ADR 0078). */
  wildcard_dns?: boolean;
  /** The folder new services keep their data in, if the user chose one (ADR 0092 §5). */
  services_data_folder?: string | null;
  /** Kiln's own services folder, used when none is chosen. */
  services_data_default?: string;
}

export interface LogSource {
  id: string;
  group: string;
  label: string;
  path: string;
  exists: boolean;
  bytes: number | null;
  modified_ms: number | null;
  /** `<log>.1`, the lines before the last rotation, if there is one (ADR 0092 §1). */
  older?: string | null;
}
export interface LogSources {
  sources: LogSource[];
}
export interface LogTail {
  source: string;
  path: string;
  lines: string[];
  offset: number;
  reset: boolean;
}

export interface Footprint {
  // private_bytes: their own memory, without what they share; null when Windows doesn't tell.
  processes: { label: string; count: number; memory_bytes: number; private_bytes: number | null; cpu_percent: number }[];
  memory_bytes: number;
  private_bytes: number | null;
  folders: { label: string; path: string; bytes: number }[];
  disk_bytes: number;
  cache_bytes: number;
}

export interface Updates {
  php: { version: string; newest: string; update: boolean }[];
  kiln: KilnUpdate;
}

/** A newer Kiln (ADR 0096): `updates.kiln` when checking is on, `updates.check_now` once. */
export interface KilnUpdate {
  version: string;
  checking: boolean;
  latest: string | null;
  update: boolean;
  /** Installed with its setup, so it can update itself: not a build run from its folder. */
  can_install?: boolean;
  error: string | null;
  page: string;
}

export interface SiteRequests {
  host: string;
  count: number;
  failures: number;
  median_ms: number;
  p95_ms: number;
  since: number;
  slowest: { at: number; method: string; uri: string; status: number; ms: number }[];
  /** Requests in each of the last 24 hours, oldest first (P4C-05). */
  hours?: number[];
  /** Of those, the ones that failed (5xx). */
  failing_hours?: number[];
  statuses?: { "2xx": number; "3xx": number; "4xx": number; "5xx": number };
}
/** `queries.get` (ADR 0105): what the recorded requests to a site did. */
export interface RecordedRequest {
  id: string;
  /** Seconds since 1970. */
  at: number;
  method: string;
  uri: string;
  route: string | null;
  action: string | null;
  status: number;
  ms: number;
  queries: number;
  sql_ms: number;
  /** Queries that ran five times or more, the same from the same line. */
  repeated: number;
  slow: number;
  http: number;
  /** The class of the exception it ended in. */
  error: string | null;
}
export interface QueriesList {
  host: string;
  recording: boolean;
  /** Kiln can record it: a Laravel site, on Windows. */
  available: boolean;
  requests: RecordedRequest[];
}
interface Place {
  file: string;
  /** None for a Blade view, whose compiled lines aren't its own. */
  line: number | null;
}
/** One request in full. */
export interface RequestDetail extends RecordedRequest {
  advice: string[];
  memory: number;
  more: number;
  groups: { sql: string; from: Place | null; on: string; count: number; ms: number; slowest_ms: number }[];
  calls: { method: string; url: string; status: number; ms: number | null; from: Place | null }[];
  cache: { hits: number; misses: number };
  jobs: string[];
}
/** A job that failed, as the app's own list has it (ADR 0107). */
export interface FailedJob {
  id: string;
  job: string;
  connection: string;
  queue: string;
  /** Seconds since 1970; 0 when the app doesn't say. */
  at: number;
  /** The first line of what went wrong. */
  error: string;
}
export interface SiteQueue {
  host: string;
  connection: string;
  driver: string;
  queues: { queue: string; jobs: number }[];
  queue_error: string | null;
  failed_total: number;
  /** The newest 50. */
  failed: FailedJob[];
  failed_error: string | null;
  /** The one queue Kiln's worker takes. */
  worker_queue?: string;
  /** Kiln's queue worker for it: whether it should run, or null for none. */
  worker: boolean | null;
}
export interface RequestsList {
  log: string;
  sites: SiteRequests[];
}

export interface ServiceKind {
  kind: string;
  name: string;
  license: string;
  versions: string[];
  ports: { role: string; usual: number; what: string }[];
  runs_in_project: boolean;
  /** The user's own (ADR 0110). */
  defined?: boolean;
}
export interface ServicesCatalog {
  kinds: ServiceKind[];
  /** Definitions of the user's own that can't be read, and why. */
  wrong?: { kind: string; why: string }[];
}
export interface ServiceLogs {
  files: { path: string; lines: string[] }[];
}
export interface EnvShow {
  path: string;
  keys: { key: string; value: string; secret: boolean; kiln: boolean }[];
}

/** What's set up (`kiln setup`, ADR 0057 §1). */
export interface SetupStatus {
  ready: boolean;
  web: { installed: boolean; running: boolean };
  php: { versions: string[]; default: string | null };
  composer: boolean;
  node: number;
  ca: { exists: boolean; trusted: boolean | null };
  hosts: { sites: number; missing: string[] };
  /** Kiln answers every name under its TLD (ADR 0078); absent from an older kiln. */
  wildcard_dns?: boolean;
  shims_on_path: boolean;
  login_item: "app" | "daemon" | "other" | "none";
}

export interface PhpList {
  /** What was chosen as the default, if anything. */
  default: string | null;
  /** The version sites run on by default: the chosen one, or else the newest. */
  serves?: string | null;
  versions: { version: string; dir: string; installed: boolean; system: boolean; xdebug?: boolean; xdebug_available?: boolean }[];
}
export interface PhpAvailable {
  releases: { line: string; version: string; archive: string; installed: boolean }[];
}
export interface PhpExtensions {
  php: string;
  ini: string;
  static_build: boolean;
  toggles: { name: string; on: boolean }[];
  built_in: string[];
  distribution: string[];
}
export interface NodeList {
  default: string | null;
  versions: { version: string; lts: string | null; dir: string }[];
}
export interface NodeAvailable {
  releases: { line: number; version: string; lts: string | null; date: string; installed: boolean }[];
}

/** One line a job printed (ADR 0053 §1). */
export interface JobEvent {
  type: "note" | "warning" | "progress" | "step" | "preview" | "confirm" | "item";
  text?: string;
  label?: string;
  done?: number;
  total?: number | null;
  summary?: string;
  changes?: { target: string; before: string | null; after: string | null }[];
  question?: string;
  /** Words that tie the yes to what was shown: they go with the command when it is run (ADR 0102 §3). */
  with?: string[];
  /** One of the things a long change works through, and where it is (ADR 0099 §2). */
  item?: CopyItem | HerdItem;
}
export interface JobFinished {
  job: number;
  ok: boolean;
  exit: number | null;
  needs_confirmation: boolean;
  last: { type: "result" | "error"; message?: string; data?: unknown };
}

export function call<T>(method: string, params?: unknown): Promise<T> {
  return invoke<T>("api", { method, params: params ?? null });
}

export const daemonState = () => invoke<DaemonState>("daemon_state");
export const onDaemon = (handler: (state: DaemonState) => void): Promise<UnlistenFn> =>
  listen<DaemonState>("kiln-daemon", (e) => handler(e.payload));
export const onReconnected = (handler: () => void): Promise<UnlistenFn> => listen("kiln-reconnected", () => handler());

interface Notification {
  method: string;
  params: Record<string, unknown>;
}
export const onEvent = (handler: (note: Notification) => void): Promise<UnlistenFn> =>
  listen<Notification>("kiln-event", (e) => handler(e.payload));

/** How often a job that goes on is asked whether it has ended. */
const ASK_AGAIN_MS = 3000;

/**
 * Runs a change as a job and waits for it to end, passing each line it prints to `onLine`.
 * `preview` stops at the command's confirmation (ADR 0053 §4).
 */
export async function runJob(args: string[], mode: "preview" | "apply", onLine?: (event: JobEvent) => void, onStart?: (job: number) => void): Promise<JobFinished> {
  let id: number | null = null;
  let delivered = 0;
  const early: Notification[] = [];
  let settle: (done: JobFinished) => void = () => {};
  let lose: (why: Error) => void = () => {};
  const finished = new Promise<JobFinished>((resolve, reject) => ([settle, lose] = [resolve, reject]));
  // Lost while nobody waits for it yet is said by the calls below.
  finished.catch(() => {});
  const seen = (note: Notification) => {
    if (note.params.job !== id) return;
    if (note.method === "job.event") {
      delivered += 1;
      onLine?.(note.params.event as JobEvent);
    }
    if (note.method === "job.finished") settle(note.params as unknown as JobFinished);
  };
  // Subscribed before the job starts, so no line is missed; lines that arrive before its id
  // is known wait in `early`.
  const unlisten = await onEvent((note) => (id === null ? early.push(note) : seen(note)));
  let started: string | null = null;
  // Its end isn't told again: a kilnd that was away is asked, and one started anew doesn't know it.
  const ask = () => {
    if (id === null || started === null) return;
    call<JobRecord>("jobs.get", { job: id })
      .then((record) => {
        if (record.started !== started) throw new Error(`no job ${id}`);
        if (!record.finished) return;
        // The lines that never came, too.
        (record.events ?? []).slice(delivered).forEach((e) => onLine?.(e));
        delivered = Math.max(delivered, record.events?.length ?? 0);
        settle(record.finished);
      })
      .catch((e) => message(e).includes(`no job ${id}`) && lose(new Error("Kiln's daemon was started again meanwhile, so how this ended isn't known.")));
  };
  const unconnect = await onReconnected(ask);
  // And now and then, should an event be lost: nothing waits for ever on one (I-193).
  const asking = setInterval(ask, ASK_AGAIN_MS);
  try {
    id = (await call<{ job: number }>("jobs.start", { args, mode })).job;
    onStart?.(id);
    early.splice(0).forEach(seen);
    // A job that finished before the events arrived: its record has the end.
    const record = await call<{ running: boolean; started: string; finished: JobFinished | null; events: JobEvent[] }>("jobs.get", { job: id });
    started = record.started;
    if (!record.running && record.finished) {
      // Only the lines its events didn't already bring.
      record.events.slice(delivered).forEach((e) => onLine?.(e));
      return record.finished;
    }
    return await finished;
  } finally {
    clearInterval(asking);
    unlisten();
    unconnect();
  }
}

/**
 * Follows a job started earlier, perhaps by a page the user has since left: kilnd keeps its lines
 * (ADR 0099 §3). `onRecord` gets the job with every line so far, again after each reconnection, and
 * must start over from them; `onLine` each one after. A line may come twice. `onLost`: kilnd was started
 * again meanwhile and doesn't know the job. Returns a function that stops following.
 */
export function followJob(id: number, on: { onRecord: (job: JobRecord) => void; onLine: (event: JobEvent) => void; onEnd: (end: JobFinished) => void; onLost: () => void }): () => void {
  let live = true;
  // Lines that come while the record is asked for wait here, so none is missed.
  let early: Notification[] | null = [];
  let started: string | null = null;
  const seen = (note: Notification) => {
    if (note.params.job !== id) return;
    if (note.method === "job.event") on.onLine(note.params.event as JobEvent);
    if (note.method === "job.finished") end(note.params as unknown as JobFinished);
  };
  let ended = false;
  const end = (how: JobFinished) => {
    if (!ended) on.onEnd(how);
    ended = true;
  };
  const read = async () => {
    early = [];
    try {
      const record = await call<JobRecord>("jobs.get", { job: id });
      if (!live) return;
      // Another job under the same number: kilnd counts from 1 again when it starts.
      if (started !== null && record.started !== started) return on.onLost();
      started = record.started;
      on.onRecord(record);
      const waited = early ?? [];
      early = null;
      if (record.finished) end(record.finished);
      else waited.forEach(seen);
    } catch (e) {
      if (!live) return;
      if (message(e).includes(`no job ${id}`)) on.onLost();
      // Not answering is said by the window: asked again until it does, as lines wait meanwhile.
      else setTimeout(() => live && void read(), 2000);
    }
  };
  const stops: (() => void)[] = [];
  const keep = (stop: () => void) => (live ? stops.push(stop) : stop());
  onEvent((note) => (!live ? undefined : early ? early.push(note) : seen(note))).then((stop) => {
    keep(stop);
    if (live) void read();
  });
  onReconnected(() => live && void read()).then(keep);
  // Now and then, should its last event be lost (I-193).
  const asking = setInterval(() => {
    if (early) return;
    call<JobRecord>("jobs.get", { job: id })
      .then((record) => live && !ended && record.finished && void read())
      .catch(() => {});
  }, ASK_AGAIN_MS);
  keep(() => clearInterval(asking));
  return () => {
    live = false;
    stops.forEach((stop) => stop());
  };
}

export const windowAction = (action: "minimise" | "maximise" | "close") => invoke("window_action", { action });
export const closeNoticeRead = () => invoke("close_notice_read");
export const showMain = () => invoke("show_main");
export const hidePopup = () => invoke("hide_tray_popup");
export const quit = () => invoke("quit");
export const openSite = (host: string) => invoke("open_site", { host });
/** A site's folder in Explorer, by its host name (ADR 0055 §2). */
export const openFolder = (host: string) => invoke("open_folder", { host });
/** Opens a log's folder in Explorer, by its source id: the app's side looks the path up. */
export const openLogFolder = (source: string) => invoke("open_log_folder", { source });
export const openReleases = () => invoke("open_releases");
/** Windows' open dialog for a .sql file (ADR 0056 §3). */
export const pickSql = (title: string) => invoke<string | null>("pick_sql", { title });
/** Windows' open dialog for a program: its path, or null. */
export const pickProgram = (title: string) => invoke<string | null>("pick_program", { title });
/** The same for a service's .toml file, which the app reads: what it is called and says, or null. */
export const pickDefinition = (title: string) => invoke<{ kind: string; text: string } | null>("pick_definition", { title });
/** Windows' save dialog, for where a dump goes. */
export const pickSave = (title: string, name: string) => invoke<string | null>("pick_save", { title, name });
/** Windows' folder dialog: the folder chosen, or null. */
export const pickFolder = (title: string) => invoke<string | null>("pick_folder", { title });

/** A site name as Kiln takes it: nothing a command line could read as an option (ADR 0055 §3). */
export function siteName(text: string): string | null {
  const name = text.trim().toLowerCase().replace(/\.test$/, "");
  return /^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$/.test(name) ? name : null;
}
/** A proxy's target: a port, or a loopback address with a port. */
export function proxyTarget(text: string): string | null {
  const t = text.trim();
  if (/^\d{1,5}$/.test(t)) return Number(t) > 0 && Number(t) < 65536 ? t : null;
  const m = /^(?:https?:\/\/)?(127\.0\.0\.1|localhost|\[::1\]):(\d{1,5})$/.exec(t);
  return m && Number(m[2]) > 0 && Number(m[2]) < 65536 ? t : null;
}
export const setTray = (state: "running" | "attention" | "stopped", tooltip: string) => invoke("set_tray", { state, tooltip });
export const fitPopup = (height: number) => invoke("fit_popup", { height });

export interface AppSettings {
  start_in: "window" | "tray";
  close_notice_shown: boolean;
  onboarding_dismissed: boolean;
  /** Windows notifications turned off (ADR 0087 §2). */
  toasts_off?: boolean;
}
export const settingsGet = () => invoke<AppSettings>("settings_get");
/** What Kiln's login item starts (ADR 0054 §6). */
export const loginItem = () => invoke<"app" | "daemon" | "other" | "none">("login_item");
export const setOnboardingDismissed = (dismissed: boolean) => invoke("set_onboarding_dismissed", { dismissed });
export const setStartIn = (startIn: "window" | "tray") => invoke("set_start_in", { startIn });
/** Windows notifications on or off (ADR 0087 §2); the app's list fills either way. */
export const setToasts = (on: boolean) => invoke("set_toasts", { on });

/** A job's error, or what a failed call said, in words for the page. */
export function message(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return String(error);
}
