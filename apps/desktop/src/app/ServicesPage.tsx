import {
  Add16Regular,
  Apps16Regular,
  ArrowDownload16Regular,
  ArrowImport16Regular,
  ArrowUpload16Regular,
  Delete16Regular,
  MoreHorizontal16Regular,
  Open16Regular,
  Play16Filled,
  PlugConnected16Regular,
  Stop16Filled,
  Table16Regular,
} from "@fluentui/react-icons";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { Button } from "../components/Button";
import { Notice } from "../components/Notice";
import { Dialog } from "../components/Dialog";
import { Menu, type MenuItem } from "../components/Menu";
import { Page } from "../components/Page";
import { Detail, Row, RowName, Section } from "../components/Rows";
import { Select } from "../components/Select";
import { Status } from "../components/Status";
import { Switch } from "../components/Switch";
import { TextField } from "../components/TextField";
import { radioKeys } from "../components/radio";
import { call, isDevProcess, pickFolder, pickSave, pickSql, type Instance, type JobRecord, type KilnSettings, type ServiceKind, type ServiceLogs, type ServicesCatalog, type ServiceUpdates, type ServicesList, type SitesList } from "./api";
import { useChanges } from "./Change";
import { DefineDialog, link } from "./DefineDialog";
import { downLabel, mainPort, serviceState } from "./Home";
import { fewNames, useRead } from "./hooks";
import { ReadState } from "./ReadState";
import { useProgress } from "./RuntimePages";
import { Meter } from "../components/Meter";

/** The kinds of service: their order, their headings in a long list, and what one is. */
const categories: { id: string; label: string; one: string; kinds: string[] }[] = [
  { id: "databases", label: "Databases", one: "Database", kinds: ["mysql", "mariadb", "postgres", "mongodb"] },
  { id: "cache", label: "Cache", one: "Cache", kinds: ["redis"] },
  { id: "search", label: "Search", one: "Search", kinds: ["meilisearch", "opensearch", "elasticsearch"] },
  { id: "mail", label: "Mail", one: "Mail", kinds: ["mailpit"] },
  { id: "storage", label: "Storage", one: "Storage", kinds: ["rustfs"] },
  { id: "tools", label: "Data tools", one: "Data tool", kinds: ["pgadmin"] },
  { id: "realtime", label: "Realtime", one: "Realtime", kinds: ["reverb"] },
];
export const categoryOf = (kind: string) => categories.find((c) => c.kinds.includes(kind))?.id ?? "other";

/** Whether a job copies databases (`kiln migrate databases`), not only its preview. */
export const isCopy = (job: JobRecord) => job.mode === "apply" && job.args[0] === "migrate" && job.args[1] === "databases";

/** A database name as the dump and restore commands take it. */
export const databaseName = (text: string) => (/^[A-Za-z0-9_][A-Za-z0-9_$-]{0,63}$/.test(text.trim()) ? text.trim() : null);

const cols = "minmax(136px,1.2fr) 56px minmax(96px,1.3fr) 112px 96px";

/** Up to this many, one list: a heading over every row said the same as the row (ADR 0103). */
const ONE_LIST = 8;

type Open =
  | { kind: "add"; chosen?: string }
  | { kind: "define"; of?: string }
  | { kind: "attach" }
  | { kind: "logs"; instance: Instance }
  | { kind: "ports"; instance: Instance }
  | { kind: "wire"; instance: Instance }
  | { kind: "dump"; instance: Instance }
  | { kind: "restore"; instance: Instance }
  | { kind: "remove"; instance: Instance };

