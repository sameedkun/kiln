import { Checkmark16Regular } from "@fluentui/react-icons";
import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { Button } from "../components/Button";
import { Logo } from "../components/Logo";
import { Select } from "../components/Select";
import { SettingRow } from "../components/SettingRow";
import { Switch } from "../components/Switch";
import { call, message, pickFolder, runJob, setOnboardingDismissed, siteName, type HerdPlan, type PhpAvailable, type SetupStatus } from "./api";
import { useChanges } from "./Change";
import { useRead } from "./hooks";
import { ReadState } from "./ReadState";
import { ProgressLine, useProgress } from "./RuntimePages";

// First-run onboarding (ADR 0057): each step says what it changes, every change runs as a job
// with its preview where the command has one, and only the web server and PHP can't be
// skipped. Steps already done say so. Five steps (ADR 0103): what belongs together shares one,
// but each change to Windows keeps its own question.

interface Step {
  id: string;
  title: string;
  done: (s: SetupStatus) => boolean;
  required?: boolean;
}

const served = (s: SetupStatus) => s.web.installed && s.web.running;
const trusted = (s: SetupStatus) => s.ca.exists && s.ca.trusted !== false;

export const steps: Step[] = [
  { id: "server", title: "Web server and PHP", done: (s) => served(s) && s.php.versions.length > 0, required: true },
  // Kiln answers every name itself (ADR 0078): one approval, then no hosts-file prompts.
  { id: "names", title: "HTTPS and names", done: (s) => trusted(s) && s.wildcard_dns === true },
  { id: "projects", title: "Projects", done: (s) => s.hosts.sites > 0 && s.hosts.missing.length === 0 },
  { id: "windows", title: "Terminal and sign-in", done: (s) => s.shims_on_path && s.login_item === "app" },
  { id: "done", title: "Ready", done: () => false },
];

/** The first step that isn't done yet, after `from`. */
export function nextStep(status: SetupStatus | undefined, from: number): number {
  for (let i = from + 1; i < steps.length; i++) {
    if (!status || !steps[i].done(status) || steps[i].id === "done") return i;
  }
  return steps.length - 1;
}

export function Onboarding({ onClose, onMigrate }: { onClose: () => void; onMigrate: (what: "sites" | "databases") => void }) {
  const status = useRead<SetupStatus>("setup.status");
  const [at, setAt] = useState(0);
  const step = steps[at];
  const done = status.data ? step.done(status.data) : false;
  const next = () => setAt((i) => nextStep(status.data, i));
  const finish = () => {
    setOnboardingDismissed(true);
    onClose();
  };

  // The window behind is inert meanwhile (MainApp), so focus stays here: each step starts at
  // its heading, and closing gives focus back to what opened this.
  const body = useRef<HTMLElement>(null);
  useEffect(() => body.current?.querySelector("h1")?.focus(), [at]);
  useEffect(() => {
    const before = document.activeElement;
    return () => {
      if (before instanceof HTMLElement && before.isConnected) before.focus();
    };
  }, []);

  return (
    <div role="dialog" aria-modal="true" aria-labelledby="onboarding-title" className="backdrop absolute inset-x-0 bottom-0 top-11 z-30 grid grid-cols-[260px_1fr]">
      <aside className="glass m-2 mr-0 flex flex-col rounded-panel p-5">
        <div className="mb-6 flex items-center gap-2.5 font-semibold">
          <Logo size={22} /> Set up
        </div>
        <ol className="m-0 flex list-none flex-col gap-1 p-0">
          {steps.map((s, i) => {
            const finished = status.data ? s.done(status.data) : false;
            return (
              <li key={s.id}>
                <button
                  type="button"
                  aria-current={i === at ? "step" : undefined}
                  onClick={() => setAt(i)}
                  className={`flex h-9 w-full items-center gap-3 rounded-item px-2.5 text-left text-[13px] ${
                    i === at ? "bg-glass-strong font-semibold text-text" : "text-text-2 hover:bg-hover"
                  }`}
                >
                  <span
                    className={`grid size-[22px] shrink-0 place-items-center rounded-full border text-[11px] ${
                      finished ? "border-transparent bg-ok text-white" : i === at ? "border-transparent bg-ink text-on-ink" : "border-line-strong"
                    }`}
                  >
                    {finished ? <Checkmark16Regular aria-label="done" className="size-3" /> : i + 1}
                  </span>
                  {s.title}
                </button>
              </li>
            );
          })}
        </ol>
        <p className="m-0 mt-auto text-xs text-text-3">Each change to Windows is shown first, and History can undo it.</p>
      </aside>

      <main ref={body} className="overflow-auto px-12 py-10">
        <div className="max-w-[640px]">
          <StepBody id={step.id} status={status.data} done={done} reload={status.reload} onMigrate={onMigrate} />
          <ReadState read={status} what="what is set up" />
          <div className="mt-8 flex items-center gap-2 border-t border-line pt-5">
            {step.id === "done" && (
              <Button variant="ink" onClick={finish}>
                Open Kiln
              </Button>
            )}
            {step.id !== "done" && (
              <>
                {/* The first step can't be skipped, only left for later: Kiln serves nothing without it. */}
                {(done || !step.required) && (
                  <Button variant={done ? "ink" : "default"} onClick={next}>
                    {done ? "Next" : "Skip"}
                  </Button>
                )}
                <Button variant="quiet" className={at > 0 ? "ml-auto" : done ? undefined : "-ml-3"} onClick={finish}>
                  {at > 0 ? "Finish later" : "Not now"}
                </Button>
              </>
            )}
          </div>
        </div>
      </main>
    </div>
  );
}

