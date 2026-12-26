import { ArrowClockwise16Regular, ArrowLeft16Regular } from "@fluentui/react-icons";
import { useEffect, useState, type ReactNode } from "react";
import { Button } from "../components/Button";
import { Checkbox } from "../components/Checkbox";
import { Chips } from "../components/Chips";
import { Dialog } from "../components/Dialog";
import { Meter } from "../components/Meter";
import { Notice } from "../components/Notice";
import { Page } from "../components/Page";
import { Detail, Row, RowName, Section } from "../components/Rows";
import { Select } from "../components/Select";
import { Status, type StatusState } from "../components/Status";
import { TextField } from "../components/TextField";
import { call, followJob, message, runJob, type CopyItem, type CopyPlan, type Instance, type JobEvent, type JobFinished, type JobRecord, type MigrateScan, type ServiceDatabases, type ServicesList, type Site, type SitesList } from "./api";
import { useChanges } from "./Change";
import { mainPort } from "./Home";
import { fewNames, useOnce, useRead } from "./hooks";
import { ReadState } from "./ReadState";
import { size } from "./ServicePage";
import { AddDialog, AttachDialog, databaseName, isCopy, WireDialog } from "./ServicesPage";

// Moving databases in (ADR 0099), on `kiln migrate` (ADR 0097): find a server, choose its
// databases, see what will happen, watch it, then point the sites at the copies. The copy is one
// job kilnd keeps: leaving this page, or closing the window, doesn't stop it, and coming back
// finds it by asking kilnd.

const kindNames: Record<string, string> = { mysql: "MySQL", mariadb: "MariaDB", postgres: "PostgreSQL", redis: "Redis", mongodb: "MongoDB" };
const databaseKinds = Object.keys(kindNames);
const kindName = (kind: string | null) => (kind && kindNames[kind]) || "A database server";

/** `kiln migrate databases`' arguments. After `--`, a database can have any name. */
export function copyArgs(from: string, to: string, databases: { database: string; to: string }[]): string[] {
  return [
    "migrate",
    "databases",
    from,
    to,
    ...databases.filter((d) => d.to !== d.database).flatMap((d) => ["--as", `${d.database}=${d.to}`]),
    "--",
    ...databases.map((d) => d.database),
  ];
}

/** Whether databases of one kind can go into a server of another (ADR 0097 §2). */
export const fits = (from: string, to: string) => (from === "mysql" || from === "mariadb" ? to === "mysql" || to === "mariadb" : from === to);
/** The services a database of that kind can go into, when there is none. */
const homes = (kind: string) => (kind === "mysql" || kind === "mariadb" ? "MySQL or MariaDB" : kindName(kind));

/** Under which name a copy goes, where it isn't its own. */
const elsewhere = (d: { database: string; to: string }) => (d.to === d.database ? undefined : /^\d+$/.test(d.to) ? `into database ${d.to}` : `as ${d.to}`);

/** A database's name as people read it: Redis only has numbers (ADR 0113). */
export const called = (name: string) => (/^\d+$/.test(name) ? `database ${name}` : name);
const count = (n: number, what: string) => `${n.toLocaleString("en")} ${what}${n === 1 ? "" : "s"}`;

/** How much a database has, in what its kind of server keeps. */
const holds = (d: { tables?: number; keys?: number; collections?: number }) =>
  d.keys !== undefined ? count(d.keys, "key") : d.collections !== undefined ? count(d.collections, "collection") : count(d.tables ?? 0, "table");

/** The first of Redis's sixteen databases that isn't taken, or none. */
export const freeNumber = (taken: string[]) => Array.from({ length: 16 }, (_, n) => String(n)).find((n) => !taken.includes(n)) ?? "";
/** MongoDB's own databases, which nothing is copied into. */
const ownNames = new Set(["admin", "config", "local"]);
const isNumber = (name: string) => /^(\d|1[0-5])$/.test(name);

/** Kiln's own servers whose databases could go into another of its own, such as MySQL 8.4's into 9.7's. */
export const ownSources = (all: Instance[]) => {
  const own = all.filter((i) => !i.external && !i.project && databaseKinds.includes(i.kind));
  return own.filter((i) => own.some((o) => o.name !== i.name && fits(i.kind, o.kind)));
};

/** A name nothing there has: shop_2, shop_3… Servers here don't tell `Shop` from `shop`. */
export function freeName(name: string, taken: string[]): string {
  const has = new Set(taken.map((t) => t.toLowerCase()));
  const base =
    databaseName(name) === name
      ? name.slice(0, 60)
      : name
          .replace(/[^A-Za-z0-9_]+/g, "_")
          .replace(/^_+|_+$/g, "")
          .slice(0, 60) || "copy";
  if (!has.has(base.toLowerCase())) return base;
  let n = 2;
  while (has.has(`${base}_${n}`.toLowerCase())) n += 1;
  return `${base}_${n}`;
}

export interface CopyState {
  items: CopyItem[];
  /** How far the step it is on has got, 0 to 1. */
  step: number;
}
export const noCopy: CopyState = { items: [], step: 0 };

