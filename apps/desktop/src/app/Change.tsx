import { createContext, Fragment, useCallback, useContext, useRef, useState, type ReactNode } from "react";
import { Button } from "../components/Button";
import { Dialog } from "../components/Dialog";
import { useDismissToast, useToast } from "../components/Toast";
import { call, message, openSite, runJob, type JobEvent, type KilnSettings } from "./api";

// Making a change from the app (ADR 0053 §4): commands that ask before changing anything
// show their preview in a dialog first, and run only when the user confirms; the others
// run straight away. Progress shows in one place: where the change was started. A page or
// dialog that shows a job's lines itself passes `onLine`, and gets no toast for its
// progress; the outcome is a toast, drawn once no dialog is open.

type Preview = NonNullable<JobEvent["changes"]>[number];

interface Ask {
  title: string;
  args: string[];
  /** `null`: whoever asked shows the outcome. */
  done: string | null;
  events: JobEvent[];
  phase: "previewing" | "ready" | "applying";
  error?: string;
  /** The change was tried and failed: Confirm tries again. */
  failed?: boolean;
  /** Words above the preview: why it's offered. */
  intro?: string;
  /** The button's words, instead of Confirm. */
  action?: string;
  /** Another way to the same end, offered beside it. */
  instead?: { label: string; ask: Ask };
}

interface Changes {
  /** Runs a command that changes something at once; says how it went. `onLine` sees its
   * lines as they come, such as a download's progress: a caller that passes it shows the
   * job itself, so no progress toast is shown. `done` null: the caller shows the outcome. */
  run: (args: string[], done: string | null, onLine?: (event: JobEvent) => void) => Promise<boolean>;
  /** Shows a command's preview, and runs it if the user confirms. Answers whether it was made
   * (or there was nothing to change), once its dialog has closed: false after a Cancel, so a
   * dialog that asked for it can stay open with what was typed. `done` null: as for `run`. */
  confirm: (title: string, args: string[], done: string | null) => Promise<boolean>;
  /** Opens a site in the browser; if its name doesn't resolve yet, offers a way. */
  open: (host: string) => void;
  /** For a change without a preview of its own (unlink, remove): asks in words first. */
  ask: (title: string, body: string, action: string, args: string[], done: string) => void;
  /** Makes the sites' names reach this PC: offers Kiln's own answers (ADR 0078), or the
   * hosts file. Shows nothing when every name already resolves. */
  names: () => void;
}

/** Whether a command adds a name browsers need: a site, a parked folder, a tool or a service
 * with a web page. A dev process (`--project`: queue, scheduler, Vite…) adds none. */
export function addsNames(args: string[]): boolean {
  if (args[0] === "service" && args[1] === "add") return !args.includes("--project");
  return ["link", "park", "proxy", "init"].includes(args[0]) || (args[0] === "domain" && args[1] === "add") || (args[0] === "tool" && args[1] === "add");
}

/** A download's progress in a few words: "Downloading mysql.zip · 34 of 120 MB". */
export function progressText(e: JobEvent): string {
  const mb = (n: number) => (n / 1_048_576).toFixed(0);
  const label = e.label ?? "Downloading";
  const done = e.done ?? 0;
  return e.total ? `${label} · ${mb(done)} of ${mb(e.total)} MB` : `${label} · ${mb(done)} MB`;
}

/** Whether a preview's lines change nothing: every before is its after (or there is none). */
export function changesNothing(events: JobEvent[]): boolean {
  const previews = events.filter((e) => e.type === "preview");
  // A command that asks without a preview still means to change something: never skip its question.
  return previews.length > 0 && previews.every((e) => (e.changes ?? []).every((c) => c.before === c.after));
}

/** What a preview that changes nothing found, in its own words, for the toast in place of a dialog. */
export function nothingText(events: JobEvent[]): string {
  const said = events.filter((e) => e.type === "note" && e.text?.trim() && e.text.trim() !== "Nothing was changed.").map((e) => e.text!.trim());
  return said.length ? said.join(" ") : "Nothing needs changing.";
}

