import { ArrowLeft16Regular } from "@fluentui/react-icons";
import { useEffect, useState } from "react";
import { Button } from "../components/Button";
import { Row, Section } from "../components/Rows";
import { Switch } from "../components/Switch";
import type { QueriesList, RecordedRequest, RequestDetail, Site } from "./api";
import { useChanges } from "./Change";
import { useRead } from "./hooks";

// A site's Queries tab (ADR 0105): the database queries of each request, where in the project they
// came from, and which repeat. Off until the switch is on; `kiln queries` is the same in a terminal.

/** How often the list looks for new requests while it is on screen. */
const LOOK_AGAIN_MS = 3000;

const time = (at: number) => new Date(at * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false });
const ms = (n: number) => `${n >= 100 ? Math.round(n) : Math.round(n * 10) / 10} ms`;
const many = (n: number, what: string) => `${n.toLocaleString("en")} ${what}${n === 1 ? "" : "s"}`;

/** What is wrong with a request, in a few words; empty when nothing is. */
export function remarks(r: RecordedRequest): string[] {
  return [
    ...(r.error ? [r.error.split("\\").pop()!] : []),
    ...(r.repeated ? [`${r.repeated} repeated`] : []),
    ...(r.slow ? [many(r.slow, "slow one")] : []),
  ];
}

export function SiteQueries({ site }: { site: Site }) {
  const list = useRead<QueriesList>("queries.get", { host: site.host });
  const { run } = useChanges();
  const [open, setOpen] = useState<string | null>(null);
  const [turning, setTurning] = useState(false);
  const recording = list.data?.recording ?? false;
  const { reload } = list;
  useEffect(() => {
    if (!recording || open) return;
    const timer = setInterval(() => !document.hidden && reload(), LOOK_AGAIN_MS);
    return () => clearInterval(timer);
  }, [recording, open, reload]);

  if (list.error) {
    return (
      <p role="alert" className="m-0 px-1 text-[13px] text-text-2">
        {list.error}{" "}
        <button type="button" className="text-text underline" onClick={reload}>
          Try again
        </button>
      </p>
    );
  }
  if (!list.data) return <p className="m-0 px-1 text-[13px] text-text-3">Reading…</p>;
  if (open) return <Request site={site} id={open} onBack={() => setOpen(null)} />;

  const requests = list.data.requests;
  const turn = async (on: boolean) => {
    setTurning(true);
    await run(["record", on ? "on" : "off", site.host], null, () => {});
    setTurning(false);
    reload();
  };
  return (
    <>
      <div className="mb-6 max-w-[640px] px-1">
        <Switch
          checked={recording}
          disabled={turning}
          onChange={turn}
          label={turning ? "Working…" : `Record the requests to ${site.host}`}
          description="Which queries each one runs, and where in your code they come from. The values given to them aren't kept. It costs each request a little, so turn it off when you're done."
        />
      </div>
      <Section
        title="Requests"
        meta={requests.length ? `the newest ${requests.length}` : undefined}
        action={
          requests.length > 0 && (
            <Button variant="quiet" size="sm" onClick={async () => (await run(["record", "clear", site.host], null, () => {})) && reload()}>
              Clear
            </Button>
          )
        }
      >
        {requests.length === 0 && (
          <li className="border-b border-line px-1 py-4 text-[13px] text-text-2">{recording ? `Open a page of ${site.host}: its requests show here.` : "Nothing is recorded."}</li>
        )}
        {requests.map((r) => (
          <li key={r.id}>
            <button
              type="button"
              onClick={() => setOpen(r.id)}
              className="grid min-h-11 w-full grid-cols-[72px_44px_minmax(160px,1fr)_minmax(90px,auto)_96px_72px] items-center gap-3 border-b border-line px-1 py-1.5 text-left hover:bg-hover"
            >
              <span className="figures text-xs text-text-3">{time(r.at)}</span>
              <span className={`figures text-[12.5px] ${r.status >= 500 ? "font-medium text-bad" : "text-text-2"}`}>{r.status}</span>
              <span className="truncate font-mono text-xs" title={`${r.method} ${r.uri}`}>
                {r.method} {r.uri}
              </span>
              <span className="truncate text-right text-[12.5px] text-warn">{remarks(r).join(", ")}</span>
              <span className="figures text-right text-[12.5px] text-text-2">{r.queries === 1 ? "1 query" : `${r.queries} queries`}</span>
              <span className="figures text-right text-[12.5px]">{ms(r.ms)}</span>
            </button>
          </li>
        ))}
      </Section>
    </>
  );
}

