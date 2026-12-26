import { ArrowLeft16Regular } from "@fluentui/react-icons";
import { useEffect, useState, type ReactNode } from "react";
import { Button } from "../components/Button";
import { Checkbox } from "../components/Checkbox";
import { Dialog } from "../components/Dialog";
import { Meter } from "../components/Meter";
import { Notice } from "../components/Notice";
import { Page } from "../components/Page";
import { Detail, Row, RowName, Section } from "../components/Rows";
import { Status } from "../components/Status";
import { call, followJob, message, runJob, type HerdItem, type HerdPlan, type HerdReport, type JobEvent, type JobFinished, type JobRecord, type SetupStatus } from "./api";
import { useChanges } from "./Change";
import { fewNames, useOnce, useRead } from "./hooks";
import { empty, lead, Notes } from "./Migrate";
import { ReadState } from "./ReadState";

// Herd's sites into Kiln (ADR 0101), on `kiln migrate sites`. The first screen is the plan itself:
// what each thing becomes, with a tick. As for databases (ADR 0099), the import is one job kilnd
// keeps, found again by asking it.

/** Whether a job brings sites over: not its preview, and not taking them back. */
export const isImport = (job: JobRecord) => job.mode === "apply" && job.args[0] === "migrate" && job.args[1] === "sites" && !job.args.includes("--undo");

/** `kiln migrate sites`' arguments: everything, or only what was ticked. */
export const importArgs = (items: HerdItem[], php: boolean, all: boolean): string[] => ["migrate", "sites", ...(php && items.some((i) => i.lacks_php) ? ["--install-php"] : []), ...(all ? [] : ["--", ...items.map((i) => i.id)])];

/** What the plan for the ticked ones says that the page didn't: they may turn out differently without
 * the others, or Kiln may have changed since the page was read. */
export function news(shown: HerdPlan, then: HerdPlan): string[] {
  const known = new Set([...(shown.notes ?? []), ...shown.items.flatMap((i) => i.notes)]);
  const ids = new Set(shown.items.map((i) => i.id));
  return [
    ...then.items.flatMap((i) => [
      ...i.notes.filter((n) => !known.has(n)),
      ...(!ids.has(i.id) && i.state === "ready" ? [`${i.id} is new in Herd`] : []),
      ...(i.state === "blocked" && shown.items.some((s) => s.id === i.id && s.state !== "blocked") ? i.why.map((w) => `${i.id} can't come over: ${w}`) : []),
    ]),
    ...(then.notes ?? []).filter((n) => !known.has(n)),
  ];
}

/** Whether there is something to do for it, once the PHP it lacks is there. */
export const canCome = (item: HerdItem, php: boolean) => item.state === "ready" || (item.state === "have" && php && item.lacks_php !== null);

const isIn = (item: HerdItem) => item.state === "done" || item.state === "have";

/** The result in one line. */
export function importVerdict(items: HerdItem[]): string {
  // What came over another way meanwhile is in Kiln too.
  const done = items.filter(isIn).length;
  const not = items.length - done;
  if (!done) return "Nothing was brought over";
  if (!not) return done === 1 ? `${items[0].id} is in Kiln` : `All ${done} are in Kiln`;
  return `${done} in Kiln · ${not} not, or not all of it`;
}

/** Results the user is done with, by when they started. For as long as the app runs. */
const put = new Set<string>();

export function MigrateSitesPage({ go }: { go: (page: string) => void }) {
  const [chosen, setJob] = useState<number | "none" | null>(null);
  // One that runs, or ended unseen, comes first; when kilnd can't say, the page says that.
  const first = useOnce<number | "none">("", async () => (await call<JobRecord[]>("jobs.list")).find((j) => isImport(j) && (j.running || !put.has(j.started)))?.job ?? "none");
  const job = chosen ?? first.data;
  return (
    <Page title="Move sites in from Herd" leading={<Button variant="quiet" aria-label="Back to Sites" icon={<ArrowLeft16Regular />} onClick={() => go("sites")} />}>
      {job === undefined && <ReadState read={first} what="whether sites are being moved in" />}
      {job === "none" && <Choose go={go} onStart={setJob} />}
      {typeof job === "number" && <Import key={job} job={job} onMore={() => setJob("none")} go={go} />}
    </Page>
  );
}

const cols = "minmax(240px,1.3fr) minmax(130px,.7fr) minmax(200px,1.3fr)";