function Heading({ title, children }: { title: string; children: ReactNode }) {
  return (
    <>
      <h1 id="onboarding-title" tabIndex={-1} className="m-0 mb-2 outline-none text-[26px] leading-9 font-[650] tracking-[-.02em]">
        {title}
      </h1>
      <div className="mb-6 max-w-[62ch] text-sm text-text-2">{children}</div>
    </>
  );
}

function Done({ children }: { children: ReactNode }) {
  return (
    <p className="m-0 flex items-center gap-2 text-sm text-ok">
      <Checkmark16Regular aria-hidden="true" /> {children}
    </p>
  );
}

/** With Herd on this PC, its sites come over together. Nothing is said when it isn't, or can't be read. */
function FromHerd({ onOpen }: { onOpen: () => void }) {
  const plan = useRead<HerdPlan>("migrate.sites").data;
  const ready = (plan?.items ?? []).filter((i) => i.state === "ready");
  if (!plan?.herd || ready.length === 0) return null;
  return (
    <div className="mb-6 border-b border-line pb-6">
      <p className="m-0 mb-2 text-sm">Laravel Herd is on this PC. Kiln can set up its sites here in one go, and leaves Herd as it is.</p>
      <Button variant="ink" onClick={onOpen}>
        Look at Herd's sites…
      </Button>
    </div>
  );
}

