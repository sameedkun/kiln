import { LockClosed12Regular, Open16Regular, Play16Filled } from "@fluentui/react-icons";
import { Button } from "../components/Button";
import { FrameworkMark } from "../components/FrameworkMark";
import { Notice } from "../components/Notice";
import { Page } from "../components/Page";
import { Detail, Empty, Row, RowName, Section } from "../components/Rows";
import { Dot, type StatusState } from "../components/Status";
import { isDevProcess, type HistoryList, type Instance, type ServicesList, type SetupStatus, type SitesList } from "./api";
import { useChanges } from "./Change";
import { dayOf, OperationText, undoable } from "./HistoryDoctor";
import { useRead } from "./hooks";
import { ReadState } from "./ReadState";
import { framework, frameworkId, projectSites } from "./SitesPage";

/** How many sites Home lists; the rest are a click away. */
const SITES = 6;

export function serviceState(i: Instance): StatusState {
  if (i.running) return "running";
  return i.enabled ? "attention" : "stopped";
}

/** Why an instance that should run doesn't: it keeps crashing (I-94), or it just isn't up. */
export function downLabel(i: Instance): string {
  return i.failing ? "Keeps crashing" : "Not running";
}

export function mainPort(i: Instance): number | undefined {
  return i.main_port ?? Object.values(i.ports)[0];
}

/** The web server stopped (`kiln web stop`, or Stop in the tray): no site answers until it starts. The app
 * starts it when it opens; until then, or after a stop while it's open, say so where sites are (the fifth
 * run's point 1). */
export function WebStopped() {
  const setup = useRead<SetupStatus>("setup.status");
  return <WebNotice web={setup.data?.web} />;
}

function WebNotice({ web }: { web?: SetupStatus["web"] }) {
  const { run } = useChanges();
  if (!web?.installed || web.running) return null;
  return (
    <Notice
      tone="attention"
      title="The web server is stopped"
      actions={
        <Button variant="ink" icon={<Play16Filled />} onClick={() => run(["web", "start"], "The web server is running.")}>
          Start it
        </Button>
      }
    >
      No site answers until it runs.
    </Notice>
  );
}

const count = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/**
 * Home's sentence when nothing needs the user (ADR 0051 §4): what runs, and what is
 * turned off. Null while something that should run doesn't, or before it is known.
 */
export function wellText(web: SetupStatus["web"] | undefined, instances: Instance[] | undefined): { title: string; rest: string } | null {
  if (!web?.running || !instances || instances.some((i) => i.enabled && !i.running)) return null;
  const running = instances.filter((i) => i.running);
  const services = running.filter((i) => !isDevProcess(i)).length;
  const processes = running.length - services;
  const stopped = instances.filter((i) => !i.running && !isDevProcess(i));
  const parts = ["The web server", ...(services ? [count(services, "service")] : []), ...(processes ? [count(processes, "dev process", "dev processes")] : [])];
  const list = parts.length > 1 ? `${parts.slice(0, -1).join(", ")} and ${parts.at(-1)}` : parts[0];
  const off = stopped.length === 0 ? "" : stopped.length === 1 ? ` ${stopped[0].name} is stopped.` : ` ${stopped.length} services are stopped.`;
  return { title: stopped.length ? "Everything that's turned on is running" : "Everything's running", rest: `${list}.${off}` };
}