// Every service instance, by kind, and the catalog to add more from (ADR 0056 §4).
export function ServicesPage({ go }: { go: (page: string) => void }) {
  const services = useRead<ServicesList>("services.list");
  const sites = useRead<SitesList>("sites.list");
  const updates = useRead<ServiceUpdates>("services.updates");
  // The way back to a copy that goes on after its page was left (ADR 0099 §3).
  const copying = (useRead<JobRecord[]>("jobs.list").data ?? []).some((j) => j.running && isCopy(j));
  const due = (updates.data?.instances ?? []).filter((u) => u.newer);
  const { run, open: visit, confirm } = useChanges();
  const [open, setOpen] = useState<Open | null>(null);
  // Services only: a site's processes are on its page (ADR 0092 §4).
  const instances = (services.data?.instances ?? []).filter((i) => !isDevProcess(i));
  const hosts = [...(sites.data?.sites ?? []).map((s) => s.host), ...(sites.data?.proxies ?? []).map((p) => p.host)];
  const tool = (name: string) => hosts.find((h) => h.startsWith(`${name}.`));

  const browse = (i: Instance): MenuItem[] => {
    if (!i.databases || i.kind === "mongodb") return [];
    const offers = i.kind === "postgres" ? [["adminer", "Adminer"]] : [["pma", "phpMyAdmin"], ["adminer", "Adminer"]];
    return offers.map(([site, label], n) => {
      const host = tool(site);
      return {
        label: host ? `Browse in ${label}` : `Add ${label} to browse it`,
        icon: <Table16Regular />,
        groupStart: n === 0,
        onSelect: () => (host ? visit(host) : run(["tool", "add", site === "pma" ? "phpmyadmin" : "adminer"], `${label} is set up at ${site}.test.`)),
      };
    });
  };

  const grouped = instances.length > ONE_LIST;
  const row = (i: Instance) => {
    const state = serviceState(i);
    const running = state === "running";
    return (
      <Row
        key={i.name}
        columns={cols}
        actions={
          <>
            {i.web && <Button variant="quiet" aria-label={`Open ${i.name}'s page`} title={`Open ${i.web}`} icon={<Open16Regular />} onClick={() => visit(i.web!)} />}
            {!i.external && (
              <Button
                variant="quiet"
                aria-label={`${running ? "Stop" : "Start"} ${i.name}`}
                icon={running ? <Stop16Filled /> : <Play16Filled />}
                onClick={() => run(["service", running ? "stop" : "start", i.name], `${running ? "Stopped" : "Started"} ${i.name}.`)}
              />
            )}
            <Menu
              label={`More for ${i.name}`}
              trigger={(props) => <Button variant="quiet" aria-label={`More for ${i.name}`} icon={<MoreHorizontal16Regular />} {...props} />}
              items={[
                ...(i.external
                  ? [{ label: "Detach (Kiln forgets it)", onSelect: () => run(["service", "detach", i.name], `Kiln forgot ${i.name}; the server is as it was.`) }]
                  : [
                      { label: "Restart", onSelect: () => run(["service", "restart", i.name], `Restarted ${i.name}.`) },
                      { label: "View its log", onSelect: () => setOpen({ kind: "logs", instance: i }) },
                      ...(Object.keys(i.ports).length ? [{ label: "Change a port…", onSelect: () => setOpen({ kind: "ports", instance: i }) }] : []),
                    ]),
                ...(i.project ? [] : [{ label: "Wire a site to it…", onSelect: () => setOpen({ kind: "wire", instance: i }) }]),
                ...(i.databases && i.kind !== "mongodb"
                  ? [
                      { label: "Dump a database…", icon: <ArrowDownload16Regular />, groupStart: true, onSelect: () => setOpen({ kind: "dump", instance: i }) },
                      { label: "Restore a dump…", icon: <ArrowUpload16Regular />, onSelect: () => setOpen({ kind: "restore", instance: i }) },
                    ]
                  : []),
                ...browse(i),
                { label: "Remove…", icon: <Delete16Regular />, danger: true, groupStart: true, onSelect: () => setOpen({ kind: "remove", instance: i }) },
              ]}
            />
          </>
        }
      >
        <RowName sub={i.project ? `runs in ${i.project}` : i.external ? "Not run by Kiln" : grouped ? i.kind : categories.find((c) => c.kinds.includes(i.kind))?.one}>
          <button type="button" className="hover:underline" onClick={() => go(`service:${i.name}`)}>
            {i.name}
          </button>{" "}
          <span className="figures text-[12.5px] font-normal text-text-2">{i.version}</span>
        </RowName>
        <Detail mono>{mainPort(i) ? `:${mainPort(i)}` : ""}</Detail>
        <Detail truncate title={i.used_by.length ? `Used by ${i.used_by.join(", ")}` : undefined}>{i.used_by.length ? fewNames(i.used_by) : i.project ? "for its project" : "no site uses it"}</Detail>
        <span className="flex justify-end">
          <Status state={state} label={state === "attention" ? downLabel(i) : undefined} />
        </span>
      </Row>
    );
  };

  const running = instances.filter((i) => i.running).length;
  // In the order of the kinds, and one this app doesn't know at the end.
  const kinds = [...categories, { id: "other", label: "Other", one: "", kinds: instances.filter((i) => categoryOf(i.kind) === "other").map((i) => i.kind) }];
  const lists = kinds.map((c) => ({ ...c, list: instances.filter((i) => c.kinds.includes(i.kind)) })).filter((c) => c.list.length > 0);

  return (
    <Page
      title="Services"
      after={services.data && <span className="figures text-[13px] text-text-3">{`${running} of ${instances.length} running`}</span>}
      actions={
        <>
          {copying && (
            <Button variant="quiet" onClick={() => go("migrate")}>
              See the running copy
            </Button>
          )}
          <Menu
            label="Add a service"
            trigger={(props) => (
              <Button icon={<Add16Regular />} {...props}>
                Add a service
              </Button>
            )}
            items={[
              { label: "Add a service…", icon: <Add16Regular />, onSelect: () => setOpen({ kind: "add" }) },
              { label: "A program of your own…", icon: <Apps16Regular />, onSelect: () => setOpen({ kind: "define" }) },
              { label: "Connect to a server…", icon: <PlugConnected16Regular />, groupStart: true, onSelect: () => setOpen({ kind: "attach" }) },
              { label: "Move databases in…", icon: <ArrowImport16Regular />, onSelect: () => go("migrate") },
            ]}
          />
        </>
      }
    >
      <ReadState read={services} what="your services" />
      {due.length > 0 && (
        <Notice
          tone="attention"
          title={`${due.length} service${due.length === 1 ? " has" : "s have"} a newer patch`}
          actions={<Button variant="ink" onClick={() => confirm("Update services?", ["service", "update", "--all"], "Updated: each previous version is kept to go back to.")}>Update all…</Button>}
        >
          {due.map((u) => `${u.name} ${u.version} → ${u.newer}`).join(" · ")}. Data stays, and the versions they have now are kept to go back to.
        </Notice>
      )}
      {services.data && instances.length === 0 && (
        <p className="m-0 max-w-[60ch] text-[13px] text-text-2">No services yet. "Add a service" downloads one, checks it against Kiln's pinned hash, and runs it on this PC only.</p>
      )}
      {grouped
        ? lists.map((c) => (
            <Section key={c.id} title={c.label}>
              {c.list.map(row)}
            </Section>
          ))
        : instances.length > 0 && (
            <ul aria-label="Services" className="m-0 mt-2 mb-7 list-none border-t border-line p-0">
              {lists.flatMap((c) => c.list).map(row)}
            </ul>
          )}

      {open?.kind === "add" && <AddDialog sites={sites.data} chosen={open.chosen} onDefine={(of) => setOpen({ kind: "define", of })} onClose={() => setOpen(null)} />}
      {/* Kept, it is there to be added: that is what it was written for. */}
      {open?.kind === "define" && <DefineDialog of={open.of} onKept={(kind) => setOpen({ kind: "add", chosen: kind })} onClose={() => setOpen((o) => (o?.kind === "define" ? null : o))} />}
      {open?.kind === "attach" && <AttachDialog onClose={() => setOpen(null)} />}
      {open?.kind === "logs" && <LogsDialog instance={open.instance} onClose={() => setOpen(null)} />}
      {open?.kind === "ports" && <PortsDialog instance={open.instance} onClose={() => setOpen(null)} />}
      {open?.kind === "wire" && <WireDialog instance={open.instance} sites={sites.data} onClose={() => setOpen(null)} />}
      {open?.kind === "dump" && <DumpDialog instance={open.instance} onClose={() => setOpen(null)} />}
      {open?.kind === "restore" && <RestoreDialog instance={open.instance} onClose={() => setOpen(null)} />}
      {open?.kind === "remove" && <RemoveDialog instance={open.instance} onClose={() => setOpen(null)} />}
    </Page>
  );
}

