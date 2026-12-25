import { useState } from "react";
import { Button } from "../components/Button";
import { Page } from "../components/Page";
import { Row, Section } from "../components/Rows";
import { Status, type StatusState } from "../components/Status";
import { Switch } from "../components/Switch";
import { Tag } from "../components/Tag";
import type { DoctorReport, Finding, HistoryList, Operation } from "./api";
import { useChanges } from "./Change";
import { useRead } from "./hooks";
import { ReadState } from "./ReadState";

/** "Today", "Yesterday" or the date, for grouping operations by day. */
export function dayOf(ms: number | null, now = new Date()): string {
  if (ms === null) return "Earlier";
  const d = new Date(ms);
  const start = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const days = Math.round((start(now) - start(d)) / 86_400_000);
  if (days === 0) return "Today";
  if (days === 1) return "Yesterday";
  return d.toLocaleDateString([], { weekday: "short", day: "numeric", month: "short", year: d.getFullYear() === now.getFullYear() ? undefined : "numeric" });
}

/** Operations in order, grouped by day; each group keeps the order it was given. */
export function byDay(ops: Operation[], now = new Date()): [string, Operation[]][] {
  const groups: [string, Operation[]][] = [];
  for (const op of ops) {
    const day = dayOf(op.at_ms, now);
    const last = groups.at(-1);
    if (last && last[0] === day) last[1].push(op);
    else groups.push([day, [op]]);
  }
  return groups;
}

/** Whether History offers to undo it: it is in effect, or was left half way. */
export const undoable = (op: Operation) => op.state === "in effect" || op.state.startsWith("stuck") || op.state.startsWith("half-done");

/**
 * What Kiln did, in one voice: the CLI's own line (`describe` in kiln-platform) is a mix of
 * "D:\\…\\.env: KEY" and "x trusted for y". The path or name it is about goes under it. A kind
 * this app doesn't know keeps the CLI's words.
 */