// Home, from Kiln's own answers: one sentence about what matters with its action, then a way to
// the sites, the services' state, and the latest changes (ADR 0051 §4, ADR 0103). The Sites and
// Services pages have the rest; Home doesn't repeat them.
export function Home({ go, setUp }: { go: (page: string) => void; setUp: () => void }) {
  const sites = useRead<SitesList>("sites.list");
  const services = useRead<ServicesList>("services.list");
  const history = useRead<HistoryList>("history.list");
  const setup = useRead<SetupStatus>("setup.status").data;
  const { run, confirm, open } = useChanges();
  const all = services.data?.instances ?? [];
  // Any that should run and doesn't is news; the list is services only, a site's processes
  // being on its page (ADR 0092 §4).
  const down = all.filter((i) => i.enabled && !i.running);
  const failing = down.find((d) => d.failing);
  const instances = all.filter((i) => !isDevProcess(i));
  const listed = projectSites(sites.data?.sites ?? []);
  // Without PHP the notice says that Kiln isn't set up: not that all is well too.
  const well = wellText(setup?.ready ? setup.web : undefined, services.data?.instances);

  return (
    <Page title="Home">
      {setup && !setup.ready && !(setup.web.installed && setup.php.versions.length > 0) ? (
        <Notice
          tone="attention"
          title="Kiln isn't set up yet"
          actions={
            <Button variant="ink" onClick={setUp}>
              Set it up…
            </Button>
          }
        >
          It needs its web server and PHP before it can serve a site.
        </Notice>
      ) : (
        <WebNotice web={setup?.web} />
      )}
      {down.length > 0 && (
        <Notice
          tone="attention"
          title={down.length === 1 ? `${down[0].name} ${failing ? "keeps crashing" : "isn't running"}` : `${down.length} programs that should run don't`}
          actions={
            <>
              {failing && <Button onClick={() => go(`logs:service:${failing.name}`)}>See its log</Button>}
              <Button variant="ink" icon={<Play16Filled />} onClick={() => run(["service", "start", ...down.map((d) => d.name)], `Started ${down.map((d) => d.name).join(", ")}.`)}>
                {down.length === 1 ? "Start it" : "Start them"}
              </Button>
            </>
          }
        >
          {down.length === 1
            ? failing
              ? "Kiln starts it again each time. Its log says why it stops."
              : "It should be running, but doesn't answer."
            : `${down.map((d) => d.name).join(", ")}.${failing ? ` ${failing.name} keeps crashing: its log says why.` : ""}`}
        </Notice>
      )}
      {well && (
        <p role="status" className="m-0 mb-6 mt-1 flex flex-wrap items-baseline gap-x-2.5 px-1 text-sm">
          <span className="font-semibold">
            <span className="mr-2.5 inline-flex -translate-y-px">
              <Dot state="running" />
            </span>
            {well.title}
          </span>
          <span className="text-[13px] text-text-2">{well.rest}</span>
        </p>
      )}

      <Section
        title="Sites"
        action={
          listed.length > 0 && (
            <Button variant="quiet" size="sm" onClick={() => go("sites")}>
              {listed.length > SITES ? `All ${listed.length} sites` : "All sites"}
            </Button>
          )
        }
      >
        <ReadState as="li" read={sites} what="your sites" />
        {sites.data && listed.length === 0 && (
          <Empty
            action={
              <Button size="sm" onClick={() => go("sites")}>
                Add a site…
              </Button>
            }
          >
            No sites yet: a project you have, a folder of them, or a new one.
          </Empty>
        )}
        {listed.slice(0, SITES).map((s) => (
          <Row key={s.host} columns="minmax(150px,1.3fr) minmax(110px,1fr) 32px" actions={<Button variant="quiet" aria-label={`Open ${s.host}`} title={s.url} icon={<Open16Regular />} onClick={() => open(s.host)} />}>
            <RowName
              before={
                <>
                  <LockClosed12Regular aria-label={s.secure ? "HTTPS" : undefined} aria-hidden={s.secure ? undefined : true} className={`shrink-0 text-text-3 ${s.secure ? "" : "invisible"}`} />
                  <FrameworkMark framework={frameworkId(s)} label={framework(s)} />
                </>
              }
            >
              <button type="button" className="hover:underline" onClick={() => go(`site:${s.host}`)}>
                {s.host}
              </button>
            </RowName>
            <Detail>{s.in_hosts ? framework(s) : <span className="text-warn">Browsers can't find it by name yet</span>}</Detail>
          </Row>
        ))}
      </Section>

      <Section
        title="Services"
        meta={instances.length ? `${instances.filter((i) => i.running).length} of ${instances.length} running` : undefined}
        action={
          instances.length > 0 && (
            <Button variant="quiet" size="sm" onClick={() => go("services")}>
              All services
            </Button>
          )
        }
      >
        <ReadState as="li" read={services} what="your services" />
        {services.data && instances.length === 0 && (
          <Empty
            action={
              <Button size="sm" onClick={() => go("services")}>
                Add a service…
              </Button>
            }
          >
            No services yet: a database, Redis, a mail catcher.
          </Empty>
        )}
        {instances.length > 0 && (
          <li className="flex flex-wrap gap-x-7 gap-y-2.5 border-b border-line px-1 py-3.5">
            {instances.map((i) => {
              const state = serviceState(i);
              return (
                <button key={i.name} type="button" className="group inline-flex items-center gap-2 text-sm font-semibold" onClick={() => go(`service:${i.name}`)}>
                  <Dot state={state} />
                  <span className="group-hover:underline">{i.name}</span>
                  {/* The dot is never alone: what isn't running says so (ADR 0051 §4). */}
                  {state === "running" ? (
                    <span className="sr-only">Running</span>
                  ) : (
                    <span className={`text-[12.5px] font-normal ${state === "attention" ? "text-warn" : "text-text-2"}`}>{state === "attention" ? downLabel(i) : "Stopped"}</span>
                  )}
                </button>
              );
            })}
          </li>
        )}
      </Section>

      <Section
        title="Recent changes"
        action={
          !!history.data?.operations.length && (
            <Button variant="quiet" size="sm" onClick={() => go("history")}>
              History
            </Button>
          )
        }
      >
        <ReadState as="li" read={history} what="what Kiln changed" />
        {history.data && history.data.operations.length === 0 && <Empty>Kiln hasn't changed any settings on this PC yet.</Empty>}
        {history.data?.operations.slice(0, 3).map((op) => (
          <Row
            key={op.id}
            columns="84px minmax(0,1fr) 56px"
            actions={
              undoable(op) && (
                <Button variant="quiet" size="sm" aria-label={`Undo #${op.id}`} onClick={() => confirm(`Undo #${op.id}?`, ["undo", String(op.id)], `Undid #${op.id}.`)}>
                  Undo
                </Button>
              )
            }
          >
            <span className="figures text-xs text-text-3">{when(op.at_ms)}</span>
            <OperationText op={op} />
          </Row>
        ))}
      </Section>
    </Page>
  );
}

/** Today's changes by the clock, older ones by their day. */
function when(at: number | null): string {
  const day = dayOf(at);
  return at !== null && day === "Today" ? new Date(at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }) : day;
}