/** A value that is a list: the hosts block's lines, or a PATH's entries. */
function listOf(c: Preview): string | null {
  const text = `${c.before ?? ""}${c.after ?? ""}`;
  if (text.includes("\n")) return "\n";
  if (/\bpath\b/i.test(c.target) && text.includes(";")) return ";";
  return null;
}

/** What a list change adds and removes, and the whole list after it (the third run's point 6). */
export function listChange(c: Preview): { added: string[]; removed: string[]; moved: boolean; after: string[] } | null {
  const sep = listOf(c);
  if (!sep) return null;
  const split = (s: string | null) => (s ?? "").split(sep).map((x) => x.trim()).filter(Boolean);
  const before = split(c.before);
  const after = split(c.after);
  const added = after.filter((x) => !before.includes(x));
  const removed = before.filter((x) => !after.includes(x));
  const kept = after.filter((x) => before.includes(x));
  const moved = kept.join(sep) !== before.filter((x) => after.includes(x)).join(sep);
  return { added, removed, moved, after };
}

/** Whether all of it is new, or all of it goes: one value for each, and nothing to compare. */
export const oneSided = (changes: Preview[]): boolean => changes.length > 1 && changes.every((c) => listOf(c) === null) && (changes.every((c) => c.before === null && c.after !== null) || changes.every((c) => c.after === null && c.before !== null));

/** Breaks where a word ends, and inside one only when it has to; two spaces stay two. */
const wraps = "whitespace-pre-wrap [overflow-wrap:anywhere]";
/** Whether values are shown letter after letter, so that Hebrew or Arabic ones in a path don't turn it
 * round: for a program somebody else may have written the file of. Elsewhere it would only be hard to read. */
const ExactContext = createContext(false);
const Exact = ({ children }: { children: string | null }) => {
  const exact = useContext(ExactContext);
  return children === null ? "(none)" : exact ? <bdo dir="ltr">{children}</bdo> : children;
};

function OneSided({ changes }: { changes: Preview[] }) {
  return (
    <div className="rounded-lg border border-line p-3 text-xs">
      {/* The same list for both, so it says which. */}
      <p className="m-0 mb-2 text-text-3">{changes[0].before === null ? "All of this is new:" : "All of this goes away:"}</p>
      <dl className="m-0 grid grid-cols-[minmax(90px,max-content)_minmax(0,1fr)] gap-x-4 gap-y-2">
        {changes.map((c, i) => (
          <Fragment key={i}>
            <dt className={`text-text-2 ${wraps}`}>{c.target}</dt>
            <dd className={`m-0 font-mono text-text ${wraps}`}>
              <Exact>{c.after ?? c.before}</Exact>
            </dd>
          </Fragment>
        ))}
      </dl>
    </div>
  );
}

function ChangeView({ c }: { c: Preview }) {
  const list = listChange(c);
  if (!list) {
    return (
      <div className="mb-2 rounded-lg border border-line p-2.5 font-mono text-xs">
        <div className={`mb-1 text-text-2 ${wraps}`}>{c.target}</div>
        {c.before === c.after ? (
          <div className={wraps}>
            <span className="text-text-3">as before </span>
            <Exact>{c.after}</Exact>
          </div>
        ) : (
          <>
            <div className={wraps}>
              <span className="text-text-3">before </span>
              <Exact>{c.before}</Exact>
            </div>
            <div className={wraps}>
              <span className="text-text-3">after </span>
              <Exact>{c.after}</Exact>
            </div>
          </>
        )}
      </div>
    );
  }
  const first = list.added.length === 1 && list.after[0] === list.added[0];
  return (
    <div className="mb-2 rounded-lg border border-line p-2.5 text-xs">
      <div className="mb-1.5 break-all font-mono text-text-2">{c.target}</div>
      <ul className="m-0 list-none p-0 font-mono">
        {list.added.map((x) => (
          <li key={`+${x}`} className="break-all text-text">
            <span className="text-ok">+ </span>
            {x}
            {first && <span className="font-sans text-text-3"> (first)</span>}
          </li>
        ))}
        {list.removed.map((x) => (
          <li key={`-${x}`} className="break-all text-text-2 line-through decoration-text-3">
            <span className="text-bad no-underline">− </span>
            {x}
          </li>
        ))}
      </ul>
      {list.moved && list.added.length === 0 && list.removed.length === 0 && <p className="m-0">The same entries, in a new order.</p>}
      {list.after.length > 0 && <details className="mt-1.5">
        <summary className="cursor-default text-text-3 hover:text-text-2">
          All {list.after.length} {list.after.length === 1 ? "entry" : "entries"} after the change
        </summary>
        <ol className="m-0 mt-1 list-none p-0 font-mono text-text-2">
          {list.after.map((x) => (
            <li key={x} className="break-all">
              {x}
            </li>
          ))}
        </ol>
      </details>}
    </div>
  );
}