/** `kiln service attach`'s arguments; the password goes staged, never as one (ADR 0091). */
export function attachArgs(a: { kind: string; port: string; name: string; user: string }, staged: string | null): string[] {
  return [
    "service",
    "attach",
    a.kind,
    "--port",
    a.port,
    ...(a.name.trim() ? ["--name", a.name.trim()] : []),
    ...(a.user.trim() ? ["--user", a.user.trim()] : []),
    ...(staged ? ["--password-staged", staged] : []),
  ];
}

const usualPort: Record<string, string> = { mysql: "3306", mariadb: "3306", postgres: "5432", redis: "6379", mongodb: "27017" };

// A server Kiln doesn't run, attached (ADR 0091): Herd's or XAMPP's database, a Windows service.
export function AttachDialog({ found, onAttached, onClose }: { found?: { kind: string; port: number }; onAttached?: (name: string) => void; onClose: () => void }) {
  const { run } = useChanges();
  // From the Migrate page, the server it found; its own page follows, so no toast says so.
  const [a, setA] = useState({ kind: found?.kind ?? "mysql", port: String(found?.port ?? 3306), name: "", user: "" });
  const [password, setPassword] = useState("");
  const port = Number(a.port);
  const ready = Number.isInteger(port) && port > 0 && port < 65536;
  return (
    <JobDialog
      title="Connect to a database server"
      action="Connect"
      ready={ready}
      onClose={onClose}
      work={async () => {
        const staged = password ? (await call<{ token: string }>("config.stage", { text: password })).token : null;
        const ok = await run(attachArgs(a, staged), onAttached ? null : "Attached: wire a site to it from its row.");
        if (ok) onAttached?.(a.name.trim() || `${a.kind}-${port}`);
        return ok;
      }}
    >
      <p className="mb-4 mt-0">For a database server Kiln doesn't run, such as Herd's or XAMPP's. Kiln never starts, stops or changes it.</p>
      <div className="flex flex-col gap-3">
        <Select
          label="Kind"
          value={a.kind}
          onChange={(e) => setA({ ...a, kind: e.target.value, port: usualPort[e.target.value] ?? "3306" })}
          options={[
            { value: "mysql", label: "MySQL" },
            { value: "mariadb", label: "MariaDB" },
            { value: "postgres", label: "PostgreSQL" },
            { value: "redis", label: "Redis" },
            { value: "mongodb", label: "MongoDB" },
          ]}
        />
        <TextField label="Port on 127.0.0.1" value={a.port} onChange={(e) => setA({ ...a, port: e.target.value })} error={a.port && !ready ? "A port, 1 to 65535." : undefined} />
        <TextField label="User" placeholder={{ postgres: "postgres", redis: "none", mongodb: "none" }[a.kind] ?? "root"} value={a.user} onChange={(e) => setA({ ...a, user: e.target.value })} />
        <TextField label="Password" type="password" placeholder="none" value={password} onChange={(e) => setPassword(e.target.value)} />
        <TextField label="Name in Kiln (optional)" placeholder={`${a.kind}-${a.port}`} value={a.name} onChange={(e) => setA({ ...a, name: e.target.value })} />
      </div>
    </JobDialog>
  );
}

