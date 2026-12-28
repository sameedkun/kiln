import { ArrowDownload16Regular, Camera16Regular, ArrowLeft16Regular, Delete16Regular, Open16Regular, Play16Filled, Stop16Filled } from "@fluentui/react-icons";
import { useState } from "react";
import { Button } from "../components/Button";
import { Dialog } from "../components/Dialog";
import { Notice } from "../components/Notice";
import { Page } from "../components/Page";
import { Detail, Row, RowName, Section } from "../components/Rows";
import { Select } from "../components/Select";
import { Status } from "../components/Status";
import { Tabs } from "../components/Tabs";
import { Tag } from "../components/Tag";
import { TextField } from "../components/TextField";
import { type Instance, type LogSources, type ServicesCatalog, type ServiceSnapshotsList, type ServiceDatabases, type ServiceUpdates, type ServicesList, type SitesList } from "./api";
import { useChanges } from "./Change";
import { ConfigEditor } from "./ConfigEditor";
import { DefineDialog } from "./DefineDialog";
import { downLabel, mainPort, serviceState } from "./Home";
import { useRead } from "./hooks";
import { LogPanel } from "./LogsPage";
import { ReadState } from "./ReadState";
import { stampTime } from "./words";
import { databaseName, DumpDialog, JobDialog, PortsDialog, RemoveDialog, RestoreDialog, WireDialog } from "./ServicesPage";

/** Bytes as people read them: "0 B", "46.0 MB". */
export function size(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let n = bytes / 1024;
  let unit = 0;
  while (n >= 1024 && unit < units.length - 1) {
    n /= 1024;
    unit += 1;
  }
  return `${n.toFixed(1)} ${units[unit]}`;
}

type Open = "ports" | "wire" | "dump" | "restore" | "remove" | "pgadmin" | { drop: string } | { dumpOne: string };

