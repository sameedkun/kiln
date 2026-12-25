import { ChevronRight16Regular } from "@fluentui/react-icons";
import { useState } from "react";
import { Button } from "../components/Button";
import { Section } from "../components/Rows";
import type { FailedJob, Site, SiteQueue as Queue } from "./api";
import { useChanges } from "./Change";
import { useRead } from "./hooks";
import { ReadState } from "./ReadState";

// A Laravel site's Queue tab (ADR 0107): how many jobs wait, whether anything runs them, and the ones
// that failed, to run again or delete. `kiln queue` is the same in a terminal.

const many = (n: number, what: string) => `${n.toLocaleString("en")} ${what}${n === 1 ? "" : "s"}`;
const when = (at: number) => (at ? new Date(at * 1000).toLocaleString([], { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" }) : "");

/** How the queue stands, in a sentence or two. */
export function standing(q: Queue): string {
  if (q.queue_error) return `The queue can't be read: ${q.queue_error}`;
  if (q.driver === "sync") return "Jobs run at once, in the request that makes them: QUEUE_CONNECTION is sync.";
  if (q.queues.length === 0) return `Its queue connection, ${q.connection || "none"}, keeps no jobs to count.`;
  const waiting = q.queues.filter((x) => x.jobs > 0);
  const jobs = waiting.length === 0 ? "No jobs are waiting." : `${waiting.map((x) => `${many(x.jobs, "job")} in ${x.queue}`).join(", ")}.`;
  if (q.worker) {
    const own = q.worker_queue ?? "default";
    const left = waiting.map((x) => x.queue).filter((x) => x !== own);
    return left.length ? `${jobs} Kiln's queue worker takes only ${own}: for ${left.join(" and ")}, run php artisan queue:work --queue=${left.join(",")} in a terminal.` : `${jobs} Kiln runs a queue worker for it.`;
  }
  return `${jobs} ${q.worker === false ? "Its queue worker is stopped" : "Kiln runs no queue worker for it"}, so jobs wait until one runs.`;
}

export function SiteQueue({ site, onWorker }: { site: Site; onWorker: () => void }) {
  const read = useRead<Queue>("queue.get", { host: site.host });
  const { run, confirm } = useChanges();
  const [open, setOpen] = useState<string | null>(null);
  const [working, setWorking] = useState<string | null>(null);
  const q = read.data;
  if (!q) return <ReadState read={read} what="its queue" />;

  // A job goes back to the connection it was made on, which the app may not use any more.
  const elsewhere = [...new Set(q.failed.map((f) => f.connection).filter((c) => c && c !== q.connection))];
  const back = (to: string[]) => (to.length ? ` The app's queue is ${q.connection} now, and this went back to ${to.join(" and ")}: run php artisan queue:work ${to[0]} for it.` : "");
  const again = async (id: string, done: string) => {
    setWorking(id);
    await run(["queue", "retry", site.host, id], done);
    setWorking(null);
    read.reload();
  };
  const forget = async (id: string, title: string, done: string) => {
    if (await confirm(title, ["queue", "forget", site.host, id], done)) read.reload();
  };
  const readAgain = (
    <Button variant="quiet" size="sm" disabled={read.loading} onClick={read.reload}>
      {read.loading ? "Reading…" : "Read again"}
    </Button>
  );
  const needsWorker = q.queues.length > 0 && !q.worker;
  return (
    <>
      {read.error !== undefined && <ReadState read={read} what="its queue" />}
      <Section title="Waiting" action={readAgain}>
        <li className="flex items-center gap-4 border-b border-line px-1 py-3.5 text-[13px]">
          <span className="mr-auto max-w-[76ch] text-text">{standing(q)}</span>
          {needsWorker && (
            <Button size="sm" onClick={onWorker}>
              Queue worker…
            </Button>
          )}
        </li>
      </Section>
      <Section
        title="Failed"
        meta={q.failed_total > q.failed.length ? `the newest ${q.failed.length} of ${q.failed_total.toLocaleString("en")}` : q.failed_total ? String(q.failed_total) : undefined}
        action={
          q.failed_total > 1 && (
            <span className="flex gap-1">
              <Button variant="quiet" size="sm" disabled={working !== null} onClick={() => void again("all", `Back on the queue: ${many(q.failed_total, "job")}.${back(elsewhere)}`)}>
                {working === "all" ? "Working…" : "Run all again"}
              </Button>
              <Button variant="quiet" size="sm" disabled={working !== null} onClick={() => void forget("all", "Delete every failed job?", "The failed jobs are deleted.")}>
                Delete all…
              </Button>
            </span>
          )
        }
      >
        {q.failed_error && <li className="border-b border-line px-1 py-3.5 text-[13px] text-text-2">Failed jobs can't be read: {q.failed_error}</li>}
        {!q.failed_error && q.failed.length === 0 && <li className="border-b border-line px-1 py-3.5 text-[13px] text-text-2">No job has failed.</li>}
        {q.failed.map((f) => (
          <li key={f.id} className="border-b border-line">
            <div className="flex items-center gap-3 px-1 py-2">
              <button
                type="button"
                aria-expanded={open === f.id}
                onClick={() => setOpen(open === f.id ? null : f.id)}
                className="grid min-h-11 min-w-0 flex-1 grid-cols-[16px_minmax(0,1fr)_auto] items-center gap-3 rounded-item text-left hover:bg-hover"
              >
                <ChevronRight16Regular aria-hidden="true" className={`text-text-3 ${open === f.id ? "rotate-90" : ""}`} />
                <span className="min-w-0">
                  <span className="block truncate text-[13px] font-medium text-text" title={f.job}>
                    {f.job.split("\\").pop()} <span className="font-normal text-text-3">in {f.queue}</span>
                  </span>
                  <span className="block truncate text-xs text-text-2" title={f.error}>
                    {f.error}
                  </span>
                </span>
                <span className="figures text-xs text-text-3">{when(f.at)}</span>
              </button>
              <Button size="sm" aria-label={`Run ${f.job.split("\\").pop()} again`} disabled={working !== null} onClick={() => void again(f.id, `The job is back on its queue.${back(elsewhere.filter((c) => c === f.connection))}`)}>
                {working === f.id ? "Working…" : "Run again"}
              </Button>
              <Button variant="quiet" size="sm" aria-label={`Delete ${f.job.split("\\").pop()}`} disabled={working !== null} onClick={() => void forget(f.id, "Delete this failed job?", "The failed job is deleted.")}>
                Delete…
              </Button>
            </div>
            {open === f.id && <Whole site={site} job={f} />}
          </li>
        ))}
      </Section>
    </>
  );
}

/** A failed job's whole error. */
function Whole({ site, job }: { site: Site; job: FailedJob }) {
  const read = useRead<FailedJob & { exception: string }>("queue.get", { host: site.host, job: job.id });
  if (!read.data) return <ReadState read={read} what="the error" />;
  return (
    <pre tabIndex={0} aria-label="The whole error" className="m-0 mb-3 max-h-[320px] overflow-auto whitespace-pre-wrap break-words rounded-lg border border-line p-3 font-mono text-xs text-text">
      {read.data.exception || "(the app kept no error)"}
    </pre>
  );
}