/** A dialog whose main button runs one job, then closes: `work` answers false when the job
 * failed or was called off, and the dialog stays open with what was typed. */
export function JobDialog({
  title,
  action,
  ready,
  work,
  onClose,
  children,
  wide,
}: {
  title: string;
  action: string;
  ready: boolean;
  work: () => Promise<boolean>;
  onClose: () => void;
  children: ReactNode;
  wide?: boolean;
}) {
  const [busy, setBusy] = useState(false);
  return (
    <Dialog
      open
      wide={wide}
      onClose={() => !busy && onClose()}
      title={title}
      footer={
        <>
          <Button onClick={onClose} disabled={busy}>
            Cancel
          </Button>
          <Button
            variant="ink"
            disabled={!ready || busy}
            onClick={async () => {
              setBusy(true);
              const ok = await work();
              setBusy(false);
              // A failure keeps the dialog open, its error shown in it (P4G-06): closing put
              // Reverb's long error in a toast that filled the window.
              if (ok) onClose();
            }}
          >
            {busy ? "Working…" : action}
          </Button>
        </>
      }
    >
      {children}
    </Dialog>
  );
}

export function AddDialog({
  sites,
  chosen,
  onDefine,
  onClose,
}: {
  sites?: SitesList;
  /** The kind it opens with. */
  chosen?: string;
  /** Opens the form for a program of the user's own: a new one, or the one named. */
  onDefine?: (of?: string) => void;
  onClose: () => void;
}) {
  const catalog = useRead<ServicesCatalog>("services.catalog");
  const { run, confirm } = useChanges();
  const { progress, onLine } = useProgress();
  const [kind, setKind] = useState<ServiceKind | null>(null);
  const [version, setVersion] = useState("");
  const [project, setProject] = useState("");
  // Where its data goes (ADR 0092 §5): the folder for new services, unless changed for this one.
  const settings = useRead<KilnSettings>("settings.get");
  const [folder, setFolder] = useState<string | null>(null);
  const usual = settings.data?.services_data_folder ?? settings.data?.services_data_default ?? null;
  // Reverb, the one service here that runs in a project, needs a Laravel one.
  const projects = (sites?.sites ?? []).filter((s) => s.source !== "alias" && s.driver === "laravel");
  const ready = kind !== null && (kind.runs_in_project ? project !== "" : version !== "");
  const offered = (catalog.data?.kinds ?? []).filter((k) => !isDevProcess(k));
  const canAdd = (k: ServiceKind) => k.runs_in_project || k.versions.length > 0;
  const choose = (k: ServiceKind) => {
    setKind(k);
    setVersion(k.versions[0] ?? "");
  };
  useEffect(() => {
    if (!catalog.data) return;
    // One of the user's own may have been changed or forgotten meanwhile.
    const now = catalog.data.kinds.find((k) => k.kind === (kind?.kind ?? chosen));
    if (now && (!kind || now.defined)) choose(now);
    else if (!now && kind) setKind(null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [catalog.data]);
  // The one it opened with may be below what the list shows.
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (chosen && kind?.kind === chosen) list.current?.querySelector('[aria-checked="true"]')?.scrollIntoView?.({ block: "nearest" });
  }, [chosen, kind?.kind]);
  const forget = (k: { kind: string; name?: string }) => confirm(`Forget ${k.name ?? k.kind}?`, ["service", "undefine", k.kind], `Kiln forgot ${k.name ?? k.kind}. The program itself is as it was.`);
  return (
    <JobDialog
      title="Add a service"
      action={kind ? `Add ${kind.name}` : "Add"}
      ready={ready}
      wide
      onClose={onClose}
      work={() =>
        run(
          kind!.runs_in_project
            ? ["service", "add", kind!.kind, "--project", project]
            : ["service", "add", kind!.kind, "--version", version, ...(folder ? ["--data-folder", folder] : [])],
          `${kind!.name} is running.`,
          onLine,
        )
      }
    >
      <p className="mb-3 mt-0">
        {kind?.defined
          ? "Kiln runs it as you said, and knows nothing more of it."
          : "Kiln downloads it once, checks it against a pinned hash, and runs it on this PC only (127.0.0.1)."}
      </p>
      <ReadState read={catalog} what="what Kiln can add" />
      <div ref={list} role="radiogroup" aria-label="Service" onKeyDown={radioKeys} className="grid max-h-[300px] grid-cols-2 gap-2 overflow-auto">
        {offered.map((k) => (
          <button
            key={k.kind}
            type="button"
            role="radio"
            aria-checked={kind?.kind === k.kind}
            tabIndex={(kind ?? offered.find(canAdd))?.kind === k.kind ? 0 : -1}
            disabled={!canAdd(k)}
            onClick={() => choose(k)}
            className={`rounded-lg border px-3 py-2 text-left disabled:opacity-40 ${kind?.kind === k.kind ? "border-ember bg-ember-soft" : "border-line hover:bg-hover"}`}
          >
            <div className="text-sm font-medium text-text">{k.name}</div>
            <div className="truncate text-xs text-text-3" title={k.license}>
              {k.defined ? `your own${k.versions[0] === "local" ? "" : `, ${k.versions[0]}`}` : k.runs_in_project ? "runs in a Laravel project" : k.versions.join(" · ") || "not for this PC yet"}
            </div>
          </button>
        ))}
      </div>
      {catalog.data?.wrong?.map((w) => (
        <p key={w.kind} className="mb-0 mt-3 text-[13px] text-text-2">
          Your own {w.kind} isn't offered, as its file can't be read: {w.why}{" "}
          {onDefine && (
            <>
              <button type="button" className={link} aria-label={`Write ${w.kind} anew`} onClick={() => onDefine(w.kind)}>
                Write it anew…
              </button>{" "}
              <button type="button" className={link} aria-label={`Forget ${w.kind}`} onClick={() => forget(w)}>
                Forget it…
              </button>
            </>
          )}
        </p>
      ))}
      {onDefine && (kind?.defined || !kind) && (
        <p className="mb-0 mt-3 flex gap-4 text-[13px] text-text-2">
          {kind ? (
            <>
              <button type="button" className={link} onClick={() => onDefine(kind.kind)}>
                Change how {kind.name} runs…
              </button>
              <button type="button" className={link} onClick={() => forget(kind)}>
                Forget {kind.name}…
              </button>
            </>
          ) : (
            <button type="button" className={link} onClick={() => onDefine()}>
              Not here? Run a program of your own…
            </button>
          )}
        </p>
      )}
      {kind && !kind.runs_in_project && !kind.defined && (
        // The licence level with the select box, not with its label (the third run's point 10).
        <div className="mt-4 flex items-end gap-4">
          {/* The select keeps its width: a long licence squeezed "8.10.3" to "8" (P4G-10). */}
          <Select label="Version" className="w-[120px] shrink-0" value={version} onChange={(e) => setVersion(e.target.value)} options={kind.versions.map((v) => ({ value: v, label: v }))} />
          <span className="flex min-h-8 min-w-0 items-center text-xs text-text-3">{kind.license}</span>
        </div>
      )}
      {kind && !kind.runs_in_project && usual && (
        <div className="mt-3 flex items-baseline gap-3 text-[13px]">
          <span className="min-w-0 text-text-2">
            Its data and log go in a folder of its own in <span className="break-all font-mono text-[12px] text-text">{folder ?? usual}</span>
          </span>
          <button
            type="button"
            className="shrink-0 text-text-2 underline decoration-dotted underline-offset-2 hover:text-ember"
            onClick={async () => {
              const chosen = await pickFolder(`Where ${kind.name} keeps its data`);
              if (chosen) setFolder(chosen);
            }}
          >
            Change…
          </button>
          {folder && (
            <button type="button" className="shrink-0 text-text-2 underline decoration-dotted underline-offset-2 hover:text-ember" onClick={() => setFolder(null)}>
              Use the usual folder
            </button>
          )}
        </div>
      )}
      {kind?.runs_in_project && (
        <div className="mt-4">
          {projects.length ? (
            <Select
              label="In the project"
              value={project}
              onChange={(e) => setProject(e.target.value)}
              options={[{ value: "", label: "Choose a site" }, ...projects.map((s) => ({ value: s.project, label: s.host }))]}
            />
          ) : (
            <p className="m-0">It runs inside a Laravel project: link one first.</p>
          )}
        </div>
      )}
      {progress && (
        <div className="mt-4">
          <Meter label={progress.label} value={progress.done} max={progress.total ?? Math.max(progress.done, 1)} display={`${(progress.done / 1_048_576).toFixed(1)} MB`} />
        </div>
      )}
    </JobDialog>
  );
}