// One service (ADR 0068): what it is, its databases, logs, .env values and tools.
export function ServicePage({ name, go }: { name: string; go: (page: string) => void }) {
  const services = useRead<ServicesList>("services.list");
  const sites = useRead<SitesList>("sites.list");
  const { run, open: visit, confirm } = useChanges();
  const [tab, setTab] = useState("overview");
  const [open, setOpen] = useState<Open | null>(null);
  // The instance's own settings file (ADR 0089).
  const [editing, setEditing] = useState(false);
  // A newer patch, or the version before the last update (ADR 0090).
  const updates = useRead<ServiceUpdates>("services.updates");
  const update = updates.data?.instances.find((u) => u.name === name);
  // Bumped after a database is deleted, so the list is read again.
  const [dropped, setDropped] = useState(0);
  const i = services.data?.instances.find((x) => x.name === name);

  const back = <Button variant="quiet" aria-label="Back to Services" icon={<ArrowLeft16Regular />} onClick={() => go("services")} />;
  if (services.data && !i) {
    return (
      <Page title={name} leading={back}>
        <p className="m-0 text-[13px] text-text-2">Kiln has no service called {name} any more.</p>
      </Page>
    );
  }
  if (!i) {
    return (
      <Page title={name} leading={back}>
        <ReadState read={services} what={name} />
      </Page>
    );
  }

  const state = serviceState(i);
  const running = state === "running";
  const hasDatabases = i.databases && i.kind !== "mongodb";
  const port = mainPort(i);
  const tabs = [
    { id: "overview", label: "Overview" },
    ...(hasDatabases
      ? [
          { id: "databases", label: "Databases" },
          { id: "snapshots", label: "Snapshots" },
        ]
      : []),
    { id: "logs", label: "Logs" },
    ...(i.env.length ? [{ id: "env", label: ".env" }] : []),
    { id: "tools", label: "Tools" },
  ];

  return (
    <Page
      title={i.name}
      leading={back}
      after={
        <>
          <span className="figures text-[13px] text-text-3">{i.version}</span>
          {port && <Tag>{`:${port}`}</Tag>}
          <Status state={state} label={state === "attention" ? downLabel(i) : undefined} />
        </>
      }
      actions={
        <>
          {i.web && (
            <Button icon={<Open16Regular />} onClick={() => visit(i.web!)}>
              Open {i.web}
            </Button>
          )}
          {/* A server Kiln doesn't run is never started or stopped by it (ADR 0091). */}
          {!i.external && (
            <Button
              icon={running ? <Stop16Filled /> : <Play16Filled />}
              onClick={() => run(["service", running ? "stop" : "start", i.name], `${running ? "Stopped" : "Started"} ${i.name}.`)}
            >
              {running ? "Stop" : "Start"}
            </Button>
          )}
        </>
      }
    >
      {update?.newer && (
        <Notice
          tone="attention"
          title={`${update.newer} is out`}
          actions={
            <Button variant="ink" onClick={() => confirm(`Update ${i.name}?`, ["service", "update", i.name], `${i.name} runs ${update.newer} now.`)}>
              Update…
            </Button>
          }
        >
          {i.name} runs {i.version}. Its data stays, and this version is kept to go back to.
        </Notice>
      )}
      {editing && <ConfigEditor target={`service:${i.name}`} onClose={() => setEditing(false)} />}
      <Tabs tabs={tabs} current={tabs.some((t) => t.id === tab) ? tab : "overview"} onSelect={setTab}>
        {tab === "databases" && hasDatabases ? (
          <ServiceDatabasesTab key={dropped} instance={i} running={running} go={go} onDrop={(db) => setOpen({ drop: db })} onDump={(db) => setOpen({ dumpOne: db })} />
        ) : tab === "snapshots" && hasDatabases ? (
          <ServiceSnapshots instance={i} running={running} />
        ) : tab === "logs" ? (
          <ServiceLog name={i.name} />
        ) : tab === "env" ? (
          <ServiceEnv instance={i} />
        ) : tab === "tools" ? (
          <ServiceTools instance={i} hosts={(sites.data?.sites ?? []).map((s) => s.host)} pgadmin={services.data?.instances.find((x) => x.kind === "pgadmin")} previous={update?.newer ? null : update?.previous} onEdit={() => setEditing(true)} onOpen={setOpen} />
        ) : (
          <ServiceOverview instance={i} go={go} />
        )}
      </Tabs>

      {open === "ports" && <PortsDialog instance={i} onClose={() => setOpen(null)} />}
      {open === "wire" && <WireDialog instance={i} sites={sites.data} onClose={() => setOpen(null)} />}
      {open === "dump" && <DumpDialog instance={i} onClose={() => setOpen(null)} />}
      {open === "restore" && <RestoreDialog instance={i} onClose={() => setOpen(null)} />}
      {open === "remove" && <RemoveDialog instance={i} onClose={() => setOpen(null)} />}
      {open === "pgadmin" && (
        <JobDialog
          title="Add pgAdmin?"
          action="Add pgAdmin"
          ready
          onClose={() => setOpen(null)}
          work={() => run(["service", "add", "pgadmin"], "pgAdmin is running at pgadmin.test.")}
        >
          <p className="mt-0">
            pgAdmin 4 comes in the same PostgreSQL download Kiln already checks, so a PC with PostgreSQL 18 has it downloaded. It unpacks to about 340 MB, without its desktop shell.
          </p>
          <p className="mb-0">
            It runs on this PC only (127.0.0.1) and is served at pgadmin.test, with Kiln's PostgreSQL instances listed. Its settings stay in Kiln's folder, apart from any pgAdmin you have, and it doesn't check for updates.
          </p>
        </JobDialog>
      )}
      {typeof open === "object" && open && "dumpOne" in open && <DumpDialog instance={i} database={open.dumpOne} onClose={() => setOpen(null)} />}
      {typeof open === "object" && open && "drop" in open && <DropDialog instance={i} database={open.drop} onDump={() => setOpen({ dumpOne: open.drop })} onClose={() => { setOpen(null); setDropped((n) => n + 1); }} />}
    </Page>
  );
}

/** How to sign in to a service's console, for one whose keys are its login (RustFS's S3 keys). */
export function signIn(env: [string, string][]): [string, string][] {
  const value = (key: string) => env.find(([k]) => k === key)?.[1];
  const user = value("AWS_ACCESS_KEY_ID");
  const secret = value("AWS_SECRET_ACCESS_KEY");
  return user && secret ? [["Console sign-in", `${user} / ${secret}`]] : [];
}

/** Facts that are words, not something to copy. */
const plain = new Set(["Kind", "Starts"]);

