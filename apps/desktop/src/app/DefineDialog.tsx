import { Add16Regular, Dismiss16Regular } from "@fluentui/react-icons";
import { useState } from "react";
import { Button } from "../components/Button";
import { Select } from "../components/Select";
import { TextArea } from "../components/TextArea";
import { TextField } from "../components/TextField";
import { useToast } from "../components/Toast";
import { call, message, pickDefinition, pickProgram, type ServicesCatalog } from "./api";
import { useChanges } from "./Change";
import { definitionOf, draftOf, emptyDraft, fitsForm, hasComments, isRight, kindFrom, toToml, wrongWith, type Definition, type Draft } from "./definition";
import { fewNames, useRead } from "./hooks";
import { ReadState } from "./ReadState";
import { JobDialog } from "./ServicesPage";

// A program of the user's own as a service (ADR 0115): the form is written as the file of ADR 0110,
// staged with kilnd, and `kiln service define` reads it, shows what it would run, and asks. The page
// never writes the file, and what is kept is what the question showed.

/** `services.definition`: what Kiln keeps of one. */
interface Kept {
  kind: string;
  path: string;
  text: string;
  said: Definition | null;
  wrong: string | null;
  instances: string[];
}

export const link = "shrink-0 text-text-2 underline decoration-dotted underline-offset-2 hover:text-ember";