/** What a line of the job says about the copy. A line seen twice changes nothing for good. */
export function copyStep(state: CopyState, e: JobEvent): CopyState {
  if (e.type === "progress") return { ...state, step: e.total ? Math.min(1, (e.done ?? 0) / e.total) : 0 };
  if (e.type !== "item" || !e.item) return state;
  const item = e.item as CopyItem;
  const known = state.items.some((i) => i.database === item.database);
  return { step: 0, items: known ? state.items.map((i) => (i.database === item.database ? { ...i, ...item } : i)) : [...state.items, item] };
}

const begun: Partial<Record<CopyItem["state"], number>> = { waiting: 0, reading: 0, loading: 1 / 3, checking: 2 / 3 };

/** How much of the whole copy is done, 0 to 1: a big database counts for more. */
export function copyShare({ items, step }: CopyState): number {
  const weight = (i: CopyItem) => (i.state === "skipped" ? 0 : Math.max(i.bytes ?? 0, 1_048_576));
  const all = items.reduce((n, i) => n + weight(i), 0);
  if (!all) return 0;
  const done = items.reduce((n, i) => n + weight(i) * (begun[i.state] === undefined ? 1 : begun[i.state]! + (i.state === "waiting" ? 0 : step / 3)), 0);
  return done / all;
}

const looks: Record<CopyItem["state"], [StatusState, string]> = {
  waiting: ["stopped", "Waiting"],
  reading: ["busy", "Reading…"],
  loading: ["busy", "Loading…"],
  checking: ["busy", "Checking…"],
  verified: ["running", "Copied and verified"],
  copied: ["attention", "Copied, not verified"],
  failed: ["failed", "Not copied"],
  skipped: ["failed", "Not copied"],
};

const sentence = (words: string) => (words.startsWith("database ") ? `D${words.slice(1)}` : words);

/** The result in one line. Only what was compared and is the same counts as verified. */
export function copyVerdict(items: CopyItem[]): string {
  const count = (...states: CopyItem["state"][]) => items.filter((i) => states.includes(i.state)).length;
  const verified = count("verified");
  const different = count("copied");
  const not = count("failed", "skipped");
  if (verified === items.length && verified > 0) return verified === 1 ? `${sentence(called(items[0].database))} is copied and verified` : `All ${verified} databases are copied and verified`;
  return [verified && `${verified} copied and verified`, different && `${different} copied, not verified`, not && `${not} not copied`].filter(Boolean).join(" · ") || "Nothing was copied";
}

/** What stopping now leaves, before the user does it. */
export function stopWords(items: CopyItem[], from: string): string {
  const at = items.find((i) => begun[i.state] !== undefined && i.state !== "waiting");
  return [
    items.some((i) => begun[i.state] === undefined && i.state !== "skipped") && "What is copied stays.",
    at && (at.state === "checking" ? `${sentence(called(at.to))} is loaded and stays, but won't have been compared with the original.` : `What this copy has put into ${called(at.to)} is taken away again.`),
    items.some((i) => i.state === "waiting") && "The databases that wait aren't begun.",
    `${from} is as it was.`,
  ]
    .filter(Boolean)
    .join(" ");
}

/** Copies whose result the user is done with, by when they started. For as long as the app runs. */
const put = new Set<string>();

type Step = { at: "find" } | { at: "choose"; from: string } | { at: "preview"; from: string; to: string; args: string[] } | { at: "copy"; job: number };

/** `from`: a server of Kiln's own to copy from, chosen on its page. */
export function MigratePage({ go, from }: { go: (page: string) => void; from?: string }) {
  const [chosen, setStep] = useState<Step | null>(null);
  // What was ticked and typed, kept while the user looks at the preview and comes back.
  const choice = useState<Choice>({ to: null, ticked: {}, names: {} });
  const clear = () => choice[1]({ to: null, ticked: {}, names: {} });

  // A copy still running comes first, and one that ended while the user was elsewhere, unless they came
  // for another server's databases. When kilnd can't say, the page doesn't begin as if there were none.
  const first = useOnce<Step>(from ?? "", async () => {
    const job = (await call<JobRecord[]>("jobs.list")).find((j) => isCopy(j) && (j.running || (!from && !put.has(j.started))));
    return job ? { at: "copy", job: job.job } : from ? { at: "choose", from } : { at: "find" };
  });
  const step = chosen ?? first.data;

  const title = from ? "Copy databases" : "Move databases in";
  const frame = (back: { label: string; onClick: () => void }, body: ReactNode, actions?: ReactNode) => (
    <Page title={title} leading={<Button variant="quiet" aria-label={back.label} icon={<ArrowLeft16Regular />} onClick={back.onClick} />} actions={actions}>
      {body}
    </Page>
  );
  const leave = { label: "Back to Services", onClick: () => go("services") };

  if (!step) return frame(leave, <ReadState read={first} what="whether a copy is running" />);
  if (step.at === "find") {
    return (
      <Find
        frame={(body, actions) => frame(leave, body, actions)}
        onChoose={(from) => {
          clear();
          setStep({ at: "choose", from });
        }}
      />
    );
  }
  if (step.at === "choose") {
    return frame(
      step.from === from ? { label: `Back to ${from}`, onClick: () => go(`service:${from}`) } : { label: "Back to the servers", onClick: () => setStep({ at: "find" }) },
      <Choose from={step.from} choice={choice[0]} setChoice={choice[1]} go={go} onPreview={(to, args) => setStep({ at: "preview", from: step.from, to, args })} />,
    );
  }
  if (step.at === "preview") {
    const back = () => setStep({ at: "choose", from: step.from });
    return frame({ label: "Back to the databases", onClick: back }, <Preview {...step} onBack={back} onCopy={(job) => setStep({ at: "copy", job })} />);
  }
  return frame(
    leave,
    <Copy
      key={step.job}
      job={step.job}
      onMore={() => {
        clear();
        setStep({ at: "find" });
      }}
      go={go}
    />,
  );
}