export function operationText(op: Pick<Operation, "kind" | "description">): { text: string; where?: string } {
  const d = op.description;
  const after = (start: string) => (d.startsWith(start) ? d.slice(start.length) : undefined);
  switch (op.kind) {
    case "project.env.keys":
    case "project.php.defines": {
      const at = d.lastIndexOf(": ");
      if (at < 0) break;
      const where = d.slice(0, at);
      const parts = where.split(/[\\/]/).filter(Boolean);
      const file = parts.pop();
      return { text: `Set ${d.slice(at + 2)} in ${parts.length ? `${parts.pop()}'s ` : ""}${file}`, where };
    }
    case "dns.hosts.block": {
      const names = after("hosts file: ");
      if (!names) break;
      return { text: names === "Kiln's block removed" ? "Took Kiln's names out of the hosts file" : `Put ${names} in the hosts file` };
    }
    case "nrpt_rule": {
      const tld = /(\.[a-z0-9-]+) names?\b/.exec(d)?.[1];
      if (!tld) break;
      return { text: d.startsWith("every") ? `Turned on Kiln's own answers for every ${tld} name` : `Went back to the hosts file for ${tld} names` };
    }
    case "trust.ca.user":
      return { text: "Trusted Kiln's certificates for your account", where: after("trusted for your account: ") };
    case "trust.ca.system":
      return { text: "Trusted Kiln's certificates on this whole machine" };
    case "trust.ca.nss":
      return { text: `Trusted Kiln's certificates in ${after("Kiln's root CA trusted in ") ?? "a browser"}` };
    case "env.user_path.prepend": {
      const where = d.endsWith(" first on your user PATH") ? d.slice(0, -" first on your user PATH".length) : undefined;
      if (!where) break;
      return { text: /[\\/]shims$/.test(where) ? "Put php, composer and node first on your PATH" : "Put a folder first on your PATH", where };
    }
    case "env.shell_profile":
      return { text: "Put Kiln's commands on your PATH", where: after("Kiln's shims on PATH in ") };
    case "daemon.autostart": {
      const m = /^(.*) starts at login \((.*)\)$/.exec(d);
      if (!m) break;
      return { text: `Set ${m[1]} to start when you sign in`, where: m[2] };
    }
    case "php.ini.extension": {
      const m = /^(PHP [^:]+): (.+) turned (on|off)$/.exec(d);
      if (!m) break;
      return { text: `Turned ${m[2]} ${m[3]} in ${m[1]}` };
    }
  }
  return { text: d };
}

/** An operation in a list: what was done, and quietly where. */
export function OperationText({ op, quiet }: { op: Operation; quiet?: boolean }) {
  const { text, where } = operationText(op);
  return (
    <span className="min-w-0">
      <span className={`block text-sm ${quiet ? "text-text-2" : ""}`}>{text}</span>
      {where && (
        <span className="block truncate font-mono text-xs text-text-3" title={where}>
          {where}
        </span>
      )}
    </span>
  );
}

// History (ADR 0058 §3): everything Kiln changed, newest first, each undoable with its preview.
export function HistoryPage() {
  const [all, setAll] = useState(false);
  const history = useRead<HistoryList>("history.list", { all });
  const { confirm } = useChanges();
  const ops = history.data?.operations ?? [];
  return (
    <Page
      title="History"
      actions={<Switch label="Show undone" checked={all} onChange={setAll} />}
    >
      <p className="m-0 mb-4 max-w-[76ch] px-1 text-[13px] text-text-2">
        What Kiln changed in Windows, PHP and your projects' settings. Undo shows what it puts back first; an older change can need the newer ones undone before it.
      </p>
      <ReadState read={history} what="what Kiln changed" />
      {history.data && ops.length === 0 && (
        <p className="m-0 px-1 text-[13px] text-text-2">
          {history.data.hidden > 0 ? `Nothing Kiln changed is in effect now. ${history.data.hidden} earlier change${history.data.hidden === 1 ? " was" : "s were"} undone: Show undone lists them.` : "Nothing yet."}
        </p>
      )}
      {byDay(ops).map(([day, group]) => (
        <Section key={day} title={day}>
          {group.map((op) => {
            const inEffect = op.state === "in effect";
            return (
              <Row
                key={op.id}
                columns="36px 64px minmax(0,1fr) auto 56px"
                actions={
                  undoable(op) ? (
                    <Button variant="quiet" size="sm" aria-label={`Undo #${op.id}`} onClick={() => confirm(`Undo #${op.id}?`, ["undo", String(op.id)], `Undid #${op.id}.`)}>
                      Undo
                    </Button>
                  ) : undefined
                }
              >
                <span className="figures text-xs text-text-3">#{op.id}</span>
                <span className="figures text-xs text-text-3">{op.at_ms ? new Date(op.at_ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }) : ""}</span>
                <OperationText op={op} quiet={!inEffect} />
                <span className="text-right">{!inEffect && <Tag>{op.state}</Tag>}</span>
              </Row>
            );
          })}
        </Section>
      ))}
    </Page>
  );
}

export const statusOf: Record<Finding["status"], StatusState> = { ok: "running", info: "stopped", warn: "attention", fail: "failed" };
export const statusWord: Record<Finding["status"], string> = { ok: "OK", info: "Note", warn: "Check", fail: "Problem" };

/** Commands that ask before changing anything (the daemon's allow-list marks them): the app shows their preview. */
const previewed = [["init"], ["env", "use"], ["undo"], ["ca", "trust"], ["hosts", "sync"], ["dns", "on"], ["dns", "off"], ["shims", "install"]];

/** How the app runs a finding's fix: through its preview, or after asking in words. */
export function fixWay(run: string[]): "preview" | "ask" {
  return previewed.some((p) => p.every((w, i) => run[i] === w)) ? "preview" : "ask";
}

/** Problems first, then notes, then what's fine; each group in the doctor's order. */
export function worstFirst(findings: Finding[]): Finding[] {
  const rank = { fail: 0, warn: 1, info: 2, ok: 3 } as const;
  return findings
    .map((f, i) => [f, i] as const)
    .sort(([a, i], [b, j]) => rank[a.status] - rank[b.status] || i - j)
    .map(([f]) => f);
}

