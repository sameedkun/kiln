import { Search16Regular } from "@fluentui/react-icons";
import { useEffect, useId, useRef, useState } from "react";
import type { ServicesList, SitesList } from "./api";
import { isDevProcess } from "./api";
import { useChanges } from "./Change";
import { mainSites } from "./SitesPage";

// "Go to…" (ADR 0051 §3): the title bar's field, or Ctrl+K. Type part of a name, and Enter goes
// there or does it. It has what the window already knows: its pages, sites and services.

export interface Entry {
  id: string;
  label: string;
  /** What it is, on the right. */
  kind: string;
  /** The keys that go there, without opening this. */
  keys?: string;
  /** Other words it is found by. */
  words?: string;
  /** Shown only once something is typed: it does something rather than going somewhere. */
  command?: boolean;
  run: () => void;
}

/** The entries that have every word typed, the best first: a name that starts with them, then a
 * word in it that does, then anywhere. Places come before commands. */
export function matches(entries: Entry[], typed: string, limit = 9): Entry[] {
  const words = typed.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return entries.filter((e) => !e.command).slice(0, limit);
  const rank = (e: Entry): number | null => {
    const label = e.label.toLowerCase();
    const all = `${label} ${e.kind.toLowerCase()} ${(e.words ?? "").toLowerCase()}`;
    if (!words.every((w) => all.includes(w))) return null;
    const first = words[0];
    const at = label.startsWith(first) ? 0 : label.split(/[^a-z0-9]+/).some((part) => part.startsWith(first)) ? 1 : label.includes(first) ? 2 : 3;
    return at + (e.command ? 0.5 : 0);
  };
  return entries
    .map((e, n) => ({ e, n, at: rank(e) }))
    .filter((x) => x.at !== null)
    .sort((a, b) => a.at! - b.at! || a.n - b.n)
    .slice(0, limit)
    .map((x) => x.e);
}

export function useEntries(sites: SitesList | undefined, services: ServicesList | undefined, pages: { id: string; label: string; keys?: string }[], go: (page: string) => void): Entry[] {
  const { run, open } = useChanges();
  const hosts = mainSites(sites?.sites ?? []);
  const own = (services?.instances ?? []).filter((i) => !isDevProcess(i));
  return [
    ...hosts.map((s) => ({ id: `site:${s.host}`, label: s.host, kind: "Site", words: s.framework ?? s.driver, run: () => go(`site:${s.host}`) })),
    ...own.map((i) => ({ id: `service:${i.name}`, label: i.name, kind: "Service", words: i.kind, run: () => go(`service:${i.name}`) })),
    ...pages.map((p) => ({ id: `page:${p.id}`, label: p.label, kind: "Page", keys: p.keys, run: () => go(p.id) })),
    { id: "page:migrate", label: "Move databases in", kind: "Page", words: "migrate import herd dbngin xampp copy upgrade server", run: () => go("migrate") },
    { id: "page:migrate:sites", label: "Move sites in from Herd", kind: "Page", words: "migrate import laravel herd parked links", run: () => go("migrate:sites") },
    ...hosts.map((s) => ({ id: `open:${s.host}`, label: `Open ${s.host}`, kind: "In the browser", command: true, run: () => void open(s.host) })),
    ...(sites?.proxies ?? []).map((p) => ({ id: `open:${p.host}`, label: `Open ${p.host}`, kind: "In the browser", words: "proxy", command: true, run: () => void open(p.host) })),
    ...own
      .filter((i) => !i.external)
      .flatMap((i) =>
        (i.enabled ? (["restart", "stop"] as const) : (["start"] as const)).map((verb) => ({
          id: `${verb}:${i.name}`,
          label: `${{ start: "Start", stop: "Stop", restart: "Restart" }[verb]} ${i.name}`,
          kind: "Service",
          words: i.kind,
          command: true,
          run: () => void run(["service", verb, i.name], `${{ start: "Started", stop: "Stopped", restart: "Restarted" }[verb]} ${i.name}.`),
        })),
      ),
  ];
}

export function GoTo({ open, onClose, entries }: { open: boolean; onClose: () => void; entries: Entry[] }) {
  const ref = useRef<HTMLDialogElement>(null);
  const [typed, setTyped] = useState("");
  const [at, setAt] = useState(0);
  const listId = useId();
  const found = matches(entries, typed);
  const chosen = Math.min(at, Math.max(found.length - 1, 0));

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    if (open && !dialog.open) {
      setTyped("");
      setAt(0);
      if (typeof dialog.showModal === "function") dialog.showModal();
      else dialog.setAttribute("open", "");
    } else if (!open && dialog.open) {
      if (typeof dialog.close === "function") dialog.close();
      else dialog.removeAttribute("open");
    }
  }, [open]);

  const pick = (e: Entry | undefined) => {
    if (!e) return;
    onClose();
    e.run();
  };

  return (
    <dialog
      ref={ref}
      aria-label="Go to"
      onCancel={(e) => {
        e.preventDefault();
        onClose();
      }}
      // A click beside it closes it: the dialog's own box is what is left around the panel.
      onClick={(e) => e.target === ref.current && onClose()}
      className="glass-pop mx-auto mb-auto mt-[7px] w-[min(520px,calc(100%-48px))] overflow-hidden rounded-[14px] p-0 text-text backdrop:bg-[var(--smoke)]"
    >
      <div className="flex items-center gap-2 border-b border-line px-3.5">
        <Search16Regular aria-hidden="true" className="shrink-0 text-text-3" />
        <input
          type="text"
          role="combobox"
          autoFocus
          aria-label="Go to a site, service or command"
          aria-expanded={found.length > 0}
          aria-controls={listId}
          aria-activedescendant={found[chosen] ? `${listId}-${chosen}` : undefined}
          placeholder="Go to a site, service or command"
          spellCheck={false}
          autoComplete="off"
          value={typed}
          onChange={(e) => {
            setTyped(e.target.value);
            setAt(0);
          }}
          onKeyDown={(e) => {
            const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
            if (step && found.length) {
              e.preventDefault();
              setAt((chosen + step + found.length) % found.length);
            } else if (e.key === "Enter") {
              e.preventDefault();
              pick(found[chosen]);
            } else if (e.key === "Escape") {
              e.preventDefault();
              onClose();
            }
          }}
          className="h-11 min-w-0 flex-1 bg-transparent text-sm outline-none placeholder:text-text-3"
        />
      </div>
      <ul id={listId} role="listbox" aria-label="Results" className="m-0 max-h-[min(420px,60vh)] list-none overflow-y-auto p-1.5">
        {found.map((e, n) => (
          <li
            key={e.id}
            id={`${listId}-${n}`}
            role="option"
            aria-selected={n === chosen}
            onMouseMove={() => n !== chosen && setAt(n)}
            onClick={() => pick(e)}
            className={`flex h-9 cursor-default items-center gap-3 rounded-item px-2.5 text-[13.5px] ${n === chosen ? "bg-press text-text" : "text-text-2"}`}
          >
            <span className="min-w-0 flex-1 truncate font-medium">{e.label}</span>
            <span className="shrink-0 text-xs text-text-3">{e.kind}</span>
            {e.keys && <kbd className="shrink-0 rounded border border-line-strong px-[5px] font-sans text-[11px] text-text-3">{e.keys.replace("+", " ")}</kbd>}
          </li>
        ))}
      </ul>
      {found.length === 0 && (
        <p role="status" className="m-0 px-4 pb-4 text-[13px] text-text-2">
          Nothing here is called “{typed.trim()}”.
        </p>
      )}
    </dialog>
  );
}