export const lead = "m-0 mb-6 max-w-[68ch] text-[13px] text-text-2";
export const empty = "border-b border-line px-1 py-4 text-[13px] text-text-2";
const serverCols = "minmax(180px,1.8fr) minmax(130px,1fr) minmax(172px,auto)";

/** The first step: the servers other tools have here, each connected with its login. */
function Find({ frame, onChoose }: { frame: (body: ReactNode, actions: ReactNode) => ReactNode; onChoose: (from: string) => void }) {
  const scan = useRead<MigrateScan>("migrate.scan");
  const services = useRead<ServicesList>("services.list");
  const [connect, setConnect] = useState<{ kind: string; port: number } | "by hand" | null>(null);
  const servers = scan.data?.servers ?? [];
  const own = ownSources(services.data?.instances ?? []);
  // Connected before, and not answering now.
  const away = (services.data?.instances ?? []).filter((i) => i.external && !i.running && !servers.some((s) => s.attached === i.name));
  const stopped = [
    ...(scan.data?.dbngin ?? []).filter((s) => s.kind && !s.running).map((s) => ({ key: `dbngin-${s.name}-${s.port}`, name: s.name, what: `${kindName(s.kind)} ${s.version}, port ${s.port}`, start: "Start it in DBngin" })),
    ...(scan.data?.stopped ?? []).map((s) => ({ key: `service-${s.name}`, name: s.name, what: `${s.kind}, a Windows service`, start: "Start it in Windows' Services" })),
    ...(scan.data?.containers ?? [])
      .filter((c) => !c.running || c.port === null)
      .map((c) => ({ key: `container-${c.in}-${c.name}`, name: c.name, what: `${kindName(c.kind)}, a ${c.in} container`, start: c.running ? "Publish its port on this PC" : c.paused ? `Unpause it in ${c.in}` : `Start it in ${c.in}` })),
    ...away.map((i) => ({ key: `away-${i.name}`, name: i.name, what: `${kindName(i.kind)}, port ${mainPort(i)}`, start: "Start it in its own app" })),
  ];
  const actions = (
    <>
      <Button variant="quiet" onClick={() => setConnect("by hand")}>
        Add one by hand…
      </Button>
      <Button icon={<ArrowClockwise16Regular />} disabled={scan.loading} onClick={scan.reload}>
        {scan.loading ? "Scanning…" : "Scan again"}
      </Button>
    </>
  );
  return (
    <>
      {frame(
        <>
          <p className={lead}>Kiln copies databases from another tool's server into one of its own, and compares every copy with what it read. It only reads from the other server, so you can go back at any time.</p>
          <Section title="Running on this PC">
            <ReadState as="li" read={scan} what="the database servers on this PC" busy="Looking for database servers…" />
            {scan.data && servers.length === 0 && <li className={empty}>None but Kiln's own. Start the server in DBngin, Herd, XAMPP or Docker, then scan again.</li>}
            {servers.map((s) => (
              <Row key={s.port} columns={serverCols}>
                <RowName sub={s.program}>
                  {kindName(s.kind)} {s.version && <span className="figures text-[12.5px] font-normal text-text-2">{s.version}</span>}
                </RowName>
                <Detail>
                  <span className="font-mono text-xs">:{s.port}</span>
                  {s.attached && ` connected as ${s.attached}`}
                </Detail>
                <span className="flex justify-end">
                  {s.attached ? (
                    <Button size="sm" variant="ink" aria-label={`Choose databases from ${s.attached}`} onClick={() => onChoose(s.attached!)}>
                      Choose databases
                    </Button>
                  ) : (
                    <Button size="sm" aria-label={`Connect to ${kindName(s.kind)} on port ${s.port}`} onClick={() => setConnect({ kind: s.kind ?? "mysql", port: s.port })}>
                      Connect…
                    </Button>
                  )}
                </span>
              </Row>
            ))}
          </Section>
          {own.length > 0 && (
            <Section title="Kiln's own" meta="into another of its own, such as a newer version">
              {own.map((i) => (
                <Row key={i.name} columns={serverCols}>
                  <RowName>{i.name}</RowName>
                  <Detail>
                    <span className="font-mono text-xs">:{mainPort(i)}</span>
                    {!i.running && " stopped"}
                  </Detail>
                  <span className="flex justify-end">
                    <Button size="sm" aria-label={`Choose databases from ${i.name}`} onClick={() => onChoose(i.name)}>
                      Choose databases
                    </Button>
                  </span>
                </Row>
              ))}
            </Section>
          )}
          {services.error && <ReadState read={services} what="the servers you connected before" />}
          {stopped.length > 0 && (
            <Section title="Not reachable now">
              {stopped.map((s) => (
                <Row key={s.key} columns={serverCols}>
                  <RowName>{s.name}</RowName>
                  <Detail>{s.what}</Detail>
                  <span className="text-right text-[12.5px] text-text-3">{s.start}</span>
                </Row>
              ))}
            </Section>
          )}
          {scan.data?.dbngin_error && <p className="m-0 max-w-[68ch] text-[13px] text-text-2">DBngin is installed, but {scan.data.dbngin_error}. Its running servers are listed all the same.</p>}
          {scan.data && <p className="m-0 max-w-[68ch] text-xs text-text-3">Kiln can only see Herd's servers while they run.</p>}
        </>,
        actions,
      )}
      {connect && <AttachDialog found={connect === "by hand" ? undefined : connect} onAttached={onChoose} onClose={() => setConnect(null)} />}
    </>
  );
}

interface Choice {
  to: string | null;
  ticked: Record<string, boolean>;
  names: Record<string, string>;
}

/** The second step: which databases, where to, and under which name where one is taken. */
function Choose({ from, choice, setChoice, onPreview, go }: { from: string; choice: Choice; setChoice: (c: Choice) => void; onPreview: (to: string, args: string[]) => void; go: (page: string) => void }) {
  const services = useRead<ServicesList>("services.list");
  const sites = useRead<SitesList>("sites.list");
  const { run } = useChanges();
  const [way, setWay] = useState<"copy" | "stay">("copy");
  const [open, setOpen] = useState<"add" | "wire" | null>(null);
  const [starting, setStarting] = useState(false);
  const all = services.data?.instances ?? [];
  const source = all.find((i) => i.name === from);
  if (!source) {
    // Just connected: the list is read again in a moment.
    return services.data && !services.error ? <p className={lead}>{`Kiln isn't connected to ${from} yet, or not any more.`}</p> : <ReadState read={services} what="your services" />;
  }
  const own = all
    .filter((i) => !i.external && !i.project && i.name !== from && fits(source.kind, i.kind))
    .sort((a, b) => Number(b.running) - Number(a.running) || Number(b.kind === source.kind) - Number(a.kind === source.kind) || b.version.localeCompare(a.version, "en", { numeric: true }));
  const dest = own.find((i) => i.name === choice.to) ?? own[0];
  const start = (name: string) => (
    <Button
      disabled={starting}
      onClick={async () => {
        setStarting(true);
        await run(["service", "start", name], null, () => {});
        setStarting(false);
      }}
    >
      {starting ? "Starting…" : `Start ${name}`}
    </Button>
  );

  return (
    <>
      <div className="mb-5 flex flex-wrap items-center gap-x-4 gap-y-2">
        <span className="text-sm">
          <span className="font-semibold">{from}</span> <span className="text-text-2">{`${kindName(source.kind)} on port ${mainPort(source)}`}</span>
        </span>
        {source.external && (
          <Chips
            label="What to do with its databases"
            value={way}
            onChange={setWay}
            options={[
              { id: "copy", label: "Copy into Kiln" },
              { id: "stay", label: "Leave them there" },
            ]}
          />
        )}
      </div>
      {way === "stay" ? (
        <>
          <p className={lead}>
            Nothing is copied. Sites can use {from} as it is: Kiln points them at it{source.databases && ", dumps and snapshots its databases when you ask"}, and never starts, stops or changes it. It has to be running in its own app
            when you work.
          </p>
          <div className="flex gap-2">
            <Button variant="ink" onClick={() => setOpen("wire")}>
              Wire a site to it…
            </Button>
            <Button onClick={() => go(`service:${from}`)}>Open {from}</Button>
          </div>
        </>
      ) : !dest ? (
        <>
          <p className={lead}>
            Kiln has no {!source.external && "other "}
            {homes(source.kind)} {source.external && "of its own "}yet. Add one, and the databases go into it. Both servers can run side by side.
          </p>
          <Button variant="ink" onClick={() => setOpen("add")}>
            Add a service
          </Button>
        </>
      ) : (
        <>
          <div className="mb-6 flex items-end gap-2">
            <Select label="Into" className="w-[240px]" value={dest.name} onChange={(e) => setChoice({ ...choice, to: e.target.value })} options={own.map((i) => ({ value: i.name, label: i.running ? i.name : `${i.name} (stopped)` }))} />
            {!dest.running && start(dest.name)}
            {dest.running && !source.running && !source.external && start(from)}
          </div>
          {!source.running && !source.external ? (
            <p className={lead}>{from} has to run for Kiln to copy from it.</p>
          ) : dest.running ? (
            <Databases key={`${from} ${dest.name}`} from={source} to={dest} choice={choice} setChoice={setChoice} onPreview={onPreview} />
          ) : (
            <p className={lead}>{dest.name} has to run for Kiln to copy into it.</p>
          )}
        </>
      )}
      {open === "add" && <AddDialog sites={sites.data} onClose={() => setOpen(null)} />}
      {open === "wire" && <WireDialog instance={source} sites={sites.data} onClose={() => setOpen(null)} />}
    </>
  );
}

function Databases({ from, to, choice, setChoice, onPreview }: { from: Instance; to: Instance; choice: Choice; setChoice: (c: Choice) => void; onPreview: (to: string, args: string[]) => void }) {
  const theirs = useRead<ServiceDatabases>("services.databases", { name: from.name });
  const ours = useRead<ServiceDatabases>("services.databases", { name: to.name });
  const states = (
    <>
      <ReadState read={theirs} what={`the databases of ${from.name}`} />
      {/* One line while both are read; each says for itself when it can't be. */}
      {(theirs.data || ours.error) && <ReadState read={ours} what={`the databases of ${to.name}`} />}
    </>
  );
  if (!theirs.data || !ours.data) return states;

  // Kiln's own copy that was cut off is made again under its name, so it isn't in the way.
  const taken = ours.data.databases.filter((d) => !d.unfinished).map((d) => d.name);
  const isTaken = (name: string) => taken.some((t) => t.toLowerCase() === name.toLowerCase());
  const redis = from.kind === "redis";
  const mongo = from.kind === "mongodb";
  const good = (name: string) => (redis ? isNumber(name) : databaseName(name) === name && !(mongo && (name.includes("$") || ownNames.has(name.toLowerCase()))));
  const free = (name: string) => {
    const all = [...taken, ...theirs.data!.databases.map((o) => o.name)];
    return redis ? freeNumber(all) : freeName(name, all);
  };
  const rows = theirs.data.databases.map((d) => {
    const why = isTaken(d.name) ? (redis ? `${to.name} has keys in its ${called(d.name)}` : `${to.name} has a ${d.name}`) : !good(d.name) ? "Kiln can't use that name" : null;
    // One that is there already is left out until the user wants it a second time.
    const ticked = choice.ticked[d.name] ?? !isTaken(d.name);
    const typed = choice.names[d.name] ?? (why ? free(d.name) : d.name);
    return { ...d, why, ticked, to: why ? typed : d.name };
  });
  const chosen = rows.filter((r) => r.ticked);
  const nameError = (r: (typeof rows)[number]) =>
    !good(r.to)
      ? redis
        ? "A number, 0 to 15."
        : mongo
          ? "Letters, digits, _ and -; not admin, config or local."
          : "Letters, digits, _ $ and -."
      : isTaken(r.to)
        ? `${to.name} has that one too.`
        : chosen.some((o) => o.name !== r.name && o.to.toLowerCase() === r.to.toLowerCase())
          ? "Another copy gets that name."
          : undefined;
  const ready = chosen.length > 0 && chosen.every((r) => !nameError(r));
  const tickAll = (on: boolean) => setChoice({ ...choice, ticked: Object.fromEntries(rows.map((r) => [r.name, on])) });
  return (
    <>
      {states}
      <Section
        title="Databases"
        meta={rows.length ? `${chosen.length} of ${rows.length} · ${redis ? count(chosen.reduce((n, r) => n + (r.keys ?? 0), 0), "key") : size(chosen.reduce((n, r) => n + r.bytes, 0))}` : undefined}
        action={
          rows.length > 1 && (
            <span className="text-[12.5px] text-text-2">
              <Checkbox checked={chosen.length === rows.length} mixed={chosen.length > 0} onChange={tickAll}>
                All of them
              </Checkbox>
            </span>
          )
        }
      >
        {rows.length === 0 && <li className={empty}>{redis ? `${from.name} has no keys.` : `${from.name} has no databases besides the server's own.`}</li>}
        {rows.map((r) => (
          <Row key={r.name} columns={`minmax(${redis ? "120px" : "170px"},1.5fr) ${redis ? "104px" : "68px"} minmax(80px,1fr) minmax(180px,1.4fr)`}>
            <span className="flex min-w-0 text-sm font-semibold">
              <Checkbox checked={r.ticked} onChange={(on) => setChoice({ ...choice, ticked: { ...choice.ticked, [r.name]: on } })}>
                {sentence(called(r.name))}
              </Checkbox>
            </span>
            <Detail mono>{r.keys === undefined ? size(r.bytes) : count(r.keys, "key")}</Detail>
            <Detail title={r.used_by.join(", ")}>{r.used_by.length ? `used by ${fewNames(r.used_by)}` : "no site in Kiln"}</Detail>
            {r.why && r.ticked ? (
              <TextField
                label={redis ? `${r.why}: copy it into number` : `${r.why}: copy it as`}
                value={r.to}
                onChange={(e) => setChoice({ ...choice, names: { ...choice.names, [r.name]: e.target.value } })}
                error={nameError(r)}
                className="py-1"
              />
            ) : (
              <Detail>{r.why ?? ""}</Detail>
            )}
          </Row>
        ))}
      </Section>
      {rows.length > 0 && (
        <Button variant="ink" disabled={!ready} onClick={() => onPreview(to.name, copyArgs(from.name, to.name, chosen.map((r) => ({ database: r.name, to: r.to }))))}>
          Show what will happen
        </Button>
      )}
    </>
  );
}

/** The third step: what Kiln found out about each database before anything is made. */
function Preview({ from, to, args, onBack, onCopy }: { from: string; to: string; args: string[]; onBack: () => void; onCopy: (job: number) => void }) {
  const asked = useOnce<CopyPlan>(args.join("\n"), async () => {
    const end = await runJob(args, "preview");
    // With every database refused it ends in an error, and the plan says why for each.
    if (!end.last.data) throw new Error(end.last.message ?? "Kiln didn't say what it would do.");
    return end.last.data as CopyPlan;
  });
  const plan = asked.data;
  const [error, setError] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);

  const ready = (plan?.databases ?? []).filter((d) => d.state !== "blocked");
  const blocked = (plan?.databases ?? []).filter((d) => d.state === "blocked");
  const start = async () => {
    setStarting(true);
    setError(null);
    try {
      // Only what can be copied: the others were said, and would count as failures.
      onCopy((await call<{ job: number }>("jobs.start", { args: copyArgs(from, to, ready), mode: "apply" })).job);
    } catch (e) {
      setError(message(e));
      setStarting(false);
    }
  };
  return (
    <>
      {error && (
        <p role="alert" className="m-0 mb-5 max-w-[68ch] text-[13px] text-bad">
          {error}
        </p>
      )}
      <ReadState read={asked} what="the plan" busy="Asking both servers whether everything fits…" />
      {plan && (
        <>
          <p className={lead}>
            From {from} ({plan.source}) into {to} ({plan.destination}). {from} stays as it is, with its databases and the sites that use them.
          </p>
          {plan.notes.map((n) => (
            <p key={n} className={lead}>
              {n.charAt(0).toUpperCase() + n.slice(1)}.
            </p>
          ))}
          {ready.length > 0 && (
            <Section title="Copied and checked" meta={`${ready.length} · ${size(ready.reduce((n, d) => n + d.bytes, 0))}`}>
              {ready.map((d) => (
                <Row key={d.database} columns="minmax(130px,1fr) 72px 100px minmax(160px,1.6fr)">
                  <RowName sub={elsewhere(d)}>{sentence(called(d.database))}</RowName>
                  <Detail mono>{size(d.bytes)}</Detail>
                  <Detail>{holds(d)}</Detail>
                  <Notes lines={[...(d.state === "replaces" && d.keys === undefined ? [`replaces Kiln's own copy that never finished, after a snapshot of it`] : []), ...d.notes]} />
                </Row>
              ))}
            </Section>
          )}
          {blocked.length > 0 && (
            <Section title="Can't be copied" meta={String(blocked.length)}>
              {blocked.map((d) => (
                <Row key={d.database} columns="minmax(180px,1fr) minmax(200px,2.4fr)">
                  <RowName>{sentence(called(d.database))}</RowName>
                  <Notes lines={d.why} />
                </Row>
              ))}
            </Section>
          )}
        </>
      )}
      <div className="flex gap-2">
        {ready.length > 0 && (
          <Button variant="ink" disabled={starting} onClick={start}>
            {starting ? "Starting…" : ready.length === 1 ? `Copy ${called(ready[0].database)}` : `Copy ${ready.length} databases`}
          </Button>
        )}
        {(plan || asked.error) && (
          <Button disabled={starting} onClick={onBack} className={asked.error ? "mt-4" : ""}>
            Back
          </Button>
        )}
      </div>
    </>
  );
}

export const Notes = ({ lines }: { lines: string[] }) => (
  <span className="flex min-w-0 flex-col gap-0.5 text-[12.5px] text-text-2">
    {lines.map((l) => (
      <span key={l} className="break-words">
        {/* A site's name stays as it is written. */}
        {l.split(" ", 1)[0].includes(".") ? l : l.charAt(0).toUpperCase() + l.slice(1)}
      </span>
    ))}
  </span>
);

/** The last step: the copy as it goes, then how each database ended and the sites to move. */
function Copy({ job, onMore, go }: { job: number; onMore: () => void; go: (page: string) => void }) {
  const [state, setState] = useState<CopyState>(noCopy);
  const [end, setEnd] = useState<JobFinished | null>(null);
  const [lost, setLost] = useState(false);
  const [record, setRecord] = useState<JobRecord | null>(null);
  const [stop, setStop] = useState<"asking" | "stopping" | null>(null);
  useEffect(
    () =>
      followJob(job, {
        onRecord: (r) => {
          setRecord(r);
          setState((r.events ?? []).reduce(copyStep, noCopy));
        },
        onLine: (e) => setState((s) => copyStep(s, e)),
        onEnd: setEnd,
        onLost: () => setLost(true),
      }),
    [job],
  );

  // What the command reported at its end, also when some failed; without it, what it had said.
  const report = end?.last.data as { from: string; to: string; databases: CopyItem[] } | undefined;
  const items = report?.databases ?? state.items;
  const [from, to] = [report?.from ?? record?.args[2] ?? "", report?.to ?? record?.args[3] ?? ""];
  const more = () => {
    if (record) put.add(record.started);
    onMore();
  };

  if (lost || (end && !report)) {
    return (
      <>
        <Notice tone="attention" title="Kiln can't say how this copy ended">
          {lost ? "Its daemon was started again meanwhile." : end?.last.message} {from ? `${from} is as it was. ` : ""}If a copy was cut off, copying that database again puts it right.
        </Notice>
        {state.items.length > 0 && <Outcomes items={state.items} to={to} over />}
        <Button variant="ink" onClick={more}>
          Look at the servers again
        </Button>
      </>
    );
  }
  if (!end) {
    const at = items.find((i) => ["reading", "loading", "checking"].includes(i.state));
    const over = items.filter((i) => begun[i.state] === undefined && i.state !== "skipped").length;
    const all = items.filter((i) => i.state !== "skipped").length;
    const verb = { reading: "Reading", loading: "Loading", checking: "Checking" }[at?.state as "reading"] ?? "Starting";
    return (
      <>
        <div className="mb-3 max-w-[560px]">
          <Meter label={at ? `${verb} ${called(at.database)}` : all ? `${verb}…` : "Asking both servers…"} value={copyShare(state)} max={1} display={all ? `${over} of ${all}` : ""} />
        </div>
        <p className={lead}>You can leave this page: Kiln goes on, and Services leads back here.{from && ` Leave ${from} and ${to} running, and stop what writes to the databases meanwhile.`}</p>
        {items.length > 0 && <Outcomes items={items} to={to} />}
        {record?.stoppable && (
          <Button disabled={stop === "stopping"} onClick={() => setStop("asking")}>
            {stop === "stopping" ? "Stopping…" : "Stop…"}
          </Button>
        )}
        <Dialog
          open={stop === "asking"}
          onClose={() => setStop(null)}
          title="Stop copying?"
          footer={
            <>
              <Button onClick={() => setStop(null)}>Go on copying</Button>
              <Button
                variant="ink"
                onClick={() => {
                  setStop("stopping");
                  // It may have ended meanwhile, which the page then shows.
                  call("jobs.stop", { job }).catch(() => setStop(null));
                }}
              >
                Stop
              </Button>
            </>
          }
        >
          <p className="m-0">{stopWords(items, from)}</p>
        </Dialog>
      </>
    );
  }
  const verified = items.filter((i) => i.state === "verified");
  return (
    <>
      <div role="status">
        <h2 className="m-0 mb-1 text-base leading-6 font-semibold tracking-[-.01em]">{copyVerdict(items)}</h2>
      </div>
      <p className={lead}>
        {from} is as it was: Kiln only read from it.
        {verified.length > 0 &&
          ` Verified means Kiln read the copy back, and every ${verified[0].keys !== undefined ? "key has the same value and goes when the original does" : verified[0].collections !== undefined ? "collection has the same documents and indexes" : "table has the same rows with the same values"}.`}
      </p>
      <Outcomes items={items} to={to} />
      <Rewire items={verified} from={from} to={to} go={go} />
      <div className="flex gap-2">
        <Button onClick={() => go(`service:${to}`)}>Open {to}</Button>
        <Button onClick={more}>Copy more…</Button>
      </div>
    </>
  );
}

/** One row per database, the same while it is copied and after. `over`: nothing more is heard of
 * the copy, so one that had begun isn't known to have ended. */
function Outcomes({ items, to, over }: { items: CopyItem[]; to: string; over?: boolean }) {
  // What is worth knowing of each copy alike is said once.
  const copied = items.filter((i) => i.state === "verified" || i.state === "copied");
  const shared = copied.length > 1 ? (copied[0].notes ?? []).filter((n) => copied.every((i) => i.notes?.includes(n))) : [];
  const noted = (notes: string[]) => <Lines lines={notes.map((n) => n[0].toUpperCase() + n.slice(1) + ".")} />;
  return (
    <Section title="Databases">
      {shared.length > 0 && <div className="mt-2 mb-1 max-w-[68ch] px-1 text-[13px] text-text-2">{noted(shared)}</div>}
      {items.map((i) => {
        const why = [i.why ?? []].flat();
        const differences = i.differences ?? [];
        const notes = (i.notes ?? []).filter((n) => !shared.includes(n));
        const [dot, words]: [StatusState, string] = over && begun[i.state] !== undefined ? ["stopped", "Not known"] : looks[i.state];
        return (
          <Row key={i.database} columns="minmax(140px,1fr) 160px minmax(180px,2fr)">
            <RowName sub={elsewhere(i)}>{sentence(called(i.database))}</RowName>
            <Status state={dot} label={words} />
            <span className="min-w-0 text-[12.5px] text-text-2">
              {i.state === "verified" && (
                <span className="figures">
                  {holds(i)}
                  {i.keys !== undefined ? i.expired ? `; ${i.expired.toLocaleString("en")} more expired meanwhile` : "" : `, ${i.collections !== undefined ? count(i.documents ?? 0, "document") : count(i.rows ?? 0, "row")}`}
                </span>
              )}
              {(i.state === "failed" || i.state === "skipped") && <Lines lines={why.flatMap((w) => w.split("\n"))} />}
              {i.state === "copied" && (
                <>
                  <Lines lines={differences} />
                  <span className="mt-1 block break-words">
                    The copy is kept{/^\d+$/.test(i.to) ? ` in ${called(i.to)} of ` : ` as ${i.to} on `}{to}
                    {i.sites?.length ? `; ${fewNames(i.sites)} stay${i.sites.length === 1 ? "s" : ""} on the original.` : "."}
                    {i.dump && (
                      <>
                        {" "}
                        What went into it: <span className="break-all font-mono text-xs">{i.dump}</span>
                      </>
                    )}
                  </span>
                </>
              )}
              {notes.length > 0 && <span className="mt-1 block text-text-3">{noted(notes)}</span>}
            </span>
          </Row>
        );
      })}
    </Section>
  );
}

/** A reason or a list of differences: the first few, the rest behind a click. */
function Lines({ lines }: { lines: string[] }) {
  const [first, rest] = [lines.slice(0, 3), lines.slice(3)];
  const line = (l: string, n: number) => (
    <span key={n} className="block break-words">
      {l}
    </span>
  );
  return (
    <>
      {first.map(line)}
      {rest.length > 0 && (
        <details>
          <summary className="cursor-default text-text-3 hover:text-text-2">{`${rest.length} more`}</summary>
          {rest.map(line)}
        </details>
      )}
    </>
  );
}

/** The sites that used the originals, each pointed at its copy when the user says so. */
function Rewire({ items, from, to, go }: { items: CopyItem[]; from: string; to: string; go: (page: string) => void }) {
  const services = useRead<ServicesList>("services.list");
  const sites = useRead<SitesList>("sites.list");
  const there = useRead<ServiceDatabases>(to ? "services.databases" : null, { name: to });
  const [wire, setWire] = useState<{ site: Site; database: string } | null>(null);
  const instance = services.data?.instances.find((i) => i.name === to);
  // A site has one address for all the numbered databases it uses in a Redis: it moves with all of
  // them, or not from here.
  const redis = items.some((i) => i.keys !== undefined);
  const original = useRead<ServiceDatabases>(redis && from ? "services.databases" : null, { name: from });
  const failed = [services, sites, there, original].find((r) => r.error);
  const all = items.flatMap((i) => (i.sites ?? []).map((host) => ({ host, item: i, site: sites.data?.sites.find((s) => s.host === host) })));
  const rows = redis ? all.filter((r, n) => all.findIndex((o) => o.host === r.host) === n) : all;
  if (rows.length === 0) return null;
  const stays = (host: string, item: CopyItem): string | null => {
    // MongoDB's address has no database in it: the site would go on with that name on the new server,
    // which there is somebody else's.
    if (item.collections !== undefined && item.to !== item.database) return `its .env has to say ${item.to} instead of ${item.database}, and ${to} for its server: change both there`;
    if (!redis) return null;
    if (!original.data) return `still uses ${from}`;
    const left = original.data.databases.filter((d) => d.used_by.includes(host) && !items.some((i) => i.database === d.name)).map((d) => called(d.name));
    if (left.length) return `also uses ${left.join(" and ")} on ${from}, which isn't copied`;
    const other = items.find((i) => i.sites?.includes(host) && i.to !== i.database);
    return other ? `its .env has to say ${other.to} instead of ${other.database}, too: change it there` : null;
  };
  const moved = (host: string, database: string) => there.data?.databases.some((d) => d.name.toLowerCase() === database.toLowerCase() && d.used_by.includes(host)) ?? false;
  return (
    <>
      <Section title="Sites that used them">
        {failed && <ReadState as="li" read={failed} what="where these sites point now" />}
        {rows.map(({ host, item, site }) => {
          const done = moved(host, item.to);
          const why = done ? null : stays(host, item);
          return (
            <Row key={host} columns="minmax(130px,1fr) minmax(180px,2fr) 170px">
              <RowName>
                <button type="button" className="hover:underline" onClick={() => go(`site:${host}`)}>
                  {host}
                </button>
              </RowName>
              <Detail>{done ? `uses ${redis ? to : `${item.to} on ${to}`}` : why ?? (redis ? `still uses ${from}` : `still uses ${item.database} on ${from}`)}</Detail>
              <span className="flex justify-end">
                {done ? (
                  <Status state="running" label="Moved" />
                ) : (
                  !why &&
                  site &&
                  instance &&
                  there.data && (
                    <Button size="sm" aria-label={`Point ${host} at the copy`} onClick={() => setWire({ site, database: item.to })}>
                      Point it at the copy…
                    </Button>
                  )
                )}
              </span>
            </Row>
          );
        })}
      </Section>
      {wire && instance && <WireDialog moving instance={instance} sites={sites.data} project={wire.site.project} database={wire.database} onClose={() => setWire(null)} />}
    </>
  );
}