function ServiceOverview({ instance: i, go }: { instance: Instance; go: (page: string) => void }) {
  const facts: [string, string][] = [
    ["Kind", i.kind],
    ...Object.entries(i.ports).map(([role, port]): [string, string] => [`Port (${role})`, `127.0.0.1:${port}`]),
    ...(i.project ? [["Runs in", i.project] as [string, string]] : []),
    ["Starts", i.external ? "in its own app: Kiln doesn't run it" : i.enabled ? "with Kiln's services" : "only when started"],
    // RustFS's console asks for its keys, which were only .env values (P4G-09).
    ...signIn(i.env),
  ];
  return (
    <>
      <Section title="About it">
        {facts.map(([label, value]) => (
          <Row key={label} columns="180px minmax(0,1fr)">
            <span className="text-[13px] text-text-2">{label}</span>
            <span className={`truncate ${plain.has(label) ? "text-[13px]" : "font-mono text-xs"}`} title={value}>
              {value}
            </span>
          </Row>
        ))}
      </Section>
      <Section title="Sites that use it">
        {i.used_by.length === 0 && <li className="border-b border-line px-1 py-4 text-[13px] text-text-2">{i.project ? "It runs for its project." : "No site's .env points at it yet. Tools has \"Wire a site to it\"."}</li>}
        {i.used_by.map((host) => (
          <Row key={host} columns="minmax(0,1fr)">
            <RowName>
              <button type="button" className="hover:underline" onClick={() => go(`site:${host}`)}>
                {host}
              </button>
            </RowName>
          </Row>
        ))}
      </Section>
    </>
  );
}