/** What Herd has and what becomes of it here, each with a tick. */
function Choose({ go, onStart }: { go: (page: string) => void; onStart: (job: number) => void }) {
  const plan = useRead<HerdPlan>("migrate.sites");
  const { confirm, run } = useChanges();
  const [off, setOff] = useState<Record<string, boolean>>({});
  const [php, setPhp] = useState(true);
  const [busy, setBusy] = useState<"start" | "https" | null>(null);
  const [error, setError] = useState<string | null>(null);
  // What the last look before starting brought up, for the user to say yes to.
  const [said, setSaid] = useState<string[] | null>(null);

  const undo = plan.data?.can_undo && (
    <Button variant="quiet" onClick={() => confirm("Take Herd's sites out of Kiln?", ["migrate", "sites", "--undo"], "What came from Herd is out of Kiln again.")}>
      Take back what came over…
    </Button>
  );
  if (!plan.data) return <ReadState read={plan} what="Herd's sites" />;
  if (!plan.data.herd) {
    return (
      <>
        <ReadState read={plan} what="Herd's sites" />
        <p className={lead}>Laravel Herd isn't on this PC, so there is nothing to bring over. To add your own projects, park the folder they are in.</p>
        <div className="flex gap-2">
          <Button onClick={() => go("sites")}>Go to Sites</Button>
          {undo}
        </div>
      </>
    );
  }

  const items = plan.data.items;
  const open = items.filter((i) => canCome(i, php));
  const chosen = open.filter((i) => !off[i.id]);
  const have = items.filter((i) => i.state === "have" && !canCome(i, php));
  const blocked = items.filter((i) => i.state === "blocked");
  const missing = plan.data.php_missing ?? [];
  const tick = (i: HerdItem) => (
    <span className="flex min-w-0 text-sm font-semibold" title={i.id}>
      <Checkbox checked={!off[i.id]} onChange={(on) => setOff({ ...off, [i.id]: !on })}>
        {i.id}
      </Checkbox>
    </span>
  );
  const shown = plan.data;
  const args = importArgs(chosen, php, chosen.length === open.length);
  const start = async (sure: boolean) => {
    setBusy("start");
    setError(null);
    try {
      if (!sure) {
        const look = await runJob(args, "preview");
        const lines = look.needs_confirmation ? news(shown, look.last.data as HerdPlan) : [];
        if (!look.needs_confirmation || lines.length) {
          if (lines.length) setSaid(lines);
          // Nothing to ask means nothing to do: the page is behind, and reads again.
          else {
            setError(look.last.message ?? "Kiln has them already.");
            plan.reload();
          }
          return setBusy(null);
        }
      }
      onStart((await call<{ job: number }>("jobs.start", { args, mode: "apply" })).job);
    } catch (e) {
      setError(message(e));
      setBusy(null);
    }
  };
  const https = async () => {
    setBusy("https");
    if (await run(["ca", "init"], null)) await confirm("Trust Kiln's certificate authority?", ["ca", "trust"], "Windows trusts Kiln's certificates now.");
    setBusy(null);
    plan.reload();
  };
  const group = (kind: HerdItem["kind"]) => open.filter((i) => i.kind === kind);

  return (
    <>
      <ReadState read={plan} what="Herd's sites" />
      <p className={lead}>Kiln read what Herd serves, and can set up the same here. Herd and your projects stay as they are, and both can run side by side while you try it.</p>
      {error && (
        <p role="alert" className="m-0 mb-5 max-w-[68ch] text-[13px] text-bad">
          {error}
        </p>
      )}
      {plan.data.https_waits && (
        <Notice
          tone="attention"
          title="Kiln has no certificates yet"
          actions={
            <Button disabled={busy !== null} onClick={https}>
              {busy === "https" ? "Working…" : "Set up HTTPS…"}
            </Button>
          }
        >
          Set them up first, and the sites that have HTTPS in Herd have it here too. Without them they come over on plain HTTP.
        </Notice>
      )}
      {open.length === 0 && <p className={lead}>{have.length ? "Kiln has everything of Herd's that it can bring over." : "Herd has nothing here that Kiln can bring over."}</p>}
      {group("folder").length > 0 && (
        <Section title="Folders of projects">
          {group("folder").map((i) => (
            <Row key={i.id} columns={cols}>
              {tick(i)}
              <Detail title={i.names.join(", ")}>{i.names.length ? `${i.names.length} site${i.names.length === 1 ? "" : "s"}` : "no projects yet"}</Detail>
              <Notes lines={i.notes} />
            </Row>
          ))}
        </Section>
      )}
      {group("site").length > 0 && (
        <Section title="Sites with settings of their own">
          {group("site").map((i) => (
            <Row key={i.id} columns={cols}>
              <span className="min-w-0">
                {tick(i)}
                {i.names.length > 0 && (
                  <span className="block truncate pl-[26px] text-xs text-text-3" title={i.names.join(", ")}>
                    also {fewNames(i.names)}
                  </span>
                )}
                {i.folder && i.does.some(opens) && <span className="block truncate pl-[26px] font-mono text-xs text-text-3">{i.folder}</span>}
              </span>
              <Detail>{settings(i, php)}</Detail>
              <Notes lines={[...(i.lacks_php && !php ? [`Kiln has no PHP ${i.lacks_php}: it runs on Kiln's default`] : []), ...i.notes]} />
            </Row>
          ))}
        </Section>
      )}
      {group("proxy").length > 0 && (
        <Section title="Proxies">
          {group("proxy").map((i) => (
            <Row key={i.id} columns={cols}>
              {tick(i)}
              <Detail mono truncate title={i.target ?? undefined}>{i.target}</Detail>
              <Notes lines={[...(i.https ? ["HTTPS"] : []), ...i.notes]} />
            </Row>
          ))}
        </Section>
      )}
      {blocked.length > 0 && (
        <Section title="Can't be brought over" meta={String(blocked.length)}>
          {blocked.map((i) => (
            <Row key={i.id} columns="minmax(240px,1.3fr) minmax(200px,2fr)">
              <RowName>
                <span className="block truncate" title={i.id}>
                  {i.id}
                </span>
              </RowName>
              <Notes lines={i.why} />
            </Row>
          ))}
        </Section>
      )}
      {have.length > 0 && (
        <Section title="In Kiln already" meta={String(have.length)}>
          <li className={empty}>{have.map((i) => i.id).join(", ")}</li>
          {have.flatMap((i) =>
            i.notes.map((n) => (
              <li key={`${i.id} ${n}`} className={empty}>
                {i.id}: {n}
              </li>
            )),
          )}
        </Section>
      )}
      {(plan.data.notes ?? []).map((n) => (
        <p key={n} className="m-0 mb-3 max-w-[68ch] text-[12.5px] text-text-2">
          <Words text={`${n}.`} />
        </p>
      ))}
      {missing.length > 0 && (
        <div className="mb-5 pl-1 text-[13px]">
          <Checkbox checked={php} onChange={setPhp}>
            Install PHP {missing.join(" and ")} first, which {missing.length === 1 ? "a site here uses" : "sites here use"}
          </Checkbox>
        </div>
      )}
      <div className="flex gap-2">
        {open.length > 0 && (
          <Button variant="ink" disabled={busy !== null || chosen.length === 0} onClick={() => void start(false)}>
            {busy === "start" ? "Starting…" : `Set up ${chosen.length} in Kiln`}
          </Button>
        )}
        {undo}
      </div>
      <Dialog
        open={said !== null}
        onClose={() => setSaid(null)}
        title="This changes something else too"
        footer={
          <>
            <Button onClick={() => setSaid(null)}>Cancel</Button>
            <Button
              variant="ink"
              onClick={() => {
                setSaid(null);
                void start(true);
              }}
            >
              Set up {chosen.length} in Kiln
            </Button>
          </>
        }
      >
        <Notes lines={said ?? []} />
      </Dialog>
    </>
  );
}