/** The doctor's areas in words (kiln-doctor's `Area`). */
const areas: Record<string, string> = {
  state: "Kiln's own state",
  environment: "Environment",
  ports: "Ports",
  web: "Web server",
  php: "PHP",
  sites: "Sites",
  dns: "Site names",
  certificates: "Certificates",
  shims: "Commands on your PATH",
  services: "Services",
  othertools: "Other tools",
};

/** Findings grouped by area, in the doctor's order. */
export function byArea(findings: Finding[]): [string, Finding[]][] {
  const groups = new Map<string, Finding[]>();
  for (const f of findings) groups.set(f.area, [...(groups.get(f.area) ?? []), f]);
  return [...groups];
}

// Doctor (ADR 0058 §4): `kiln doctor`'s findings, problems first, each with its fix.
export function DoctorPage() {
  const report = useRead<DoctorReport>("doctor.report");
  const { run, confirm } = useChanges();
  // A fix that is a Kiln command runs from here (the fifth run's point 2): one that asks
  // first shows its preview; the rest just run, and the report reloads when state changes.
  const fix = (f: Finding) => {
    if (!f.run) return;
    const command = `kiln ${f.run.join(" ")}`;
    if (fixWay(f.run) === "preview") confirm(`Run ${command}?`, f.run, `Ran ${command}.`);
    else void run(f.run, `Ran ${command}.`).then(() => report.reload());
  };
  const [everything, setEverything] = useState(false);
  const findings = report.data?.findings ?? [];
  const problems = findings.filter((f) => f.status === "fail" || f.status === "warn");
  // What needs the user first, whatever it is about (ADR 0103).
  const groups: [string, Finding[]][] = [
    ["Needs a look", worstFirst(problems)],
    ["Worth knowing", findings.filter((f) => f.status === "info")],
    ...(everything ? [["Fine", findings.filter((f) => f.status === "ok")] as [string, Finding[]]] : []),
  ];
  return (
    <Page
      title="Doctor"
      actions={
        <>
          <Switch label="Show what's fine" checked={everything} onChange={setEverything} />
          <Button size="sm" disabled={report.loading} onClick={report.reload}>
            {report.loading ? "Checking…" : "Check again"}
          </Button>
        </>
      }
    >
      {(report.data || !report.error) && (
        <p role="status" className="m-0 mb-4 max-w-[68ch] px-1 text-[13px] text-text-2">
          {!report.data || report.loading
            ? "Checking Kiln, its ports, the web server, PHP, sites, the hosts file and services…"
            : problems.length === 0
              ? `Nothing needs you: ${findings.filter((f) => f.status === "ok").length} checks passed.`
              : `${problems.length} thing${problems.length === 1 ? " needs" : "s need"} a look. Fix runs Kiln's fix; the others say what to do.`}
        </p>
      )}
      {report.error && <ReadState read={report} what="Kiln's checks" />}
      {groups.filter(([, group]) => group.length > 0).map(([title, group]) => (
        <Section key={title} title={title} meta={String(group.length)}>
          {group.map((f, i) => (
            <Row key={`${title}-${i}`} columns="90px minmax(0,1fr) auto">
              <Status state={statusOf[f.status]} label={statusWord[f.status]} />
              <span className="py-1">
                <span className="block text-xs text-text-3">{areas[f.area] ?? f.area}</span>
                <span className="text-[13px]">{f.message}</span>
                {f.fix && (
                  <span className="mt-1 block text-xs text-text-2">
                    Fix: <code className="font-mono text-xs text-text">{f.fix}</code>
                  </span>
                )}
              </span>
              {f.run && f.status !== "ok" ? (
                <Button size="sm" onClick={() => fix(f)}>
                  Fix
                </Button>
              ) : (
                <span />
              )}
            </Row>
          ))}
        </Section>
      ))}
    </Page>
  );
}