function StepBody({ id, status, done, reload, onMigrate }: { id: string; status?: SetupStatus; done: boolean; reload: () => void; onMigrate: (what: "sites" | "databases") => void }) {
  const { run, confirm, names } = useChanges();
  const { progress, onLine, clear } = useProgress();
  // Which button is working: it says so, the others wait.
  const [working, setWorking] = useState<string | null>(null);
  const busy = working !== null;
  const work = async (button: string, fn: () => Promise<unknown>) => {
    setWorking(button);
    await fn();
    clear();
    setWorking(null);
    reload();
  };

  switch (id) {
    case "server":
      return <ServerStep status={status} done={done} work={work} busy={busy} progress={progress} onLine={onLine} clear={clear} />;
    case "names":
      return (
        <>
          <Heading title="HTTPS and names">So https://shop.test opens in your browser, without a warning. Windows asks you about each of these once.</Heading>
          <Parts>
            <Part
              title="Trusted HTTPS"
              done={status && trusted(status) ? "Trusted" : undefined}
              action="Set up HTTPS…"
              working={working === "ca"}
              disabled={busy}
              onClick={() =>
                work("ca", async () => {
                  if (!status?.ca.exists && !(await run(["ca", "init"], null, onLine))) return;
                  await confirm("Trust Kiln's certificate authority?", ["ca", "trust"], "Windows trusts Kiln's certificates now.");
                })
              }
            >
              Kiln makes its own certificate authority, valid only for .test names, and asks Windows to trust it for your account. In Windows' security prompt, check the name says Kiln, then click Yes.
            </Part>
            <Part
              title="Every .test name"
              done={status?.wildcard_dns ? "Kiln answers them" : undefined}
              action="Show the change…"
              working={working === "dns"}
              disabled={busy}
              onClick={() => work("dns", () => confirm("Answer every .test name?", ["dns", "on"], "Kiln answers every .test name now: new sites work at once."))}
            >
              One rule sends .test names to Kiln on this PC, with an administrator's approval, and every site you add later works at once. Without it, each new name goes in the hosts file, with a prompt each time.
            </Part>
          </Parts>
        </>
      );
    case "projects":
      return (
        <>
          <Heading title="Your projects">Park a folder of projects and each folder in it becomes a site, or link one project.</Heading>
          <FromHerd onOpen={() => onMigrate("sites")} />
          <div className="flex flex-wrap gap-2">
            <Button
              disabled={busy}
              onClick={async () => {
                const folder = await pickFolder("Choose a folder of projects: each folder in it becomes a site");
                if (folder) work("park", () => run(["park", folder], null));
              }}
            >
              {working === "park" ? "Working…" : "Park a folder…"}
            </Button>
            <Button
              disabled={busy}
              onClick={async () => {
                const folder = await pickFolder("Choose a project folder");
                // The same check as the Sites page: nothing a command line could misread.
                const name = siteName(folder?.split(/[\\/]/).filter(Boolean).pop()?.replace(/[^A-Za-z0-9-]/g, "-") ?? "");
                // Over HTTPS once Kiln's CA is trusted: browsers try https:// first (P4G-02).
                if (folder && name) work("link", () => run(["link", name, "--path", folder, ...(status?.ca.trusted ? ["--secure"] : [])], null));
              }}
            >
              {working === "link" ? "Working…" : "Link one project…"}
            </Button>
          </div>
          {status && status.hosts.sites > 0 && (
            <div className="mt-6">
              {status.hosts.missing.length === 0 ? (
                <Done>
                  {status.hosts.sites} site{status.hosts.sites === 1 ? "" : "s"}, each found by name.
                </Done>
              ) : (
                <>
                  <p className="m-0 mb-2 text-sm">
                    Browsers can't find {status.hosts.missing.length === 1 ? "this site" : `${status.hosts.missing.length} sites`} by name yet: {status.hosts.missing.slice(0, 4).join(", ")}
                    {status.hosts.missing.length > 4 ? "…" : ""}
                  </p>
                  <Button variant="ink" onClick={names}>
                    Set up their names…
                  </Button>
                </>
              )}
            </div>
          )}
          <div className="mt-6">
            <p className="m-0 mb-2 text-sm">Databases in DBngin, Herd or XAMPP? Kiln can copy them over. That has a page of its own; Settings opens this set-up again.</p>
            <Button onClick={() => onMigrate("databases")}>Move databases in…</Button>
          </div>
        </>
      );
    case "windows":
      return (
        <>
          <Heading title="Terminal and sign-in">So your terminal runs each project's own versions, and Kiln is there when you start your PC.</Heading>
          <Parts>
            <Part
              title="Commands in your terminal"
              done={status?.shims_on_path ? "On your PATH" : undefined}
              action="Show the change…"
              working={working === "shims"}
              disabled={busy}
              onClick={() => work("shims", () => confirm("Put Kiln's commands on your PATH?", ["shims", "install"], "Kiln's commands are on your PATH: open a new terminal to use them."))}
            >
              Puts Kiln's php, composer and node first on your PATH, so a terminal in a project runs the versions it asks for. New terminals pick them up.
            </Part>
            <Part
              title="Start when you sign in"
              done={status?.login_item === "app" ? "On" : undefined}
              action="Show the change…"
              working={working === "login"}
              disabled={busy}
              onClick={() => work("login", () => confirm("Start Kiln when you sign in?", ["app", "enable"], "Kiln now starts in the tray when you sign in."))}
            >
              Kiln starts in the tray, and keeps your sites and services running.
            </Part>
          </Parts>
        </>
      );
    default:
      return (
        <>
          {status && !status.ready ? (
            <Heading title="Not ready yet">Kiln can't serve sites without its web server and PHP: the first step installs them. Settings opens this set-up again.</Heading>
          ) : (
            <Heading title="Kiln is ready">Every change to Windows is listed in History, where it can be undone. Settings opens this set-up again.</Heading>
          )}
          <dl className="m-0 border-t border-line text-[13px] [&>div:last-child]:border-b-0">
            {summary(status).map(([what, how]) => (
              <div key={what} className="grid grid-cols-[180px_1fr] gap-4 border-b border-line px-1 py-2.5">
                <dt className="text-text-2">{what}</dt>
                <dd className="figures m-0">{how}</dd>
              </div>
            ))}
          </dl>
        </>
      );
  }
}

/** What is set up, for the last step. */
function summary(s?: SetupStatus): [string, string][] {
  if (!s) return [];
  return [
    ["Web server", s.web.running ? "Running" : s.web.installed ? "Stopped" : "Not installed"],
    ["PHP", s.php.versions.join(", ") || "None yet"],
    ["HTTPS", trusted(s) ? "Trusted" : "Not set up"],
    ["Site names", s.wildcard_dns ? "Kiln answers every .test name" : "From the hosts file"],
    ["Sites", String(s.hosts.sites)],
    ["Commands on your PATH", s.shims_on_path ? "Yes" : "No"],
    ["Starts when you sign in", s.login_item === "app" ? "Yes" : "No"],
  ];
}