/** A site outside the parked folders: worth saying where. */
const opens = (does: string) => does.startsWith("opens ");

const settings = (i: HerdItem, php: boolean) => [i.https && "HTTPS", (i.php ?? (php ? i.lacks_php : null)) && `PHP ${i.php ?? i.lacks_php}`].filter(Boolean).join(" · ");

/** Words with `commands` in them. */
const Words = ({ text }: { text: string }): ReactNode => text.split("`").map((part, n) => (n % 2 ? <code key={n} className="font-mono text-xs">{part}</code> : part));

/** The import as it goes, then how each ended and what is left to do. */
function Import({ job, onMore, go }: { job: number; onMore: () => void; go: (page: string) => void }) {
  const { names, confirm } = useChanges();
  const setup = useRead<SetupStatus>("setup.status");
  const [items, setItems] = useState<HerdItem[]>([]);
  const [progress, setProgress] = useState<JobEvent | null>(null);
  const [end, setEnd] = useState<JobFinished | null>(null);
  const [lost, setLost] = useState(false);
  const [record, setRecord] = useState<JobRecord | null>(null);
  useEffect(() => {
    // A line may come twice: the last word about each counts.
    const seen = (all: HerdItem[], e: JobEvent) => (e.type === "item" && e.item ? [...all.filter((i) => i.id !== (e.item as HerdItem).id), e.item as HerdItem] : all);
    return followJob(job, {
      onRecord: (r) => {
        setRecord(r);
        setItems((r.events ?? []).reduce(seen, []));
        setProgress((r.events ?? []).filter((e) => e.type === "progress").pop() ?? null);
      },
      onLine: (e) => {
        if (e.type === "progress") setProgress(e);
        setItems((all) => seen(all, e));
      },
      onEnd: setEnd,
      onLost: () => setLost(true),
    });
  }, [job]);
  const report = end?.last.data as HerdReport | undefined;
  const more = () => {
    if (record) put.add(record.started);
    onMore();
  };

  if (lost || (end && !report)) {
    return (
      <>
        <Notice tone="attention" title="Kiln can't say how this ended">
          {lost ? "Its daemon was started again meanwhile." : end?.last.message} Herd is as it was. Looking at its sites again shows what is in Kiln and what isn't.
        </Notice>
        <Button variant="ink" onClick={more}>
          Look at Herd's sites again
        </Button>
      </>
    );
  }
  if (!end || !report) {
    return (
      <>
        <div className="mb-3 max-w-[560px]">
          {progress ? (
            <Meter label={progress.label ?? "Downloading"} value={progress.done ?? 0} max={progress.total ?? Math.max(progress.done ?? 0, 1)} display={`${((progress.done ?? 0) / 1_048_576).toFixed(1)} MB`} />
          ) : (
            <p className="m-0 text-sm">Setting them up…</p>
          )}
        </div>
        <p className={lead}>You can leave this page: Kiln goes on, and this page finds it again.</p>
        {items.length > 0 && <Ended items={items} />}
      </>
    );
  }
  // Those of them browsers can't find now: setting their names up empties it.
  const unnamed = (report.names_missing ?? []).filter((n) => setup.data?.hosts.missing.includes(n));
  // What went wrong after the last of them, such as a web server that didn't take the change.
  const each = report.items.some((i) => !isIn(i));
  return (
    <>
      <div role="status">
        <h2 className="m-0 mb-1 text-base leading-6 font-semibold tracking-[-.01em]">{importVerdict(report.items)}</h2>
      </div>
      <p className={lead}>
        Herd is as it was.
        {report.address && (
          <>
            {" "}
            Kiln serves them at addresses like <span className="font-mono text-xs">{report.address}</span>. Herd has ports 80 and 443 while it runs, and Kiln uses others then.
          </>
        )}
      </p>
      {!end.ok && !each && (
        <p role="alert" className="m-0 mb-5 max-w-[68ch] text-[13px] text-bad">
          {end.last.message}
        </p>
      )}
      {setup.error && <ReadState read={setup} what="which names browsers can't find" />}
      {unnamed.length > 0 && (
        <Notice tone="attention" title={`Browsers can't find ${unnamed.length === 1 ? unnamed[0] : `${unnamed.length} names`} yet`} actions={<Button onClick={names}>Set up their names…</Button>}>
          One approval, and Kiln answers for all of them.
        </Notice>
      )}
      <Ended items={report.items} />
      <div className="flex gap-2">
        <Button variant="ink" onClick={() => go("sites")}>
          Open Sites
        </Button>
        <Button onClick={more}>See what is left in Herd</Button>
        <Button
          variant="quiet"
          onClick={async () => {
            if (await confirm("Take Herd's sites out of Kiln?", ["migrate", "sites", "--undo"], "What came from Herd is out of Kiln again.")) more();
          }}
        >
          Take it back…
        </Button>
      </div>
    </>
  );
}

const Ended = ({ items }: { items: HerdItem[] }) => (
  <Section title="From Herd">
    {items.map((i) => (
      <Row key={i.id} columns="minmax(240px,1.3fr) 130px minmax(200px,1.6fr)">
        <RowName>
          <span className="block truncate" title={i.id}>
            {i.id}
          </span>
        </RowName>
        <Status state={isIn(i) ? "running" : "failed"} label={isIn(i) ? "In Kiln" : i.partly ? "Not all of it" : "Not in Kiln"} />
        <Notes lines={isIn(i) ? i.does.filter((d) => !opens(d)) : i.why} />
      </Row>
    ))}
  </Section>
);