export function DefineDialog({ of, onKept, onClose }: { /** One that Kiln has; a new one without. */ of?: string; onKept?: (kind: string) => void; onClose: () => void }) {
  const kept = useRead<Kept>(of ? "services.definition" : null, { kind: of });
  const catalog = useRead<ServicesCatalog>("services.catalog");
  const { confirm } = useChanges();
  const toast = useToast();
  const [typed, setTyped] = useState<Draft | null>(null);
  // The short name follows the name until it is typed itself.
  const [ownKind, setOwnKind] = useState(false);
  // Nothing is called wrong before it was left, or the user asked to go on.
  const [left, setLeft] = useState<Record<string, boolean>>({});

  const was = kept.data?.said ?? null;
  const holds = !was || fitsForm(was);
  const first = was ? draftOf(of!, was) : emptyDraft(of);
  const draft = typed ?? first;
  const set = (more: Partial<Draft>) => setTyped({ ...draft, ...more });
  const taken = of ? [] : [...(catalog.data?.kinds ?? []), ...(catalog.data?.wrong ?? [])].map((k) => k.kind);
  const wrong = wrongWith(draft, Boolean(was?.download), taken);
  // One that Kiln has may be wrong as it is: said at once, or the button would be off without a word.
  const shown = (field: string, why?: string) => (left[field] || was ? why : undefined);
  const leave = (field: string) => () => setLeft((l) => ({ ...l, [field]: true }));
  const next = isRight(wrong) ? definitionOf(draft, was) : null;
  const same = was !== null && next !== null && toToml(next) === toToml(was);
  const ready = (!of || (kept.data !== undefined && holds)) && next !== null && !same;

  /** Kiln reads it, shows what it would run and asks: kept only on a yes to that. */
  const keep = async (kind: string, name: string, text: string, instances: string[]) => {
    try {
      const { token } = await call<{ token: string }>("config.stage", { text });
      const goesOn = instances.length ? ` ${fewNames(instances)} ${instances.length === 1 ? "goes" : "go"} on as before until restarted.` : "";
      const made = await confirm(`Keep ${name} as a service?`, ["service", "define", "--staged", token, "--kind", kind], onKept && !goesOn ? null : `Kept ${name}.${goesOn}`);
      if (made) onKept?.(kind);
      return made;
    } catch (e) {
      toast({ message: message(e), error: true });
      return false;
    }
  };
  const fromFile = async () => {
    try {
      const file = await pickDefinition("Choose a service's .toml file");
      // Changing one, the file is that one's, whatever a copy of it was called.
      const kind = of ?? file?.kind;
      if (file && kind && (await keep(kind, was?.name ?? kind, file.text, kept.data?.instances ?? [])) && !onKept) onClose();
    } catch (e) {
      toast({ message: message(e), error: true });
    }
  };

  // Open where there is something in it, until the user says otherwise: not by what is typed in it.
  const [extra, setExtra] = useState<boolean | null>(null);
  const more = extra ?? Boolean(first.stop || first.variables || first.web);
  const roles = draft.ports.map((p) => p.role.trim()).filter(Boolean);
  return (
    <JobDialog title={of ? `Change ${was?.name ?? of}` : "A program of your own"} action="Show what it runs" ready={ready} wide onClose={onClose} work={() => keep(draft.kind, next!.name, toToml(next!), kept.data?.instances ?? [])}>
      <p className="mb-4 mt-0">
        {of ? "It counts from its next start. " : "For something Kiln doesn't have, such as a message broker. Kiln starts it, keeps it running, and gives it a port and a log. "}
        {/* A word in the text: what it does is said by its own dialog. */}
        <button type="button" className={link} onClick={fromFile}>
          {of ? "Take it from a file…" : "Have a file for it?"}
        </button>
      </p>
      {of && <ReadState read={kept} what={`what Kiln keeps of ${of}`} />}
      {kept.data?.wrong && (
        <p role="alert" className="mb-4 mt-0 text-text">
          Its file can't be read: {kept.data.wrong}. What you write here replaces it.
        </p>
      )}
      {kept.data && !holds && (
        <p role="alert" className="m-0 text-text">
          Its file says something this form can't hold, such as a line break. Change a copy of <span className="break-all font-mono text-[12px]">{kept.data.path}</span>, then take it from there.
        </p>
      )}
      {(!of || kept.data) && holds && (
        <div className="flex flex-col gap-4">
          <div className="grid grid-cols-[1.4fr_1fr] gap-4">
            <TextField
              label="Name"
              maxLength={40}
              placeholder="NATS"
              value={draft.name}
              onChange={(e) => set({ name: e.target.value, ...(of || ownKind ? {} : { kind: kindFrom(e.target.value) }) })}
              onBlur={leave("name")}
              error={shown("name", wrong.name)}
            />
            <TextField
              label="Short name"
              mono
              maxLength={30}
              placeholder="nats"
              value={draft.kind}
              disabled={Boolean(of)}
              title={of ? "It can't be changed: services that run are known by it." : undefined}
              onChange={(e) => {
                setOwnKind(e.target.value !== "");
                set({ kind: e.target.value });
              }}
              onBlur={leave("kind")}
              error={shown("kind", wrong.kind) ?? (draft.kind && taken.includes(draft.kind) ? wrong.kind : undefined)}
            />
          </div>
          <TextField
            label={was?.download ? "Program, in the download" : "Program"}
            mono
            placeholder={was?.download ? undefined : "D:\\Tools\\nats-server.exe"}
            value={draft.program}
            onChange={(e) => set({ program: e.target.value })}
            onBlur={leave("program")}
            error={shown("program", wrong.program)}
            hint={was?.download ? `${was.version}, from ${was.download.url}. For another version, ${kept.data?.instances.length ? `remove ${fewNames(kept.data.instances)} first (the data stays), then ` : ""}take it from a file.` : undefined}
            addon={
              was?.download ? undefined : (
                <Button
                  onClick={async () => {
                    const file = await pickProgram("Choose the program");
                    if (file) set({ program: file });
                  }}
                >
                  Choose…
                </Button>
              )
            }
          />
          <TextArea
            label="Arguments"
            placeholder="--addr 127.0.0.1 --port {port} --store_dir {data}"
            value={draft.args}
            onChange={(e) => set({ args: e.target.value })}
            onBlur={leave("args")}
            error={shown("args", wrong.args)}
            hint="Kiln fills in {port}, and {data}: a folder for its files. Have it listen on 127.0.0.1, or your network can reach it."
          />
          <fieldset className="m-0 min-w-0 border-0 p-0">
            <legend className="mb-1.5 p-0 text-[13px] font-medium">Ports it opens</legend>
            <div className="flex flex-col gap-2">
              {draft.ports.map((p, i) => {
                const change = (to: Partial<typeof p>) => set({ ports: draft.ports.map((o, n) => (n === i ? { ...o, ...to } : o)), ...(to.role !== undefined && draft.web && draft.web === p.role ? { web: to.role } : {}) });
                const why = shown(`port ${i}`, wrong.ports[i]);
                return (
                  <div key={i}>
                    <div className="flex items-center gap-2">
                      <Plain label={`Name of port ${i + 1}`} className="w-[120px]" placeholder="main" value={p.role} wrong={Boolean(why)} onChange={(role) => change({ role })} />
                      <Plain label={`Port ${i + 1}`} className="w-[92px]" placeholder="4222" value={p.port} wrong={Boolean(why)} onChange={(port) => change({ port })} onBlur={leave(`port ${i}`)} />
                      {draft.ports.length > 1 && <Button variant="quiet" aria-label={`Remove port ${i + 1}`} icon={<Dismiss16Regular />} onClick={() => set({ ports: draft.ports.filter((_, n) => n !== i), ...(draft.web === p.role ? { web: "" } : {}) })} />}
                      {i === 0 && <span className="min-w-0 text-xs text-text-2">{kept.data?.instances.length ? `${fewNames(kept.data.instances)} ${kept.data.instances.length === 1 ? "keeps" : "keep"} the port it has: its own page changes that.` : draft.ports.length > 1 ? "The one apps connect to: {port}" : "The one it usually has. Taken? Then the next free one."}</span>}
                      {i > 0 && p.role.trim() && <span className="min-w-0 truncate font-mono text-xs text-text-2">{`{port.${p.role.trim()}}`}</span>}
                    </div>
                    {why && (
                      <p role="alert" className="m-0 mt-1 text-xs text-bad">
                        {why}
                      </p>
                    )}
                  </div>
                );
              })}
            </div>
            <Button size="sm" className="mt-2" icon={<Add16Regular />} onClick={() => set({ ports: [...draft.ports, { role: draft.ports.some((p) => p.role === "http") ? "" : "http", port: "" }] })}>
              Another port
            </Button>
          </fieldset>
          <TextArea
            label="For a site's .env (optional)"
            placeholder="NATS_URL=nats://127.0.0.1:{port}"
            value={draft.dotenv}
            onChange={(e) => set({ dotenv: e.target.value })}
            onBlur={leave("dotenv")}
            error={shown("dotenv", wrong.dotenv)}
            hint="One to a line. Kiln sets them when you wire a site to it, and shows them first."
          />
          <details open={more} onToggle={(e) => e.currentTarget.open !== more && setExtra(e.currentTarget.open)}>
            <summary className="cursor-default text-[13px] text-text-2 hover:text-text">Web page, stopping, environment</summary>
            <div className="mt-3 flex flex-col gap-4">
              <Select
                label="Web page"
                className="w-[240px]"
                value={roles.includes(draft.web) ? draft.web : ""}
                onChange={(e) => set({ web: e.target.value })}
                options={[{ value: "", label: "It has none" }, ...roles.map((r) => ({ value: r, label: `On its port ${r}` }))]}
              />
              <TextArea
                label="Command that stops it"
                rows={1}
                placeholder="{program} --signal quit"
                value={draft.stop}
                onChange={(e) => set({ stop: e.target.value })}
                onBlur={leave("stop")}
                error={shown("stop", wrong.stop)}
                hint="Without one, Kiln ends the program. A database needs one, or it may have to repair its files."
              />
              <TextArea label="Environment variables for it" rows={2} placeholder="LOG_DIR={data}" value={draft.variables} onChange={(e) => set({ variables: e.target.value })} onBlur={leave("variables")} error={shown("variables", wrong.variables)} />
            </div>
          </details>
          {kept.data?.said && hasComments(kept.data.text) && <p className="m-0 text-xs text-text-2">Its file has comments. Saving from here writes it anew, without them.</p>}
        </div>
      )}
    </JobDialog>
  );
}

/** A small field in a row of them, named for those who can't see the row. */
function Plain({ label, wrong, onChange, className, ...rest }: { label: string; wrong: boolean; value: string; placeholder?: string; className: string; onChange: (value: string) => void; onBlur?: () => void }) {
  return (
    <input
      aria-label={label}
      aria-invalid={wrong || undefined}
      spellCheck={false}
      onChange={(e) => onChange(e.target.value)}
      className={`h-8 shrink-0 rounded-control border bg-[color-mix(in_srgb,var(--bg)_60%,white)] px-2.5 font-mono text-[13px] text-text outline-none placeholder:text-text-3 focus:border-ember focus:shadow-[0_0_0_3px_var(--ember-soft)] dark:bg-hover ${wrong ? "border-bad" : "border-line-strong"} ${className}`}
      {...rest}
    />
  );
}