function ServiceDatabasesTab({
  instance: i,
  running,
  go,
  onDrop,
  onDump,
}: {
  instance: Instance;
  running: boolean;
  go: (page: string) => void;
  onDrop: (db: string) => void;
  onDump: (db: string) => void;
}) {
  const list = useRead<ServiceDatabases>(running ? "services.databases" : null, { name: i.name });
  const { ask, run } = useChanges();
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const valid = name ? databaseName(name) : null;
  if (!running) return <p className="m-0 px-1 text-[13px] text-text-2">Start {i.name} to see its databases.</p>;
  const total = (list.data?.databases ?? []).reduce((n, d) => n + d.bytes, 0);
  return (
    <>
      <form
        className="mb-5"
        onSubmit={async (e) => {
          e.preventDefault();
          if (!valid) return;
          setBusy(true);
          if (await run(["db", "create", i.name, valid], `Created the database ${valid}.`)) setName("");
          setBusy(false);
          list.reload();
        }}
      >
        <TextField
          label="New database"
          className="w-[360px]"
          placeholder="shop"
          value={name}
          onChange={(e) => setName(e.target.value)}
          error={name && !valid ? "Letters, digits, _ $ and -." : undefined}
          addon={
            <Button type="submit" variant="ink" disabled={!valid || busy}>
              {busy ? "Creating…" : "Create"}
            </Button>
          }
        />
      </form>
      {list.data?.left?.map(({ database: db, attempts }) => {
        const [good, ...later] = attempts.map((a) => a.before);
        const taken = (file: string) => stampTime(file.slice((db ?? "").length + 2)) ?? file;
        const maybe = later.filter((file) => file !== null).at(-1);
        return (
          <Notice
            key={db ?? ""}
            tone="attention"
            title={`${db ?? `Databases on ${i.name}`} may be only partly there`}
            actions={
              <>
                <Button onClick={() => run(["db", "accept", i.name, ...(db ? [db] : [])], `${db ?? i.name} is taken for whole.`)}>It's right as it is</Button>
                {db && good && (
                  <Button
                    variant="ink"
                    onClick={() =>
                      ask(
                        `Put ${db} back?`,
                        `Everything in ${db} on ${i.name} is replaced by the snapshot from ${taken(good)}. What was changed since then is lost from it. Kiln keeps a snapshot of it as it is now first.`,
                        "Put it back",
                        ["db", "rollback", i.name, good],
                        `${db} is back as of ${taken(good)}.`,
                      )
                    }
                  >
                    Put it back…
                  </Button>
                )}
              </>
            }
          >
            Loading it was cut off. {good ? `Kiln has a snapshot from ${taken(good)}, just before that.` : db ? "Delete it, then load it again." : "Load it again."}
            {maybe && ` A later one, from ${taken(maybe)}, is under Snapshots. It may lack a part too.`}
          </Notice>
        );
      })}
      <Section
        title="Databases"
        meta={list.data ? `${list.data.databases.length} · ${size(total)}` : undefined}
        action={
          list.data &&
          list.data.databases.length > 0 && (
            <Button size="sm" variant="quiet" onClick={() => go(`migrate:from:${i.name}`)}>
              {i.external ? "Copy into Kiln…" : "Copy into another server…"}
            </Button>
          )
        }
      >
        <ReadState as="li" read={list} what={`${i.name}'s databases`} />
        {list.data && list.data.databases.length === 0 && <li className="border-b border-line px-1 py-4 text-[13px] text-text-2">None yet besides the server's own.</li>}
        {list.data?.databases.map((d) => (
          <Row
            key={d.name}
            columns="minmax(160px,1fr) 100px minmax(160px,1.4fr) 80px"
            actions={
              <>
                <Button variant="quiet" aria-label={`Dump ${d.name}`} title="Dump it to a .sql file" icon={<ArrowDownload16Regular />} onClick={() => onDump(d.name)} />
                <Button variant="quiet" aria-label={`Delete ${d.name}`} title="Delete it" icon={<Delete16Regular />} onClick={() => onDrop(d.name)} />
              </>
            }
          >
            <RowName>{d.name}</RowName>
            <Detail mono>{size(d.bytes)}</Detail>
            <span className="flex min-w-0 flex-wrap gap-x-2 text-[12.5px] text-text-2">
              {d.used_by.length === 0
                ? "no site"
                : d.used_by.map((host) => (
                    <button key={host} type="button" className="hover:underline" onClick={() => go(`site:${host}`)}>
                      {host}
                    </button>
                  ))}
            </span>
          </Row>
        ))}
      </Section>
    </>
  );
}

/** What a snapshot is, in words (ADR 0086): yours, kept, or Kiln's and why. */
export function snapshotKind(s: { kind?: string; reason?: string | null }): string {
  if (s.kind === "kept") return "Kept";
  if (s.kind !== "auto") return "Yours";
  const why: Record<string, string> = {
    "before-switch": "Before a branch switch",
    "before-migrate": "Before migrations",
    "before-drop": "Before a drop",
    "before-rollback": "Before a rollback",
    "before-restore": "Before a restore",
    "before-update": "Before an update",
    daily: "Daily",
  };
  return why[s.reason ?? ""] ?? "Kiln's";
}

/** A service's snapshots (ADR 0079): taken from a database's row, rolled back after asking. */
function ServiceSnapshots({ instance: i, running }: { instance: Instance; running: boolean }) {
  const list = useRead<ServiceSnapshotsList>("services.snapshots", { name: i.name });
  const databases = useRead<ServiceDatabases>(running ? "services.databases" : null, { name: i.name });
  const { ask, run } = useChanges();
  const [chosen, setChosen] = useState("");
  const [busy, setBusy] = useState(false);
  const all = list.data?.snapshots ?? [];
  const names = (databases.data?.databases ?? []).map((d) => d.name);
  const db = chosen || names[0] || "";
  return (
    <>
      {running ? (
        <div className="mb-5 flex items-end gap-3">
          <Select label="Database" className="w-[240px]" value={db} onChange={(e) => setChosen(e.target.value)} options={names.map((n) => ({ value: n, label: n }))} />
          <Button
            variant="ink"
            icon={<Camera16Regular />}
            disabled={!db || busy}
            onClick={async () => {
              setBusy(true);
              await run(["db", "snapshot", i.name, db], `Kept a snapshot of ${db}.`);
              setBusy(false);
              list.reload();
            }}
          >
            {busy ? "Taking it…" : "Take a snapshot"}
          </Button>
        </div>
      ) : (
        <p className="mb-5 mt-0 px-1 text-[13px] text-text-2">Start {i.name} to take a snapshot; rolling back needs it running too.</p>
      )}
    <Section title="Snapshots" meta={list.data ? `${all.length} · kept by Kiln` : undefined}>
      <ReadState as="li" read={list} what="its snapshots" />
      {list.data && all.length === 0 && <li className="border-b border-line px-1 py-4 text-[13px] text-text-2">None yet: a snapshot keeps a database as it is, to roll back to after a migration or a test that went wrong.</li>}
      {all.map((s) => {
        const when = stampTime(s.file.slice(s.database.length + 2)) ?? s.file;
        return (
          <Row
            key={s.file}
            columns="minmax(90px,1fr) minmax(136px,1fr) minmax(76px,130px) minmax(48px,90px) 142px"
            actions={
              <>
              {s.kind === "auto" && (
                <Button size="sm" variant="quiet" title="Kiln won't delete it" onClick={() => run(["db", "keep", i.name, s.file], "Kept: Kiln won't delete it.")}>
                  Keep
                </Button>
              )}
              <Button
                size="sm"
                disabled={!running}
                onClick={() =>
                  ask(
                    `Roll ${s.database} back?`,
                    `Everything in ${s.database} on ${i.name} is replaced by this snapshot from ${when}. Kiln keeps a snapshot of it as it is now first, so this can be rolled back too.`,
                    "Roll back",
                    ["db", "rollback", i.name, s.file],
                    `${s.database} is back as of ${when}.`,
                  )
                }
              >
                Roll back
              </Button>
              </>
            }
          >
            <RowName>{s.database}</RowName>
            <Detail mono>{when}</Detail>
            <Detail>{snapshotKind(s)}</Detail>
            <Detail mono>{size(s.bytes)}</Detail>
          </Row>
        );
      })}
    </Section>
    </>
  );
}

/** The service's log, followed; a service with several files (MySQL's error and general log) can switch. */
function ServiceLog({ name }: { name: string }) {
  const sources = useRead<LogSources>("logs.sources");
  const mine = (sources.data?.sources ?? []).filter((s) => s.id === `service:${name}` || s.id.startsWith(`service:${name}/`));
  const [chosen, setChosen] = useState<string | null>(null);
  const log = mine.find((s) => s.id === chosen) ?? mine[0];
  if (!sources.data) return <ReadState read={sources} what="its logs" />;
  if (!log) return <p className="m-0 px-1 text-[13px] text-text-2">{name} has no log Kiln knows of.</p>;
  return (
    <div>
      {mine.length > 1 && (
        <div className="mb-3 max-w-[320px]">
          <Select label="File" value={log.id} onChange={(e) => setChosen(e.target.value)} options={mine.map((s) => ({ value: s.id, label: s.label }))} />
        </div>
      )}
      <LogPanel key={log.id} source={log.id} label={log.label} older={log.older} />
    </div>
  );
}

function ServiceEnv({ instance: i }: { instance: Instance }) {
  return (
    <Section title="What a site's .env gets" meta={`kiln env use ${i.name}`}>
      {i.env.map(([key, value]) => (
        <Row key={key} columns="minmax(160px,220px) minmax(0,1fr)">
          <span className="font-mono text-xs font-medium">{key}</span>
          <span className="truncate font-mono text-xs text-text-2" title={value}>
            {value}
          </span>
        </Row>
      ))}
      {i.databases && <li className="border-b border-line px-1 py-3 text-xs text-text-3">DB_DATABASE is the site's own: Kiln names it after the project and makes it if it's missing.</li>}
    </Section>
  );
}

function ServiceTools({
  instance: i,
  hosts,
  pgadmin,
  previous,
  onEdit,
  onOpen,
}: {
  instance: Instance;
  hosts: string[];
  pgadmin?: Instance;
  /** The version before its last update, to go back to. */
  previous?: string | null;
  onEdit: () => void;
  onOpen: (o: Open) => void;
}) {
  const { run, open: visit, confirm } = useChanges();
  // A program of the user's own (ADR 0115), also when its file can't be read.
  const catalog = useRead<ServicesCatalog>("services.catalog").data;
  const own = !i.external && (catalog?.kinds.some((k) => k.kind === i.kind && k.defined) || catalog?.wrong?.some((k) => k.kind === i.kind));
  const [define, setDefine] = useState(false);
  const tool = (name: string) => hosts.find((h) => h.startsWith(`${name}.`));
  const browsers = i.databases && i.kind !== "mongodb" ? (i.kind === "postgres" ? [["adminer", "Adminer"]] : [["pma", "phpMyAdmin"], ["adminer", "Adminer"]]) : [];
  const item = (title: string, detail: string, action: string, onClick: () => void, danger = false) => (
    <Row key={title} columns="minmax(0,1fr) auto">
      <RowName sub={detail}>{title}</RowName>
      <Button variant={danger ? "quiet" : undefined} onClick={onClick}>
        {action}
      </Button>
    </Row>
  );
  return (
    <>
    <Section title="Tools">
      {!i.project && item("Wire a site to it", "Points a site's .env at it; shows the old and new values first.", "Choose a site…", () => onOpen("wire"))}
      {!i.external && Object.keys(i.ports).length > 0 && item("Change a port", "Moves it to another port. Sites wired to it keep the old one until you wire them again.", "Change…", () => onOpen("ports"))}
      {own && item("Change how it runs", "Its program, arguments, ports and .env keys, as you wrote them.", "Change…", () => setDefine(true))}

      {["mysql", "mariadb", "postgres"].includes(i.kind) && !i.external && item("Edit its settings", "Its own configuration file, checked before it's saved.", "Edit…", onEdit)}
      {i.databases && i.kind !== "mongodb" && item("Dump", "Every database, or one, to a .sql file with its own tool.", "Dump…", () => onOpen("dump"))}
      {i.databases && i.kind !== "mongodb" && item("Restore", "Loads a .sql file into it.", "Restore…", () => onOpen("restore"))}
      {browsers.map(([site, label]) => {
        const host = tool(site);
        return item(
          `Browse in ${label}`,
          host ? `Served at ${host}, already connected.` : `Not added yet: Kiln downloads it and serves it at ${site}.test.`,
          host ? `Open ${label}` : `Add ${label}`,
          () => (host ? visit(host) : run(["tool", "add", site === "pma" ? "phpmyadmin" : "adminer"], `${label} is set up at ${site}.test.`)),
        );
      })}
      {i.kind === "postgres" &&
        item(
          "Browse in pgAdmin",
          pgadmin
            ? `Served at ${pgadmin.web ?? "pgadmin.test"}, with Kiln's PostgreSQL instances listed.`
            : "Not added: pgAdmin 4 from the same PostgreSQL download, about 340 MB unpacked. Only if you want it.",
          pgadmin ? "Open pgAdmin" : "Add pgAdmin…",
          () => (pgadmin ? visit(pgadmin.web ?? "pgadmin.test") : onOpen("pgadmin")),
        )}
      {previous && item("Undo the last update", `Puts it back on ${previous}.`, `Back to ${previous}…`, () => confirm(`Put ${i.name} back on ${previous}?`, ["service", "rollback", i.name], `${i.name} runs ${previous} again.`))}
      {!i.external && item("Restart", "Stops it and starts it again.", "Restart", () => run(["service", "restart", i.name], `Restarted ${i.name}.`))}
      {i.external
        ? item("Detach", "Kiln forgets how to reach it. The server and its data stay as they are.", "Detach", () => run(["service", "detach", i.name], `Kiln forgot ${i.name}; the server is as it was.`), true)
        : item("Remove", "Removes it from Kiln; you choose whether its data stays.", "Remove…", () => onOpen("remove"), true)}
    </Section>
    {define && <DefineDialog of={i.kind} onClose={() => setDefine(false)} />}
    </>
  );
}

/** Deleting a database: named, sized, typed back, and a dump offered first (ADR 0068 §2). */
function DropDialog({ instance, database, onDump, onClose }: { instance: Instance; database: string; onDump: () => void; onClose: () => void }) {
  const { run } = useChanges();
  const [typed, setTyped] = useState("");
  const [busy, setBusy] = useState(false);
  return (
    <Dialog
      open
      onClose={() => !busy && onClose()}
      title={`Delete ${database}?`}
      footer={
        <>
          <Button onClick={onDump} disabled={busy}>
            Dump it first…
          </Button>
          <Button onClick={onClose} disabled={busy}>
            Cancel
          </Button>
          <Button
            variant="ink"
            disabled={typed !== database || busy}
            onClick={async () => {
              setBusy(true);
              const ok = await run(["db", "drop", instance.name, database], `Deleted the database ${database}.`);
              setBusy(false);
              if (ok) onClose();
            }}
          >
            {busy ? "Deleting…" : "Delete"}
          </Button>
        </>
      }
    >
      <p className="mt-0">
        This deletes {database} on {instance.name} and everything in it. It can't be undone; a dump keeps a copy.
      </p>
      <TextField label={`Type ${database} to confirm`} value={typed} onChange={(e) => setTyped(e.target.value)} />
    </Dialog>
  );
}

