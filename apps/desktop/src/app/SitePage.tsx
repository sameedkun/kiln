import { useState } from "react";
import { ArrowLeft16Regular, Code16Regular, Folder16Regular, MoreHorizontal16Regular, Open16Regular } from "@fluentui/react-icons";
import { BarChart } from "../components/BarChart";
import { Button } from "../components/Button";
import { Dialog } from "../components/Dialog";
import { Chips } from "../components/Chips";
import { Menu } from "../components/Menu";
import { Notice } from "../components/Notice";
import { Page } from "../components/Page";
import { Detail, Row, RowName, Section } from "../components/Rows";
import { Select } from "../components/Select";
import { SettingRow } from "../components/SettingRow";
import { Status } from "../components/Status";
import { Switch } from "../components/Switch";
import { Tabs } from "../components/Tabs";
import { Tag } from "../components/Tag";
import { useToast } from "../components/Toast";
import { TextField } from "../components/TextField";
import { call, message, openFolder, runJob, type EditorInfo, type EnvShow, type GitBranches, type Instance, type LogSources, type RequestsList, type PhpList, type ServicesList, type Site, type SiteRequests, type SiteDatabase, type SitesList } from "./api";
import { progressText, useChanges } from "./Change";
import { downLabel, mainPort, serviceState } from "./Home";
import { WireDialog } from "./ServicesPage";
import { LogPanel } from "./LogsPage";
import { useRead } from "./hooks";
import { SiteQueries } from "./Queries";
import { SiteQueue } from "./Queue";
import { ReadState } from "./ReadState";
import { framework, frameworkId, unlinkText } from "./SitesPage";
import { FrameworkMark } from "../components/FrameworkMark";
import { SiteAppRow } from "./SiteApp";
import { SiteCheck } from "./SiteCheck";
import { ConfigEditor } from "./ConfigEditor";
import { SiteCommands } from "./SiteCommands";
import { SiteNames } from "./SiteNames";
import { duration } from "./words";

const minor = (version: string) => version.split(".").slice(0, 2).join(".");

/** Where a site's PHP comes from, in words. */
function phpWhy(site: Site): string {
  const php = site.php;
  if (!php) return "No PHP: Kiln serves the files as they are.";
  if (!php.version) return "No PHP is installed yet: install one on the PHP page.";
  if (php.pinned && php.fell_back) return `It asks for ${php.pinned}, which isn't installed, so it uses the default.`;
  if (php.pinned && php.asked_by === "composer.json") return `Its composer.json doesn't allow the default, so it uses ${php.pinned}.`;
  if (php.pinned && php.asked_by && php.asked_by !== "pin") return `Its ${php.asked_by} asks for ${php.pinned}.`;
  if (php.pinned && php.from_project) return `Its kiln.toml asks for ${php.pinned}.`;
  if (php.pinned) return `Pinned to ${php.pinned} on this PC.`;
  return "The default: neither its kiln.toml nor this page picks another.";
}

/** Where a site's Node comes from, in words. */
function nodeWhy(site: Site): string {
  const node = site.node;
  if (!node.version) return node.asks_for ? `${node.asked_by} asks for ${node.asks_for}; Kiln has no Node installed.` : "Kiln has no Node installed.";
  if (node.asked_by && node.fell_back) return `${node.asked_by} asks for ${node.asks_for}, which isn't installed, so the default.`;
  if (node.asked_by) return `${node.asked_by} asks for ${node.asks_for}.`;
  return "The default: no kiln.toml, .nvmrc or .node-version asks for another.";
}