/** Whether a modal (a dialog, the onboarding) is open: its button shows the work instead. */
const modalOpen = () => document.querySelector('dialog[open], [role="dialog"][aria-modal="true"]') !== null;

const Context = createContext<Changes>({ run: async () => false, confirm: async () => false, open: () => {}, ask: () => {}, names: () => {} });
export const useChanges = () => useContext(Context);

export function ChangeProvider({ children }: { children: ReactNode }) {
  const toast = useToast();
  const dismiss = useDismissToast();
  // Changes running now, by their arguments: a second click on the same one waits for it.
  const running = useRef(new Set<string>());
  const [ask, setAsk] = useState<Ask | null>(null);
  const [plain, setPlain] = useState<{ title: string; body: string; action: string; args: string[]; done: string; busy: boolean; error?: string } | null>(null);
  // Who waits for the open question's answer (`confirm`).
  const waiting = useRef<((made: boolean) => void) | null>(null);
  const answer = useCallback((made: boolean) => {
    waiting.current?.(made);
    waiting.current = null;
  }, []);
  // An offer of names already on screen or being worked out: one at a time.
  const offering = useRef(false);

  // The sites' names, after a change that adds one or when a name doesn't resolve (the third
  // run's points 11 and 13). While Kiln answers every name itself, nothing is needed; else,
  // if the hosts file lacks a name, Kiln first offers to answer them all (one approval, and
  // never a hosts prompt again), with the hosts file as the other way. A preview that would
  // change nothing is never shown.
  const names = useCallback(async () => {
    if (offering.current) return;
    offering.current = true;
    try {
      const settings = await call<KilnSettings>("settings.get").catch(() => null);
      if (settings?.wildcard_dns) return;
      const hostsEvents: JobEvent[] = [];
      const end = await runJob(["hosts", "sync"], "preview", (e) => hostsEvents.push(e)).catch(() => null);
      if (!end?.needs_confirmation || changesNothing(hostsEvents)) return;
      const hosts: Ask = { title: "Add the names to the hosts file?", args: ["hosts", "sync"], done: "Browsers find the sites by name now.", events: hostsEvents, phase: "ready" };
      const dnsEvents: JobEvent[] = [];
      const dnsArgs = ["dns", "on"];
      answer(false);
      setAsk({
        title: "Find every site by name from now on?",
        intro: `Browsers look .${settings?.tld ?? "test"} names up in Windows' hosts file, and each new name there needs an administrator prompt. Kiln can answer every .${settings?.tld ?? "test"} name itself instead: one prompt now, and every site you add later just works. Settings → Sites switches back.`,
        action: "Turn it on",
        args: dnsArgs,
        done: `Kiln answers every .${settings?.tld ?? "test"} name now: new sites work at once.`,
        events: dnsEvents,
        phase: "previewing",
        instead: { label: "Use the hosts file", ask: hosts },
      });
      const dns = await runJob(dnsArgs, "preview", (e) => dnsEvents.push(e)).catch(() => null);
      // Without Kiln's own answers (another program's rule, an older kiln): the hosts file.
      setAsk((a) => (a?.args !== dnsArgs ? a : dns?.needs_confirmation ? { ...a, events: [...dnsEvents], phase: "ready" } : hosts));
    } finally {
      offering.current = false;
    }
  }, [answer]);

  /** Runs a job, with a progress toast only when nothing else shows it. */
  const execute = useCallback(
    async (args: string[], onLine?: (event: JobEvent) => void): Promise<{ ok: boolean; error?: string }> => {
      const key = args.join("\u0000");
      if (running.current.has(key)) return { ok: false, error: "Already on it: that change is still running." };
      running.current.add(key);
      // A change that takes a moment says so, and what it's doing, until it ends: unless
      // the caller shows its lines, or a dialog's button shows it's working.
      let working: number | null = null;
      let latest = "Working…";
      const say = (text: string) => {
        latest = text;
        if (working !== null) toast({ message: text, sticky: true, replaces: working });
      };
      const timer = onLine ? undefined : setTimeout(() => !modalOpen() && (working = toast({ message: latest, sticky: true })), 400);
      try {
        const end = await runJob(args, "apply", (e) => {
          if (e.type === "progress") say(progressText(e));
          else if (e.type === "step" && e.text) say(`${e.text}…`);
          else if (e.type === "note" && e.text?.trim()) say(e.text.trim().length > 90 ? `${e.text.trim().slice(0, 89)}…` : e.text.trim());
          onLine?.(e);
        });
        if (end.ok) {
          if (addsNames(args)) names();
          return { ok: true };
        }
        return { ok: false, error: end.last.message ?? `kiln ${args.join(" ")} failed` };
      } catch (e) {
        return { ok: false, error: message(e) };
      } finally {
        clearTimeout(timer);
        if (working !== null) dismiss(working);
        running.current.delete(key);
      }
    },
    [toast, dismiss, names],
  );

  // The last failure's toast: trying again takes it away, or it would still be there beside
  // the success (a dialog stays open after a failure).
  const failure = useRef<number | null>(null);
  const run = useCallback(
    async (args: string[], done: string | null, onLine?: (event: JobEvent) => void) => {
      if (failure.current !== null) dismiss(failure.current);
      failure.current = null;
      const end = await execute(args, onLine);
      if (end.ok && done) toast({ message: done });
      if (!end.ok) failure.current = toast({ message: end.error ?? "That didn't work.", error: true });
      return end.ok;
    },
    [execute, toast, dismiss],
  );

  /** Shows what a change would do: the question's own answer is kept in `waiting`. */
  const look = useCallback((title: string, args: string[], done: string | null) => {
    const events: JobEvent[] = [];
    const mine = waiting.current;
    setAsk({ title, args, done, events, phase: "previewing" });
    runJob(args, "preview", (e) => events.push(e))
      .then((end) => {
        // A change of nothing gets no dialog, only what the command found ("… already points
        // at mysql-9.7."): the fourth run's wiring dialog offered a Confirm that couldn't be pressed.
        if (end.ok && (!end.needs_confirmation || changesNothing(events))) {
          setAsk((a) => (a && a.args === args ? null : a));
          if (waiting.current === mine) answer(true);
          toast({ message: nothingText(events) });
          return;
        }
        setAsk((a) =>
          a && a.args === args
            ? end.needs_confirmation
              ? { ...a, events: [...events], phase: "ready" }
              : { ...a, events: [...events], phase: "ready", error: end.last.message }
            : a,
        );
      })
      .catch((e) => setAsk((a) => (a ? { ...a, phase: "ready", error: message(e) } : a)));
  }, [toast, answer]);

  const confirm = useCallback((title: string, args: string[], done: string | null) => {
    // One question at a time: an earlier one still open is answered by this one taking its place.
    answer(false);
    const made = new Promise<boolean>((resolve) => (waiting.current = resolve));
    look(title, args, done);
    return made;
  }, [look, answer]);

  // The dialog stays open while it works, with "Working…" in its button; a failure is shown
  // in it, and the outcome's toast once it has closed.
  const apply = async () => {
    if (!ask) return;
    setAsk({ ...ask, phase: "applying" });
    const end = await execute([...ask.args, ...(ask.events.find((e) => e.type === "confirm")?.with ?? [])]);
    if (!end.ok) return setAsk({ ...ask, phase: "ready", error: end.error, failed: true });
    setAsk(null);
    answer(true);
    if (ask.done) toast({ message: ask.done });
  };
  const cancel = () => {
    setAsk(null);
    answer(false);
  };

  const previews = ask?.events.filter((e) => e.type === "preview") ?? [];
  // What the command said before it asked; after the question comes only the preview run's
  // own "Nothing was changed.", which reads wrong in a dialog that is still asking.
  const asked = ask?.events.findIndex((e) => e.type === "confirm") ?? -1;
  const notes = (asked >= 0 ? ask?.events.slice(0, asked) : ask?.events)?.filter((e) => e.type === "note" || e.type === "warning") ?? [];
  const question = ask?.events.find((e) => e.type === "confirm")?.question;
  // A failed apply leaves the preview ready: Confirm tries again. A preview that can't go
  // ahead (nothing to change, an error) shows only why.
  const stopped = Boolean(ask?.error) && !ask?.failed;
  const blocked = ask?.phase !== "ready" || stopped;
  // A yes to what was shown (`with`) can't be given again once it failed, as something may be another
  // now: it is looked at anew.
  const stale = Boolean(ask?.failed) && (ask?.events ?? []).some((e) => e.type === "confirm" && e.with?.length);

  return (
    <Context.Provider
      value={{
        run,
        confirm,
        names,
        open: (host) =>
          openSite(host).catch((e) => {
            const text = message(e);
            if (text.startsWith("not-in-hosts: ")) names();
            else toast({ message: text, error: true });
          }),
        ask: (title, body, action, args, done) => setPlain({ title, body, action, args, done, busy: false }),
      }}
    >
      {children}
      <Dialog
        open={ask !== null}
        onClose={() => ask?.phase !== "applying" && cancel()}
        title={ask?.title ?? ""}
        wide
        footer={
          <>
            <Button onClick={cancel} disabled={ask?.phase === "applying"}>
              Cancel
            </Button>
            {ask?.instead && (
              <Button onClick={() => ask.instead && setAsk(ask.instead.ask)} disabled={ask.phase === "applying"}>
                {ask.instead.label}
              </Button>
            )}
            <Button variant="ink" onClick={() => (stale && ask ? look(ask.title, ask.args, ask.done) : apply())} disabled={blocked}>
              {ask?.phase === "applying" ? "Working…" : stale ? "Look again" : (ask?.action ?? "Confirm")}
            </Button>
          </>
        }
      >
        {ask?.intro && <p className="m-0 mb-3">{ask.intro}</p>}
        {ask?.phase === "previewing" && <p className="m-0">Working out what will change…</p>}
        {ask?.error && (
          <p role="alert" className="m-0 mb-2 text-text">
            {ask.error}
          </p>
        )}
        {notes.map((n, i) => (
          <p key={i} className="m-0 mb-1">
            {n.text}
          </p>
        ))}
        <ExactContext value={ask?.args[0] === "service" && ask.args[1] === "define"}>
          {!stopped && previews.map((p, i) => (
            <div key={i} className="mt-3">
              <p className="m-0 mb-2 font-medium text-text">{p.summary}</p>
              {p.changes && oneSided(p.changes) ? <OneSided changes={p.changes} /> : p.changes?.map((c, j) => <ChangeView key={j} c={c} />)}
            </div>
          ))}
        </ExactContext>
        {question && !stopped && <p className="m-0 mt-3 text-text">{question}</p>}
      </Dialog>
      <Dialog
        open={plain !== null}
        onClose={() => !plain?.busy && setPlain(null)}
        title={plain?.title ?? ""}
        footer={
          <>
            <Button onClick={() => setPlain(null)} disabled={plain?.busy}>
              Cancel
            </Button>
            <Button
              variant="ink"
              disabled={plain?.busy}
              onClick={async () => {
                if (!plain) return;
                setPlain({ ...plain, busy: true, error: undefined });
                const end = await execute(plain.args);
                if (!end.ok) return setPlain({ ...plain, busy: false, error: end.error });
                setPlain(null);
                toast({ message: plain.done });
              }}
            >
              {plain?.busy ? "Working…" : plain?.action}
            </Button>
          </>
        }
      >
        {plain?.body}
        {plain?.error && (
          <p role="alert" className="m-0 mt-3 text-text">
            {plain.error}
          </p>
        )}
      </Dialog>
    </Context.Provider>
  );
}