function LogsDialog({ instance, onClose }: { instance: Instance; onClose: () => void }) {
  const logs = useRead<ServiceLogs>("services.logs", { name: instance.name, lines: 300 });
  return (
    <Dialog open wide onClose={onClose} title={`${instance.name}'s log`} footer={<Button onClick={onClose}>Close</Button>}>
      <ReadState read={logs} what="its log" />
      {logs.data && logs.data.files.length === 0 && <p className="m-0">It hasn't written anything yet.</p>}
      {logs.data?.files.map((f) => (
        <div key={f.path} className="mb-3">
          <div className="mb-1 font-mono text-xs text-text-3">{f.path}</div>
          <pre tabIndex={0} className="m-0 max-h-[360px] overflow-auto rounded-lg border border-line p-3 font-mono text-xs leading-[18px] whitespace-pre-wrap break-words text-text">
            {f.lines.join("\n")}
          </pre>
        </div>
      ))}
    </Dialog>
  );
}

export function PortsDialog({ instance, onClose }: { instance: Instance; onClose: () => void }) {
  const { run } = useChanges();
  const [ports, setPorts] = useState<Record<string, string>>(Object.fromEntries(Object.entries(instance.ports).map(([r, p]) => [r, String(p)])));
  const valid = Object.values(ports).every((p) => /^\d{1,5}$/.test(p) && Number(p) > 0 && Number(p) < 65536);
  const changed = Object.entries(ports).filter(([role, p]) => String(instance.ports[role]) !== p);
  return (
    <JobDialog
      title={`${instance.name}'s ports`}
      action="Change"
      ready={valid && changed.length > 0}
      onClose={onClose}
      work={() => run(["service", "port", instance.name, ...changed.map(([role, p]) => `${role}=${p}`)], `${instance.name} uses its new ports; .env files wired to it need wiring again.`)}
    >
      <p className="mt-0">Kiln restarts it on the new ports. Sites wired to it keep the old ones until they are wired again.</p>
      <div className="grid grid-cols-2 gap-4">
        {Object.keys(ports).map((role) => (
          <TextField
            key={role}
            label={role}
            mono
            value={ports[role]}
            onChange={(e) => setPorts({ ...ports, [role]: e.target.value })}
            error={/^\d{1,5}$/.test(ports[role]) ? undefined : "A port number."}
          />
        ))}
      </div>
    </JobDialog>
  );
}

/** What wiring a site changes, in words (ADR 0045, ADR 0082). */
export function wireText(driver: string | undefined, kind: string): string {
  const after = ", and shows them before changing anything. History can undo it.";
  if (driver === "wordpress") return `Kiln sets the constants in the site's wp-config.php${after}${kind === "redis" ? " WordPress uses them with the Redis Object Cache plugin." : ""}`;
  if (driver === "wordpress-bedrock") return `Kiln sets WordPress's keys in the site's .env${after}`;
  return `Kiln sets the keys in the site's .env${after}`;
}

/** `moving`: from one server of a kind to another, so what the site uses it for stays as it is. */
export function WireDialog({ instance, sites, project: fixed, database: chosen = "", moving = false, onClose }: { instance: Instance; sites?: SitesList; project?: string; database?: string; moving?: boolean; onClose: () => void }) {
  const { confirm } = useChanges();
  // From a site's own page the site is known (P4D-08).
  const [project, setProject] = useState(fixed ?? "");
  const [database, setDatabase] = useState(chosen);
  const [redis, setRedis] = useState({ cache: !moving, session: false, queue: !moving });
  const list = (sites?.sites ?? []).filter((s) => s.source !== "alias" && !s.tool);
  const site = list.find((s) => s.project === project);
  const db = instance.databases && database ? databaseName(database) : null;
  const ready = Boolean(site) && (!database || db !== null);
  // WordPress keeps its settings as constants in wp-config.php, Bedrock in .env under WordPress's names (ADR 0082).
  const wordpress = site?.driver === "wordpress" || site?.driver === "wordpress-bedrock";
  return (
    <JobDialog
      title={`Wire a site to ${instance.name}`}
      action="Show the changes"
      ready={ready}
      onClose={onClose}
      work={async () =>
        confirm(
          `Point ${site!.host} at ${instance.name}?`,
          [
            "env",
            "use",
            instance.name,
            "--project",
            site!.project,
            ...(db ? ["--database", db] : []),
            ...(instance.kind === "redis" && !wordpress ? (["cache", "session", "queue"] as const).filter((k) => redis[k]).map((k) => `--${k}`) : []),
          ],
          `${site!.host} uses ${instance.name} now.`,
        )
      }
    >
      <p className="mt-0">{wireText(site?.driver, instance.kind)}</p>
      {!fixed && (
        <Select label="Site" className="w-full" value={project} onChange={(e) => setProject(e.target.value)} options={[{ value: "", label: "Choose a site" }, ...list.map((s) => ({ value: s.project, label: s.host }))]} />
      )}
      {instance.databases && (
        <TextField
          className="mt-4"
          label="Database"
          placeholder={site ? site.project.split(/[\\/]/).pop() : "the folder's name"}
          value={database}
          onChange={(e) => setDatabase(e.target.value)}
          hint="Made if it doesn't exist. Empty: the project folder's name."
          error={database && !db ? "Letters, digits and underscores." : undefined}
        />
      )}
      {instance.kind === "redis" && !wordpress && !moving && (
        <div className="mt-4 flex flex-col gap-3">
          <Switch checked={redis.cache} onChange={(v) => setRedis({ ...redis, cache: v })} label="Laravel's cache" />
          <Switch checked={redis.session} onChange={(v) => setRedis({ ...redis, session: v })} label="Sessions" />
          <Switch checked={redis.queue} onChange={(v) => setRedis({ ...redis, queue: v })} label="Queues" />
        </div>
      )}
    </JobDialog>
  );
}

export function DumpDialog({ instance, database: chosen = "", onClose }: { instance: Instance; database?: string; onClose: () => void }) {
  const { run } = useChanges();
  const [database, setDatabase] = useState(chosen);
  const db = database ? databaseName(database) : null;
  return (
    <JobDialog
      title={`Dump from ${instance.name}`}
      action="Choose where to save…"
      ready={!database || db !== null}
      onClose={onClose}
      work={async () => {
        const stamp = new Date().toISOString().slice(0, 10);
        const file = await pickSave("Save the dump", `${instance.name}-${db ?? "all"}-${stamp}.sql`);
        return file !== null && run(["db", "dump", instance.name, ...(db ? [db] : []), "--output", file], `Wrote ${file}.`);
      }}
    >
      <p className="mt-0">SQL from {instance.name}'s own dump tool. It never overwrites a file.</p>
      <TextField label="Database" placeholder="every database" value={database} onChange={(e) => setDatabase(e.target.value)} error={database && !db ? "Letters, digits and underscores." : undefined} />
    </JobDialog>
  );
}

export function RestoreDialog({ instance, onClose }: { instance: Instance; onClose: () => void }) {
  const { confirm } = useChanges();
  const [database, setDatabase] = useState("");
  const db = database ? databaseName(database) : null;
  return (
    <JobDialog
      title={`Restore into ${instance.name}`}
      action="Choose the .sql file…"
      ready={!database || db !== null}
      onClose={onClose}
      work={async () => {
        const file = await pickSql("Choose a dump to restore");
        // Kiln says what it would replace, then asks (I-116).
        return file !== null && confirm(`Restore into ${db ?? instance.name}?`, ["db", "restore", instance.name, file, ...(db ? [db] : [])], `Restored ${file} into ${instance.name}.`);
      }}
    >
      <p className="mt-0">Loads a .sql dump. A database named here is made if it doesn't exist.</p>
      <TextField label="Into the database" placeholder="as the dump says" value={database} onChange={(e) => setDatabase(e.target.value)} error={database && !db ? "Letters, digits and underscores." : undefined} />
    </JobDialog>
  );
}

export function RemoveDialog({ instance, onClose }: { instance: Instance; onClose: () => void }) {
  const { run } = useChanges();
  const [deleteData, setDeleteData] = useState(false);
  return (
    <JobDialog
      title={`Remove ${instance.name}?`}
      action={deleteData ? "Remove it and its data" : "Remove it"}
      ready
      onClose={onClose}
      work={() => run(["service", "remove", instance.name, ...(deleteData ? ["--delete-data"] : [])], `Removed ${instance.name}${deleteData ? " and its data" : "; its data is kept"}.`)}
    >
      <p className="mt-0">
        Kiln stops it and forgets it.{instance.used_by.length ? ` ${instance.used_by.join(", ")} use it.` : ""} Its data stays on disk unless you delete it too.
      </p>
      <Switch checked={deleteData} onChange={setDeleteData} label="Delete its data too" description="This can't be undone: dump a database first if you need it." />
    </JobDialog>
  );
}