// One site (ADR 0055): how it runs, where it is, and what can change.
export function SitePage({ host, go }: { host: string; go: (page: string) => void }) {
  const sites = useRead<SitesList>("sites.list");
  const php = useRead<PhpList>("php.list");
  // Without Kiln's certificate authority, HTTPS needs setting up first.
  const ca = useRead<{ intermediate_days_left: number | null }>("ca.status");
  const caReady = ca.data ? ca.data.intermediate_days_left !== null : true;
  const { run, ask, confirm, open, names } = useChanges();
  const [tab, setTab] = useState("overview");
  // The log the Logs tab shows: a file of the app's or one of its processes' (ADR 0069).
  const [logSource, setLogSource] = useState<string | null>(null);
  // Switching PHP starts the other version's workers and reloads the web server: seconds.
  const [switching, setSwitching] = useState(false);
  const site = sites.data?.sites.find((s) => s.host === host);
  const editor = useRead<EditorInfo>("editor.get");
  const using = editor.data?.found.find((f) => f.id === editor.data?.using);

  const back = <Button variant="quiet" aria-label="Back to Sites" icon={<ArrowLeft16Regular />} onClick={() => go("sites")} />;
  if (sites.data && !site) {
    return (
      <Page title={host} leading={back}>
        <p className="m-0 text-[13px] text-text-2">Kiln doesn't serve {host} any more.</p>
      </Page>
    );
  }
  if (!site) {
    return (
      <Page title={host} leading={back}>
        <ReadState read={sites} what={host} />
      </Page>
    );
  }

  const lines = [...new Set((php.data?.versions ?? []).filter((v) => v.installed).map((v) => minor(v.version)))];
  const current = site.php?.pinned && !site.php.fell_back ? minor(site.php.pinned) : "default";
  const facts: [string, string][] = [
    ["Address", site.url],
    ["Folder", site.project],
    ...(site.app ? [] : [["Served from", site.document_root] as [string, string]]),
    ["Found", site.source === "parked" ? `in the parked folder ${site.parked_in}` : site.source === "link" ? "linked on its own" : "an alias in its kiln.toml"],
  ];

  return (
    <Page
      title={site.host}
      leading={back}
      after={
        <>
          <FrameworkMark framework={frameworkId(site)} label={framework(site)} />
          <Tag>{framework(site)}</Tag>
        </>
      }
      actions={
        <>
          <Button variant="quiet" aria-label="Open the folder" title="Open the folder" icon={<Folder16Regular />} onClick={() => openFolder(site.host)} />
          {using && (
            <Button icon={<Code16Regular />} onClick={() => run(["code", site.host], `Opened ${site.host} in ${using.name}.`)}>
              Open in {using.name}
            </Button>
          )}
          <Button aria-label={`Open ${site.host}`} title={site.url} icon={<Open16Regular />} onClick={() => open(site.host)}>
            Open
          </Button>
        </>
      }
    >
      {!site.in_hosts && (
        <Notice
          tone="attention"
          title={`Browsers can't find ${site.host} by name yet`}
          actions={
            <Button variant="ink" onClick={names}>
              Set it up…
            </Button>
          }
        >
          Its name has to reach this PC. Kiln can answer every site's name itself, with one administrator approval, after which new sites work at once; or write this name to the hosts file.
        </Notice>
      )}

      <Tabs
        tabs={[
          { id: "overview", label: "Overview" },
          { id: "requests", label: "Requests" },
          ...(site.driver === "laravel" ? [{ id: "queries", label: "Queries" }] : []),
          { id: "logs", label: "Logs" },
          ...(site.app ? [] : [{ id: "dumps", label: "Dumps" }]),
          ...(site.driver === "laravel" ? [{ id: "queue", label: "Queue" }] : []),
          { id: "env", label: ".env" },
          ...(site.php ? [{ id: "commands", label: "Commands" }] : []),
          { id: "check", label: "Check" },
        ]}
        current={tab}
        onSelect={setTab}
      >
      {/* Kept mounted while hidden, so a running command and its output survive a tab switch (ADR 0084 §5). */}
      {site.php && (
        <div hidden={tab !== "commands"}>
          <SiteCommands site={site} />
          {site.driver === "laravel" && (
            <section aria-labelledby="tinker" className="mt-8 border-t border-line pt-5">
              <h2 id="tinker" className="m-0 mb-3 text-sm font-semibold">
                Tinker
              </h2>
              <SiteTinker site={site} />
            </section>
          )}
        </div>
      )}
      {tab === "commands" ? null : tab === "check" ? (
        <SiteCheck site={site} />
      ) : tab === "queries" ? (
        <SiteQueries site={site} />
      ) : tab === "queue" ? (
        <SiteQueue site={site} onWorker={() => setTab("overview")} />
      ) : tab === "env" ? (
        <SiteEnv site={site} />
      ) : tab === "requests" ? (
        <SiteRequestsTab host={site.host} />
      ) : tab === "logs" ? (
        <SiteLog site={site} first={logSource} onChoose={setLogSource} />
      ) : tab === "dumps" ? (
        <SiteDumps site={site} />
      ) : (
      <>
      <Section title="How it runs">
        {site.app && (
          <SiteAppRow
            site={site}
            app={site.app}
            reload={sites.reload}
            onLog={(source) => {
              setLogSource(source);
              setTab("logs");
            }}
          />
        )}
        {(!site.app || site.php) && (
        <SettingRow
          title={site.php ? (site.php.version ? `PHP ${site.php.version}` : "PHP") : "Static files"}
          control={
            site.php && (
              <Select
                hideLabel
                label="PHP version"
                value={current}
                disabled={switching || site.source === "alias" || lines.length === 0}
                onChange={async (e) => {
                  const v = e.target.value;
                  setSwitching(true);
                  if (v === "default") await run(["unisolate", site.host], `${site.host} uses the default PHP now.`);
                  else await run(["isolate", v, site.host], `${site.host} uses PHP ${v} now.`);
                  setSwitching(false);
                }}
                options={[{ value: "default", label: "Default" }, ...lines.map((l) => ({ value: l, label: `PHP ${l}` }))]}
              />
            )
          }
        >
          <span aria-live="polite">
            {switching ? "Switching: starting that version's workers…" : `${phpWhy(site)}${site.source === "alias" ? " An alias follows its main site." : ""}`}
          </span>
        </SettingRow>
        )}
        {site.node.used !== false && <SettingRow title={site.node.version ? `Node ${site.node.version}` : "Node"}>{nodeWhy(site)}</SettingRow>}
        <SettingRow
          title="HTTPS"
          control={
            caReady || site.secure ? (
              <Switch
                hideLabel
                label="HTTPS"
                checked={site.secure}
                onChange={(on) => run([on ? "secure" : "unsecure", site.host], `${site.host} is served over ${on ? "HTTPS" : "HTTP"} now${site.driver === "laravel" ? "; an APP_URL on it follows" : ""}.`)}
              />
            ) : (
              <Button
                size="sm"
                onClick={async () => {
                  if (await run(["ca", "init"], "Kiln's certificate authority is set up.")) {
                    confirm("Trust Kiln's certificate authority?", ["ca", "trust"], "Windows trusts Kiln's certificates now: turn HTTPS on.");
                  }
                }}
              >
                Set up HTTPS…
              </Button>
            )
          }
        >
          {caReady || site.secure ? `With Kiln's own certificate.${site.driver === "laravel" ? " An APP_URL on this name follows the switch, and" : ""} History can undo it.` : "Needs Kiln's certificate authority, set up once for every site."}
        </SettingRow>
        <SiteRequestsRow host={site.host} onShow={() => setTab("requests")} />
      </Section>

      <SiteServices site={site} go={go} />

      <SiteProcesses
        site={site}
        onLog={(source) => {
          setLogSource(source);
          setTab("logs");
        }}
      />

      <SiteGit site={site} go={go} />
      <SiteNames site={site} />
      <SiteShare site={site} />

      <Section title="Where it is">
        {facts.map(([label, value]) => (
          <Row key={label} columns="140px 1fr">
            <span className="text-[13px] text-text-2">{label}</span>
            <span className="font-mono text-xs break-all">{value}</span>
          </Row>
        ))}
      </Section>

      {site.source === "link" && (
        <Button
          onClick={() =>
            ask(`Unlink ${site.host}?`, unlinkText(site.project), "Unlink", ["unlink", site.host], `Unlinked ${site.host}.`)
          }
        >
          Unlink {site.host}
        </Button>
      )}
      {site.source === "parked" && <p className="m-0 px-1 text-[13px] text-text-2">It's served because its folder is in {site.parked_in}. Moving it out, or unparking that folder, stops it.</p>}
      </>
      )}
      </Tabs>
    </Page>
  );
}

/** The services this site's .env points at (ADR 0056 §5). */
function SiteServices({ site, go }: { site: Site; go: (page: string) => void }) {
  const services = useRead<ServicesList>("services.list");
  const sites = useRead<SitesList>("sites.list");
  const [picking, setPicking] = useState(false);
  const [chosen, setChosen] = useState<Instance | null>(null);
  const used = (services.data?.instances ?? []).filter((i) => i.used_by.includes(site.host));
  // What a site's .env can point at: Kiln's services, not other projects' processes.
  const usable = (services.data?.instances ?? []).filter((i) => !i.project && i.env.length > 0);
  // A .env with Laravel's keys: Laravel sites only (WordPress and Bedrock keep theirs elsewhere).
  const laravel = site.driver === "laravel";
  return (
    <Section
      title="Services"
      meta={laravel ? "from its .env" : "Kiln wires Laravel sites; this one keeps its own settings"}
      action={
        laravel && (
          <Button variant="quiet" size="sm" onClick={() => setPicking(true)} disabled={usable.length === 0} title={usable.length ? undefined : "Add a service on the Services page first"}>
            Use a service…
          </Button>
        )
      }
    >
      {picking && (
        <PickService
          instances={usable}
          onPick={(i) => {
            setPicking(false);
            setChosen(i);
          }}
          onClose={() => setPicking(false)}
          onAdd={() => go("services")}
        />
      )}
      {chosen && <WireDialog instance={chosen} sites={sites.data} project={site.project} onClose={() => setChosen(null)} />}
      {services.data && used.length === 0 && <li className="border-b border-line px-1 py-4 text-[13px] text-text-2">Its .env doesn't point at any of Kiln's services.</li>}
      {used.map((i) => (
        <Row key={i.name} columns="minmax(160px,1fr) 1fr 140px">
          <RowName>
            <button type="button" className="hover:underline" onClick={() => go(`service:${i.name}`)}>
              {i.name}
            </button>{" "}
            <span className="figures text-[12.5px] font-normal text-text-2">{i.version}</span>
          </RowName>
          <Detail mono>{mainPort(i) ? `:${mainPort(i)}` : ""}</Detail>
          <span className="flex justify-end">
            <Status state={serviceState(i)} label={i.enabled && !i.running ? downLabel(i) : undefined} />
          </span>
        </Row>
      ))}
    </Section>
  );
}

/** A project's development processes, by kind (ADR 0060). */
export const processes: { kind: string; label: string; what: string; laravel: boolean }[] = [
  { kind: "queue", label: "Queue worker", what: "Runs queued jobs (php artisan queue:listen), picking up code changes.", laravel: true },
  { kind: "scheduler", label: "Scheduler", what: "Runs the schedule every minute (php artisan schedule:work).", laravel: true },
  { kind: "vite", label: "Vite", what: "Serves scripts and styles with hot reload, from the project's node_modules.", laravel: false },
  { kind: "dumps", label: "Dumps", what: "Collects dump() output here instead of in the page (its .env sends it), shown in the Dumps tab.", laravel: true },
  { kind: "stripe", label: "Stripe webhooks", what: "Forwards Stripe's test events to the site's /stripe/webhook (stripe listen), with the STRIPE_SECRET in its .env. Its signing secret is in its log.", laravel: true },
];

/** The queue worker, scheduler and Vite for this site's project: started here, kept up by Kiln. */
/** The most queue workers a site runs (ADR 0069 §2). */
const MOST_WORKERS = 8;

/**
 * A site's process instances in the order of `processes`, each with the name the page shows:
 * "Queue worker", "Queue worker 2", … (ADR 0069 §1).
 */
export function siteInstances(instances: Instance[], project: string): { instance: Instance; label: string }[] {
  return [{ kind: "app", label: "Its own app" }, ...processes].flatMap((p) =>
    instances
      .filter((i) => i.kind === p.kind && i.project === project)
      .sort((a, b) => a.name.length - b.name.length || a.name.localeCompare(b.name, undefined, { numeric: true }))
      .map((instance, n) => ({ instance, label: n === 0 ? p.label : `${p.label} ${n + 1}` })),
  );
}

/** The name for one more queue worker: the first one's name and the next free number. */
export function nextWorkerName(workers: Instance[]): string | null {
  const base = workers[0]?.name;
  if (!base) return null;
  for (let n = 2; n <= MOST_WORKERS; n++) {
    if (!workers.some((w) => w.name === `${base}-${n}`)) return `${base}-${n}`;
  }
  return null;
}

function SiteProcesses({ site, onLog }: { site: Site; onLog: (source: string) => void }) {
  const services = useRead<ServicesList>("services.list");
  const { run, ask, confirm } = useChanges();
  if (site.source === "alias") return null;
  const shown = processes.filter((p) => !p.laravel || site.driver === "laravel");
  return (
    <Section title="Dev processes" meta="Kiln keeps the ones you start running">
      {shown.map((p) => {
        const all = siteInstances(services.data?.instances ?? [], site.project)
          .filter((x) => x.instance.kind === p.kind)
          .map((x) => x.instance);
        const instance = all[0];
        // Workers the supervisor keeps restarting (I-94): any of them, not only the first.
        const crashing = all.filter((w) => w.failing).length;
        const port = instance && Object.values(instance.ports)[0];
        const lower = p.label.toLowerCase();
        const toggle = instance
          ? async () => {
              // Start and Stop act on every worker (ADR 0069 §3).
              // One command and one toast for them all, not one per worker (the fifth run's point 9).
              const verb = instance.enabled ? "stop" : "start";
              const names = all.filter((i) => i.enabled === instance.enabled).map((i) => i.name);
              await run(["service", verb, ...names], toggledText(instance.enabled ? "Stopped" : "Started", names, lower, site.host));
            }
          : async () => {
              if (!(await run(["service", "add", p.kind, "--project", site.project], `The ${lower} runs for ${site.host} now.`))) return;
              // A process with .env keys (the dump server) is wired through its preview.
              if (p.kind !== "dumps") return;
              const now = await call<ServicesList>("services.list").catch(() => null);
              const added = now?.instances.find((i) => i.kind === p.kind && i.project === site.project);
              if (added) confirm(`Send ${site.host}'s dumps to Kiln?`, ["env", "use", added.name], `${site.host}'s dump() output shows in its Dumps tab now.`);
            };
        const next = p.kind === "queue" ? nextWorkerName(all) : null;
        const last = all.length > 1 ? all[all.length - 1] : null;
        return (
          <Row
            key={p.kind}
            // The row's own menu, in a column of its own (the third run's point 14).
            columns="minmax(110px,1fr) minmax(170px,2.2fr) 190px 32px"
            actions={
              instance ? (
                <Menu
                  label={`More for the ${lower}`}
                  trigger={(props) => <Button variant="quiet" size="sm" aria-label={`More for the ${lower}`} icon={<MoreHorizontal16Regular />} {...props} />}
                  items={[
                    { label: "Show its log", onSelect: () => onLog(`service:${instance.name}`) },
                    // With several workers, "−" takes them away one at a time first.
                    ...(all.length === 1
                      ? [
                          {
                            label: "Remove…",
                            danger: true,
                            groupStart: true,
                            onSelect: () => ask(`Remove ${instance.name}?`, `Kiln stops running the ${lower} for ${site.host}. The project stays as it is.`, "Remove", ["service", "remove", instance.name], `Removed ${instance.name}.`),
                          },
                        ]
                      : []),
                  ]}
                />
              ) : (
                <span />
              )
            }
          >
            <span className="text-sm font-semibold">{p.label}</span>
            <span className="text-[12.5px] text-text-2">
              {p.what}
              {port ? <span className="figures"> On 127.0.0.1:{port}.</span> : null}
              {p.kind === "queue" && instance && (
                <span className="mt-1.5 flex items-center gap-2">
                  <span className="figures text-text">
                    {all.length} worker{all.length === 1 ? "" : "s"}
                  </span>
                  <Button
                    size="sm"
                    variant="quiet"
                    aria-label="One worker fewer"
                    disabled={!last}
                    onClick={() => last && run(["service", "remove", last.name], workersText(site.host, all.length - 1, instance.enabled))}
                  >
                    −
                  </Button>
                  <Button
                    size="sm"
                    variant="quiet"
                    aria-label="One more worker"
                    disabled={!next}
                    // A stopped group stays stopped: the new worker starts with the others (P4G-08).
                    onClick={() =>
                      next &&
                      run(["service", "add", "queue", "--project", site.project, "--name", next, ...(instance.enabled ? [] : ["--stopped"])], workersText(site.host, all.length + 1, instance.enabled))
                    }
                  >
                    +
                  </Button>
                </span>
              )}
            </span>
            <span className="flex items-center justify-end gap-3">
              {instance ? (
                <Status state={instance.running && !crashing ? "running" : instance.enabled ? "attention" : "stopped"} label={processLabel(instance, crashing, all.length)} />
              ) : (
                <span className="text-[12.5px] text-text-3">Off</span>
              )}
              {services.data && (
                <Button size="sm" aria-label={`${instance?.enabled ? "Stop" : "Start"} the ${lower}`} onClick={toggle}>
                  {instance?.enabled ? "Stop" : "Start"}
                </Button>
              )}
            </span>
          </Row>
        );
      })}
    </Section>
  );
}

/** What a change of the queue's worker count did: run now, or kept for its next start. */
export function workersText(host: string, count: number, running: boolean): string {
  const workers = `${count} queue worker${count === 1 ? "" : "s"}`;
  return running ? `${host} runs ${workers} now.` : `${host} has ${workers}, stopped: Start runs them.`;
}

/** A dev process row's state words: who keeps crashing (I-94), else whether it should run but doesn't. */
export function processLabel(first: Instance, crashing: number, count: number): string | undefined {
  if (crashing) return crashing === count ? "Keeps crashing" : `${crashing} of ${count} keep crashing`;
  return first.enabled && !first.running ? downLabel(first) : undefined;
}

/** One toast for starting or stopping a process's instances: by name for one, counted for more. */
export function toggledText(verb: "Started" | "Stopped", names: string[], label: string, host: string): string {
  if (names.length <= 1) return `${verb} ${names[0] ?? label}.`;
  const what = label === "queue worker" ? "queue workers" : `${label} instances`;
  return `${verb} ${host}'s ${names.length} ${what}.`;
}

/** The hour labels under a day's chart: every sixth hour, as a clock time. */
export function hourLabels(now: Date): string[] {
  return Array.from({ length: 24 }, (_, i) => {
    const at = new Date(now.getTime() - (23 - i) * 3_600_000);
    return i % 6 === 5 ? `${String(at.getHours()).padStart(2, "0")}:00` : "";
  });
}

const requestCount = (n: number) => `${n.toLocaleString()} request${n === 1 ? "" : "s"}`;
const sum = (list: number[]) => list.reduce((n, x) => n + x, 0);

/**
 * A site's requests in a line: the last day's, then how fast. Each figure says its own time:
 * only the hourly counts are of the last 24 hours, the rest is of all the log still holds.
 */
export function requestsLine(r: SiteRequests): { day: string; failed: number; typical: string } {
  const day = r.hours ? sum(r.hours) : null;
  const since = new Date(r.since * 1000).toLocaleDateString([], { day: "numeric", month: "short" });
  return {
    day: day === null ? `${r.count.toLocaleString()} since ${since}` : day === 0 ? "None in the last 24 hours" : `${day.toLocaleString()} in the last 24 hours`,
    failed: r.failing_hours ? sum(r.failing_hours) : r.failures,
    typical: `Median ${duration(r.median_ms)} since ${since}.`,
  };
}

function SiteRequestsRow({ host, onShow }: { host: string; onShow: () => void }) {
  const requests = useRead<RequestsList>("requests.get", { host });
  const r = requests.data?.sites.find((s) => s.host === host);
  const line = r && requestsLine(r);
  return (
    <SettingRow
      title="Requests"
      control={
        r && (
          <Button size="sm" onClick={onShow}>
            Show them
          </Button>
        )
      }
    >
      <span className="figures">
        {line ? (
          <>
            {line.day}
            {line.failed > 0 && (
              <>
                , <span className="font-medium text-bad">{line.failed.toLocaleString()} failed</span>
              </>
            )}
            . {line.typical}
          </>
        ) : requests.data ? (
          "None recorded yet: open the site and they show here."
        ) : (
          requests.error
        )}
      </span>
    </SettingRow>
  );
}

/** A site's Git (ADR 0075): its branch to switch, never over uncommitted changes, and its worktrees served as sites. */
function SiteGit({ site, go }: { site: Site; go: (page: string) => void }) {
  const git = useRead<GitBranches>("git.branches", { host: site.host });
  const { run, ask, open } = useChanges();
  const [branch, setBranch] = useState("");
  const [adding, setAdding] = useState(false);
  const [removing, setRemoving] = useState<Worktree | null>(null);
  if (git.error) {
    // Git refuses a folder another Windows account owns: say why, and offer what Git suggests.
    const owned = /dubious ownership/i.test(git.error);
    return (
      <Section title="Git">
        <li className="flex flex-wrap items-center gap-3 border-b border-line px-1 py-4 text-[13px] text-text-2">
          <span className="min-w-0 flex-1">
            {/not a git repository/i.test(git.error)
              ? "Not a Git repository."
              : owned
                ? `Git won't work in ${site.project}: another Windows account owns the folder, and Git refuses such folders unless you trust them (a guard since 2022).`
                : git.error}
          </span>
          {owned && (
            <Button
              size="sm"
              onClick={() =>
                ask(
                  "Trust this folder in Git?",
                  `Kiln adds ${site.project} to the safe.directory list in your own Git config (~/.gitconfig), as Git itself suggests. Only do this for a folder that's yours.`,
                  "Trust it",
                  ["git", "trust", site.host],
                  "Git trusts the folder now.",
                )
              }
            >
              Trust this folder…
            </Button>
          )}
        </li>
      </Section>
    );
  }
  if (!git.data) {
    return (
      <Section title="Git">
        <ReadState as="li" read={git} what="its branches" />
      </Section>
    );
  }
  const g = git.data;
  const target = branch || g.current;
  return (
    <Section
      title="Git"
      meta={g.dirty ? "uncommitted changes" : undefined}
      action={
        <Button variant="quiet" size="sm" onClick={() => setAdding(true)}>
          New worktree…
        </Button>
      }
    >
      <li className="flex flex-wrap items-end gap-3 border-b border-line px-1 py-4">
        <Select label="Branch" value={target} onChange={(e) => setBranch(e.target.value)} options={g.branches.map((b) => ({ value: b, label: b === g.current ? `${b} (current)` : b }))} />
        <Button disabled={target === g.current || g.dirty} onClick={async () => (await run(["git", "switch", site.host, target], `${site.host} is on ${target} now.`)) && setBranch("")}>
          Switch
        </Button>
        {g.dirty && <span className="pb-2 text-xs text-text-3">Commit or stash its changes to switch: Kiln never switches over them.</span>}
      </li>
      {g.worktrees.map((w) => (
        <Row
          key={w.path}
          columns="minmax(140px,1fr) minmax(160px,1.6fr) auto auto"
          actions={
            w.branch && (
              <Button variant="quiet" size="sm" aria-label={`Remove the worktree of ${w.branch}`} onClick={() => setRemoving(w)}>
                Remove…
              </Button>
            )
          }
        >
          <RowName sub={w.path} mono>
            {w.branch ?? "detached"}
          </RowName>
          <span className="text-[12.5px] text-text-2">
            {w.host ? (
              <button type="button" className="hover:underline" onClick={() => go(`site:${w.host}`)}>
                {w.host}
              </button>
            ) : (
              "not served"
            )}
            {w.database && <span className="block truncate text-xs text-text-3" title={databaseName(w.database)}>{`its own database, ${databaseName(w.database)}`}</span>}
          </span>
          <span>{w.host && <Button variant="quiet" size="sm" aria-label={`Open ${w.host}`} icon={<Open16Regular />} onClick={() => open(w.host!)} />}</span>
        </Row>
      ))}
      {adding && <WorktreeDialog site={site} git={g} onClose={() => setAdding(false)} />}
      {removing && <RemoveWorktreeDialog site={site} tree={removing} onClose={() => setRemoving(null)} />}
    </Section>
  );
}

type Worktree = GitBranches["worktrees"][number];

/** A database in words: "shop on mysql-9.7", or an SQLite file's name. */
function databaseName(d: SiteDatabase): string {
  return d.on === "sqlite" ? (d.name.split(/[\\/]/).pop() ?? d.name) : `${d.name} on ${d.on}`;
}

/** The databases a new worktree can have, as `--db` takes them (ADR 0098). */
const worktreeDatabases = (host: string) => [
  { value: "shared", label: `The same one as ${host}`, hint: `What the worktree changes there, ${host} sees too: migrations as well.` },
  { value: "empty", label: "Its own, empty", hint: "Made for it, with the branch's migrations run." },
  { value: "copy", label: `Its own, a copy of ${host}'s`, hint: `Everything ${host} has now. Changing one leaves the other alone.` },
];

/** A job run in its dialog: what it is doing, and why it failed, are shown there and nowhere else. */
function useDialogJob() {
  const [busy, setBusy] = useState(false);
  const [line, setLine] = useState("");
  const [error, setError] = useState("");
  const start = async (args: string[]): Promise<boolean> => {
    setBusy(true);
    setError("");
    setLine("");
    try {
      const end = await runJob(args, "apply", (e) => {
        if (e.type === "progress") setLine(progressText(e));
        else if ((e.type === "step" || e.type === "note") && e.text?.trim()) setLine(e.text.trim());
      });
      if (!end.ok) setError(end.last.message ?? "That didn't work.");
      return end.ok;
    } catch (e) {
      setError(message(e));
      return false;
    } finally {
      setBusy(false);
    }
  };
  const shown = (
    <>
      {busy && (
        <p role="status" className="mb-0 mt-4 truncate text-xs text-text-2" title={line}>
          {line || "Starting…"}
        </p>
      )}
      {error && (
        <p role="alert" className="mb-0 mt-4 whitespace-pre-line text-[13px] text-text">
          {error}
        </p>
      )}
    </>
  );
  return { busy, start, shown };
}

/** Takes a worktree away. A database Kiln made for it stays, unless the switch says otherwise. */
function RemoveWorktreeDialog({ site, tree, onClose }: { site: Site; tree: Worktree; onClose: () => void }) {
  const toast = useToast();
  const { busy, start, shown } = useDialogJob();
  const [drop, setDrop] = useState(false);
  const own = tree.database;
  return (
    <Dialog
      open
      onClose={() => !busy && onClose()}
      title={`Remove the worktree of ${tree.branch}?`}
      footer={
        <>
          <Button onClick={onClose} disabled={busy}>
            Cancel
          </Button>
          <Button
            variant="ink"
            disabled={busy}
            onClick={async () => {
              if (!(await start(["git", "worktree", "remove", site.host, tree.branch!, ...(drop ? ["--delete-database"] : [])]))) return;
              onClose();
              toast({ message: `Removed the worktree of ${tree.branch}.${own ? (drop ? " Its database is deleted; a snapshot is kept." : " Its database is kept.") : ""}` });
            }}
          >
            {busy ? "Removing…" : "Remove"}
          </Button>
        </>
      }
    >
      <p className="m-0">
        Kiln stops serving it, then Git removes {tree.path}, with the files Git ignores there (.env, uploads). Git refuses if it has uncommitted changes. The branch stays.
      </p>
      {own && (
        <div className="mt-4">
          <Switch
            label={`Delete its database too (${databaseName(own)})`}
            description={drop ? "Kiln keeps a snapshot of it first." : "It stays, and is yours to use or delete later."}
            checked={drop}
            onChange={setDrop}
            disabled={busy}
          />
        </div>
      )}
      {shown}
    </Dialog>
  );
}

/** A branch's worktree beside the project, served as <branch>.<site> and ready to use (ADR 0098). */
function WorktreeDialog({ site, git, onClose }: { site: Site; git: GitBranches; onClose: () => void }) {
  const { names } = useChanges();
  const toast = useToast();
  const { busy, start, shown } = useDialogJob();
  const [branch, setBranch] = useState("");
  const [database, setDatabase] = useState("shared");
  const [install, setInstall] = useState(true);
  const { branches } = git;
  const databases = worktreeDatabases(site.host);
  const name = branch.trim();
  const valid = name !== "" && !name.startsWith("-") && !/\s|\.\.|[~^:?*[\\]/.test(name);
  const isNew = valid && !branches.includes(name);
  return (
    <Dialog
      open
      onClose={() => !busy && onClose()}
      title="New worktree"
      footer={
        <>
          <Button onClick={onClose} disabled={busy}>
            Cancel
          </Button>
          <Button
            variant="ink"
            disabled={!valid || busy}
            onClick={async () => {
              const args = ["git", "worktree", "add", site.host, name, ...(isNew ? ["--new"] : []), "--db", database, ...(install ? [] : ["--no-install"])];
              if (!(await start(args))) return;
              onClose();
              toast({ message: `The worktree of ${name} is ready.` });
              names();
            }}
          >
            {busy ? "Making…" : "Make it"}
          </Button>
        </>
      }
    >
      <p className="mb-4 mt-0">A second checkout of a branch, in a folder beside {site.host}'s, served as a site of its own with {site.host}'s settings: work on two branches at once.</p>
      <TextField label="Branch" disabled={busy} list="kiln-branches" placeholder="feature/checkout" value={branch} onChange={(e) => setBranch(e.target.value)} error={branch && !valid ? "Not a branch name Git takes." : undefined} />
      <datalist id="kiln-branches">
        {branches.map((b) => (
          <option key={b} value={b} />
        ))}
      </datalist>
      <p className="mb-0 mt-2 text-xs text-text-3">{isNew ? `A new branch, from the one ${site.host} is on.` : valid ? "An existing branch." : ""}</p>
      {git.shared_only ? (
        <p className="mb-0 mt-4 text-xs text-text-2">
          It uses the same database settings as {site.host}, and can't get a database of its own: {git.shared_only}.
        </p>
      ) : (
        <>
          <Select label="Database" className="mt-4 w-full" disabled={busy} value={database} onChange={(e) => setDatabase(e.target.value)} options={databases.map(({ value, label }) => ({ value, label }))} />
          <p className="mb-0 mt-1.5 text-xs text-text-3">{databases.find((d) => d.value === database)?.hint}</p>
        </>
      )}
      <div className="mt-4">
        <Switch
          label="Install its packages"
          description="Composer, and npm with its build. They run the project's own scripts, and can take a few minutes."
          checked={install}
          onChange={setInstall}
          disabled={busy}
        />
      </div>
      {shown}
    </Dialog>
  );
}

/** Sharing a site through a Cloudflare quick tunnel (ADR 0076): asked for in words, its public address shown while it runs. */
function SiteShare({ site }: { site: Site }) {
  const services = useRead<ServicesList>("services.list");
  const { run, ask } = useChanges();
  const toast = useToast();
  const tunnel = services.data?.instances.find((i) => i.kind === "tunnel" && i.project === site.project);
  if (site.source === "alias" || !services.data) return null;
  return (
    <Section title="Sharing" meta={tunnel || site.lan_url ? "shared: others can open it" : "only this PC can open it"}>
      <li className="flex flex-wrap items-center gap-3 border-b border-line px-1 py-4">
        {tunnel ? (
          <>
            <span className="min-w-0 flex-1 truncate font-mono text-xs" title={tunnel.shared_url ?? undefined}>
              {tunnel.shared_url ?? "Starting the tunnel…"}
            </span>
            {tunnel.shared_url && (
              <Button
                size="sm"
                onClick={() =>
                  navigator.clipboard
                    .writeText(tunnel.shared_url!)
                    .then(() => toast({ message: "Copied the address." }))
                    .catch(() => toast({ message: "Couldn't copy it." }))
                }
              >
                Copy
              </Button>
            )}
            <Button size="sm" onClick={() => run(["share", site.host, "--stop"], `${site.host} isn't shared any more.`)}>
              Stop sharing
            </Button>
          </>
        ) : (
          <>
            <span className="flex-1 text-[13px] text-text-2">A public https address that reaches {site.host} while it's shared, through a Cloudflare quick tunnel. No account needed.</span>
            <Button
              size="sm"
              onClick={() =>
                ask(
                  `Share ${site.host}?`,
                  `Kiln starts a Cloudflare quick tunnel: a random https://….trycloudflare.com address that reaches ${site.host} from anywhere while it's shared. Anyone with the address can open it, so share it only with people you trust, and stop it when you're done. Kiln downloads cloudflared (about 55 MB) the first time.`,
                  "Share it",
                  ["share", site.host],
                  `${site.host} is shared: its address is under Sharing.`,
                )
              }
            >
              Share…
            </Button>
          </>
        )}
      </li>
      <li className="flex flex-wrap items-center gap-3 border-b border-line px-1 py-4">
        {site.lan_url ? (
          <>
            <span className="min-w-0 flex-1 truncate font-mono text-xs" title="On your local network">
              {site.lan_url}
            </span>
            <Button
              size="sm"
              onClick={() =>
                navigator.clipboard
                  .writeText(site.lan_url!)
                  .then(() => toast({ message: "Copied the address." }))
                  .catch(() => toast({ message: "Couldn't copy it." }))
              }
            >
              Copy
            </Button>
            <Button size="sm" onClick={() => run(["share", site.host, "--lan", "--stop"], `${site.host} isn't shared on your network any more.`)}>
              Stop sharing on the network
            </Button>
          </>
        ) : (
          <>
            <span className="flex-1 text-[13px] text-text-2">On your network: phones and PCs on the same Wi-Fi open {site.host} at this PC's address, without a tunnel.</span>
            <Button
              size="sm"
              onClick={() =>
                ask(
                  `Share ${site.host} on your network?`,
                  `Kiln serves ${site.host} on this PC's network address, on a port of its own, until you stop it: anyone on the same network can open it. Windows may ask whether Kiln's web server can use the network; allow private networks only. Kiln adds no firewall rule, and nothing else Kiln serves leaves this PC.`,
                  "Share on the network",
                  ["share", site.host, "--lan"],
                  `${site.host} is shared on your network: its address is under Sharing.`,
                )
              }
            >
              Share on the network…
            </Button>
          </>
        )}
      </li>
    </Section>
  );
}

/** Tinker (ADR 0079): PHP run in the site's app with its PHP, its output shown. */
function SiteTinker({ site }: { site: Site }) {
  const [code, setCode] = useState("");
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<{ ok: boolean; text: string } | null>(null);
  const go = async () => {
    setBusy(true);
    try {
      const end = await runJob(["tinker", site.host, code], "apply");
      const data = end.last.data as { output?: string } | undefined;
      setResult({ ok: end.ok, text: data?.output ?? end.last.message ?? "" });
    } catch (e) {
      setResult({ ok: false, text: message(e) });
    }
    setBusy(false);
  };
  return (
    <div>
      <label htmlFor="tinker-code" className="mb-1.5 block text-[13px] font-medium">
        PHP to run in {site.host}'s app
      </label>
      <textarea
        id="tinker-code"
        value={code}
        onChange={(e) => setCode(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && code.trim() && !busy) void go();
        }}
        rows={5}
        spellCheck={false}
        placeholder="echo App\Models\User::count();"
        className="w-full rounded-lg border border-line bg-transparent p-2.5 font-mono text-xs text-text outline-none focus:border-ember"
      />
      <div className="mt-2 flex items-center gap-3">
        <Button variant="ink" disabled={!code.trim() || busy} onClick={go}>
          {busy ? "Running…" : "Run the code"}
        </Button>
        <span className="text-xs text-text-3">Ctrl+Enter runs it, with php artisan tinker and the site's PHP. It runs in your app: changes it makes are real.</span>
      </div>
      {result && (
        <pre className={`mt-4 max-h-[360px] overflow-auto whitespace-pre-wrap rounded-lg border p-3 font-mono text-xs ${result.ok ? "border-line text-text" : "border-bad text-bad"}`}>
          {result.text || (result.ok ? "It printed nothing: echo or dump() what you want to see." : "(no output)")}
        </pre>
      )}
    </div>
  );
}

/** Which of Kiln's services a site should use (P4D-08), then the same .env preview as from the service's side. */
function PickService({ instances, onPick, onClose, onAdd }: { instances: Instance[]; onPick: (i: Instance) => void; onClose: () => void; onAdd: () => void }) {
  const [name, setName] = useState(instances[0]?.name ?? "");
  const chosen = instances.find((i) => i.name === name);
  return (
    <Dialog
      open
      onClose={onClose}
      title="Use a service"
      footer={
        <>
          <Button onClick={onAdd}>Add a service…</Button>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="ink" disabled={!chosen} onClick={() => chosen && onPick(chosen)}>
            Next
          </Button>
        </>
      }
    >
      <p className="mt-0">Kiln points the site's .env at it, showing the old and new values first.</p>
      <Select label="Service" className="w-full" value={name} onChange={(e) => setName(e.target.value)} options={instances.map((i) => ({ value: i.name, label: `${i.name} (${i.kind} ${i.version})` }))} />
    </Dialog>
  );
}

/** How a site's answers were, by class of status, in words. */
export function answersText(s: NonNullable<SiteRequests["statuses"]>): string {
  const words = { "2xx": "fine (2xx)", "3xx": "redirected or unchanged (3xx)", "4xx": "refused or not found (4xx)", "5xx": "failed (5xx)" };
  return (["2xx", "3xx", "4xx", "5xx"] as const)
    .filter((k) => s[k] > 0)
    .map((k) => `${s[k].toLocaleString()} ${words[k]}`)
    .join(", ");
}

/** How fast the site answers, from the web server's access log (ADR 0065). */
function SiteRequestsTab({ host }: { host: string }) {
  const requests = useRead<RequestsList>("requests.get", { host });
  const r = requests.data?.sites.find((s) => s.host === host);
  const day = sum(r?.hours ?? []);
  const failed = sum(r?.failing_hours ?? []);
  const labels = hourLabels(new Date());
  return (
    <Section
      title="Requests"
      meta={r ? `since ${new Date(r.since * 1000).toLocaleString([], { dateStyle: "medium", timeStyle: "short" })}` : undefined}
      action={
        <Button variant="quiet" size="sm" disabled={requests.loading} onClick={requests.reload}>
          {requests.loading ? "Reading…" : "Read again"}
        </Button>
      }
    >
      <ReadState as="li" read={requests} what="its requests" />
      {requests.data && !r && <li className="border-b border-line px-1 py-4 text-[13px] text-text-2">No requests to {host} recorded yet. Open it, then read again.</li>}
      {r && (
        <>
          <li className="figures border-b border-line px-1 py-4 text-[13px] text-text-2">
            <span className="text-sm font-medium text-text">
              {requestCount(r.count)}: half answered within {duration(r.median_ms)}, 95 in 100 within {duration(r.p95_ms)}.
            </span>
            {r.statuses && <span className="mt-0.5 block">{answersText(r.statuses)}</span>}
          </li>
          {r.hours && day > 0 && (
            <li className="border-b border-line px-1 py-4">
              <BarChart
                label={`The last 24 hours, by hour: ${requestCount(day)}${failed ? `, ${failed.toLocaleString()} failed (in red)` : ""}`}
                bars={r.hours.map((value, i) => ({
                  label: labels[i],
                  title: `${i === 23 ? "This hour" : `${23 - i} h ago`}: ${requestCount(value)}${r.failing_hours?.[i] ? `, ${r.failing_hours[i]} failed` : ""}`,
                  value,
                  bad: r.failing_hours?.[i],
                }))}
              />
            </li>
          )}
          {r.slowest.length > 0 && <li className="px-1 pb-1 pt-4 text-xs font-medium text-text-3">The slowest</li>}
          {r.slowest.map((q, i) => (
            <Row key={`${q.at}-${i}`} columns="90px 56px minmax(160px,1fr) 70px">
              <span className="figures text-right text-[12.5px] font-medium">{duration(q.ms)}</span>
              <span className={`figures text-[12.5px] ${q.status >= 500 ? "text-bad font-medium" : "text-text-2"}`}>{q.status}</span>
              <span className="truncate font-mono text-xs" title={`${q.method} ${q.uri}`}>
                {q.method} {q.uri}
              </span>
              <span className="figures text-right text-xs text-text-3">{new Date(q.at * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" })}</span>
            </Row>
          ))}
        </>
      )}
    </Section>
  );
}

/** What the site's dump() calls sent to its dump server (ADR 0062). */
function SiteDumps({ site }: { site: Site }) {
  const services = useRead<ServicesList>("services.list");
  if (!services.data) return <ReadState read={services} what="its dumps" />;
  const dumps = services.data.instances.find((i) => i.kind === "dumps" && i.project === site.project);
  if (!dumps) {
    return (
      <p className="m-0 px-1 text-[13px] text-text-2">
        Start Dumps under Dev processes on the Overview tab: dump() output from {site.host} then shows here, with the file and line it came from, instead of in the page.
      </p>
    );
  }
  return <LogPanel source={`service:${dumps.name}`} label={`${site.host}'s dumps`} />;
}

/**
 * The site's logs (ADR 0069 §1): its app's files in storage/logs (newest laravel*.log first,
 * ADR 0059 §4), then each of its processes' logs.
 */
function SiteLog({ site, first, onChoose }: { site: Site; first: string | null; onChoose: (source: string) => void }) {
  const sources = useRead<LogSources>("logs.sources");
  const services = useRead<ServicesList>("services.list");
  const main = `site:${site.host}`;
  const all = sources.data?.sources ?? [];
  // The site's own files: "site:<host>" and "site:<host>/<file>".
  const files = all.filter((s) => s.id === main || s.id.startsWith(`${main}/`));
  const procs = siteInstances(services.data?.instances ?? [], site.project).flatMap((p) => {
    const source = all.find((s) => s.id === `service:${p.instance.name}` || s.id.startsWith(`service:${p.instance.name}/`));
    return source ? [{ label: p.label, source }] : [];
  });
  const chosen = first ?? files[0]?.id ?? procs[0]?.source.id ?? null;
  const isApp = chosen === null || chosen === main || chosen.startsWith(`${main}/`);
  const log = isApp ? (files.find((s) => s.id === chosen) ?? files[0]) : all.find((s) => s.id === chosen);
  if (!sources.data) return <ReadState read={sources} what="its logs" />;
  const choices = [...(files.length ? [{ id: "app", label: "App" }] : []), ...procs.map((p) => ({ id: p.source.id, label: p.label }))];
  return (
    <div>
      {choices.length > 1 && (
        <div className="mb-3">
          <Chips label="Which log" value={isApp ? "app" : (chosen ?? "app")} onChange={(id) => onChoose(id === "app" ? (files[0]?.id ?? main) : id)} options={choices} />
        </div>
      )}
      {isApp && files.length > 1 && (
        <div className="mb-3 max-w-[320px]">
          <Select
            label="File in storage/logs"
            value={log?.id ?? main}
            onChange={(e) => onChoose(e.target.value)}
            options={files.map((f) => ({ value: f.id, label: f.id === main ? `${f.path.split(/[\\/]/).pop()} (main)` : f.label }))}
          />
        </div>
      )}
      {log ? (
        <LogPanel key={log.id} source={log.id} label={log.label} older={log.older} />
      ) : (
        <p className="m-0 px-1 text-[13px] text-text-2">
          {site.host} has no log yet: Kiln shows the newest file in its storage/logs once the site writes one, and its processes' logs once they run. Kiln's own logs (the web server, PHP's errors, services) are on the Logs page.
        </p>
      )}
    </div>
  );
}

/** The site's .env: secrets hidden until shown; Kiln's own keys tagged (ADR 0056 §5). */
function SiteEnv({ site }: { site: Site }) {
  const env = useRead<EnvShow>("env.show", { project: site.project });
  const [shown, setShown] = useState<string[]>([]);
  const [editing, setEditing] = useState(false);
  return (
    <Section title=".env" meta={env.data?.path} action={env.data && <Button size="sm" onClick={() => setEditing(true)}>Edit…</Button>}>
      {editing && <ConfigEditor target={`env:${site.host}`} onClose={() => setEditing(false)} />}
      <ReadState as="li" read={env} what="its .env" />
      {env.data?.keys.map((k) => {
        const hidden = k.secret && k.value !== "" && !shown.includes(k.key);
        return (
          <Row key={k.key} columns="minmax(160px,220px) minmax(160px,1fr) 100px">
            <span className="font-mono text-xs font-medium">{k.key}</span>
            <span className="truncate font-mono text-xs text-text-2" title={hidden ? undefined : k.value}>
              {hidden ? "••••••••" : k.value || "(empty)"}
              {k.secret && k.value !== "" && (
                <button
                  type="button"
                  className="ml-2 font-sans text-xs text-text hover:underline"
                  onClick={() => setShown((s) => (s.includes(k.key) ? s.filter((x) => x !== k.key) : [...s, k.key]))}
                >
                  {hidden ? "Show" : "Hide"}
                </button>
              )}
            </span>
            <span className="text-right">{k.kiln && <Tag>set by Kiln</Tag>}</span>
          </Row>
        );
      })}
    </Section>
  );
}