function Request({ site, id, onBack }: { site: Site; id: string; onBack: () => void }) {
  const { data: r, error } = useRead<RequestDetail>("queries.get", { host: site.host, request: id });
  const { run } = useChanges();
  const back = (
    <Button variant="quiet" size="sm" icon={<ArrowLeft16Regular />} onClick={onBack}>
      All requests
    </Button>
  );
  if (error || !r) {
    return (
      <>
        {back}
        <p className="m-0 mt-3 px-1 text-[13px] text-text-2">{error ?? "Reading…"}</p>
      </>
    );
  }
  const place = (from: { file: string; line: number | null } | null) =>
    from ? (
      <button
        type="button"
        title={`Open ${from.file} in your editor`}
        className="block max-w-full truncate font-mono text-xs text-text-2 hover:text-text hover:underline"
        onClick={() => void run(["code", site.host, "--goto", from.line ? `${from.file}:${from.line}` : from.file], `Opened ${from.file.split("/").pop()}.`)}
      >
        {from.line ? `${from.file}:${from.line}` : from.file}
      </button>
    ) : (
      <span className="text-xs text-text-3">Laravel or a package</span>
    );
  const cache = r.cache.hits + r.cache.misses;
  return (
    <>
      {back}
      <div className="mb-6 mt-3 px-1">
        <h3 className="m-0 break-all font-mono text-sm font-semibold">
          {r.method} {r.uri}
        </h3>
        <p className="m-0 mt-1 text-[13px] text-text-2">
          <span className={r.status >= 500 ? "font-medium text-bad" : undefined}>{r.status}</span> in {ms(r.ms)}, of which {ms(r.sql_ms)} for {r.queries === 1 ? "1 query" : `${r.queries} queries`}.
          {r.action && r.action !== "Closure" && (
            <>
              {" "}
              <span className="font-mono text-xs">{r.action.replace(/^App\\Http\\Controllers\\/, "")}</span>
            </>
          )}
        </p>
        {r.error && (
          <p className="m-0 mt-1 text-[13px] text-bad">
            It ended in <span className="font-mono text-xs">{r.error}</span>: the site's log has the rest.
          </p>
        )}
      </div>
      {r.advice.length > 0 && (
        <Section title="Worth a look">
          {r.advice.map((line) => (
            <li key={line} className="border-b border-line px-1 py-2.5 text-[13px] text-text">
              {line}.
            </li>
          ))}
        </Section>
      )}
      <Section title="Queries" meta={r.groups.length !== r.queries && r.groups.length > 0 ? `${r.groups.length} different` : undefined}>
        {r.groups.length === 0 && <li className="border-b border-line px-1 py-4 text-[13px] text-text-2">None.</li>}
        {r.groups.map((g, n) => (
          <li key={n} className="grid grid-cols-[52px_72px_minmax(0,1fr)] items-baseline gap-x-3 border-b border-line px-1 py-2.5">
            <span className={`figures text-right text-[12.5px] ${g.count >= 5 ? "font-medium text-warn" : "text-text-3"}`}>{g.count > 1 ? `${g.count} ×` : ""}</span>
            <span className={`figures text-right text-[12.5px] ${g.slowest_ms >= 100 ? "font-medium text-warn" : "text-text-2"}`}>{ms(g.ms)}</span>
            <span className="min-w-0">
              <code className="block break-words font-mono text-xs text-text">{g.sql}</code>
              <span className="mt-1 block">{place(g.from)}</span>
            </span>
          </li>
        ))}
        {r.more > 0 && <li className="px-1 py-2.5 text-[13px] text-text-2">And {r.more.toLocaleString("en")} more, which weren't kept.</li>}
      </Section>
      {r.calls.length > 0 && (
        <Section title="Calls to other servers">
          {r.calls.map((c, n) => (
            <Row key={n} columns="44px minmax(0,1.4fr) minmax(0,1fr) 72px">
              <span className={`figures text-[12.5px] ${c.status >= 400 ? "text-bad" : "text-text-2"}`}>{c.status}</span>
              <span className="truncate font-mono text-xs" title={`${c.method} ${c.url}`}>
                {c.method} {c.url}
              </span>
              <span className="min-w-0">{place(c.from)}</span>
              <span className="figures text-right text-[12.5px]">{c.ms === null ? "" : ms(c.ms)}</span>
            </Row>
          ))}
        </Section>
      )}
      {(cache > 0 || r.jobs.length > 0) && (
        <p className="m-0 px-1 text-[13px] text-text-2">
          {cache > 0 && `The cache was asked ${many(cache, "time")} and had it ${r.cache.hits === cache ? "each time" : many(r.cache.hits, "time")}. `}
          {r.jobs.length > 0 && `Jobs queued: ${r.jobs.map((j) => j.split("\\").pop()).join(", ")}.`}
        </p>
      )}
    </>
  );
}