/** The changes of a step that has more than one: each is asked about on its own. */
function Parts({ children }: { children: ReactNode }) {
  return <ul className="m-0 list-none border-t border-line p-0 [&>li:last-child]:border-b-0">{children}</ul>;
}

function Part({ title, done, action, working, disabled, onClick, children }: { title: string; done?: string; action: string; working: boolean; disabled: boolean; onClick: () => void; children: ReactNode }) {
  return (
    <SettingRow
      title={title}
      control={
        done ? (
          <Done>{done}</Done>
        ) : (
          <Button aria-label={working ? undefined : `${title}: ${action}`} disabled={disabled} onClick={onClick}>
            {working ? "Working…" : action}
          </Button>
        )
      }
    >
      {children}
    </SettingRow>
  );
}

/** The web server and PHP: nothing is served without both, so one button gets what is missing. */
function ServerStep({
  status,
  done,
  work,
  busy,
  progress,
  onLine,
  clear,
}: {
  status?: SetupStatus;
  done: boolean;
  work: (button: string, fn: () => Promise<unknown>) => Promise<void>;
  busy: boolean;
  progress: ReturnType<typeof useProgress>["progress"];
  onLine: ReturnType<typeof useProgress>["onLine"];
  clear: () => void;
}) {
  const [lines, setLines] = useState<string[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [line, setLine] = useState("");
  const [composer, setComposer] = useState(true);
  const needsPhp = status !== undefined && status.php.versions.length === 0;
  const ask = useCallback(() => {
    setError(null);
    call<PhpAvailable>("php.available").then(
      (a) => {
        const offered = [...new Set(a.releases.map((r) => r.line))].sort((x, y) => Number(y.split(".")[1]) - Number(x.split(".")[1]) || y.localeCompare(x));
        setLines(offered);
        setLine(offered[0] ?? "");
      },
      (e) => setError(message(e)),
    );
  }, []);
  useEffect(() => {
    if (needsPhp) ask();
  }, [needsPhp, ask]);

  // Its failure stays on the step, where a toast would be gone in six seconds.
  const job = async (args: string[]) => {
    clear();
    const end = await runJob(args, "apply", onLine).catch((e) => ({ ok: false, last: { message: message(e) } }));
    if (!end.ok) setError(end.last.message ?? "That didn't work.");
    return end.ok;
  };
  const install = () =>
    work("server", async () => {
      setError(null);
      if (!status?.web.installed && !(await job(["web", "install"]))) return;
      if (needsPhp && !(await job(["php", "install", line]))) return;
      if (needsPhp && composer && !status?.composer && !(await job(["composer", "install"]))) return;
      if (!status?.web.running) await job(["web", "start"]);
    });
  const missing = [...(status?.web.installed ? [] : ["the web server"]), ...(needsPhp ? [`PHP ${line}`.trim()] : [])];

  if (done) {
    return (
      <>
        <Heading title="Web server and PHP">Kiln serves your PHP projects at names like shop.test.</Heading>
        <div className="flex flex-col gap-2">
          <Done>The web server is running.</Done>
          <Done>PHP {status?.php.versions.join(", ")} installed.</Done>
        </div>
      </>
    );
  }
  return (
    <>
      <Heading title="Welcome to Kiln">
        Kiln serves your PHP projects at names like shop.test, each with its own PHP and Node, the databases it needs, and HTTPS. First it needs a web server and PHP: Kiln downloads both, checks them against the hashes it
        pins, and runs them as you, not as an administrator.
      </Heading>
      {status && (
        <div className="flex flex-col gap-4">
          {needsPhp && lines && (
            <>
              <Select label="PHP version" className="w-[160px]" disabled={busy} value={line} onChange={(e) => setLine(e.target.value)} options={lines.map((l) => ({ value: l, label: `PHP ${l}` }))} />
              {!status.composer && (
                <div className="max-w-[360px]">
                  <Switch checked={composer} onChange={setComposer} disabled={busy} label="Include Composer" description="Downloaded from getcomposer.org and checked" />
                </div>
              )}
            </>
          )}
          {needsPhp && !lines && !error && <p className="m-0 text-[13px] text-text-2">Asking which PHP versions there are…</p>}
          {error && (
            <p role="alert" className="m-0 max-w-[62ch] whitespace-pre-line text-[13px] text-text">
              {error}
            </p>
          )}
          <div>
            {needsPhp && !lines ? (
              error && <Button onClick={ask}>Try again</Button>
            ) : (
              <Button variant="ink" disabled={busy || (needsPhp && !line)} onClick={install}>
                {busy ? "Working…" : missing.length ? `Install ${missing.join(" and ")}` : "Start the web server"}
              </Button>
            )}
          </div>
        </div>
      )}
      <div className="max-w-[420px]">
        <ProgressLine progress={progress} />
      </div>
    </>
  );
}
