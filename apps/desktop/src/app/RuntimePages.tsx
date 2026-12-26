import { Add16Regular, ArrowSync16Regular, Delete16Regular, MoreHorizontal16Regular } from "@fluentui/react-icons";
import { useCallback, useEffect, useState, type ReactNode } from "react";
import { Button } from "../components/Button";
import { Dialog } from "../components/Dialog";
import { Menu } from "../components/Menu";
import { Meter } from "../components/Meter";
import { Page } from "../components/Page";
import { Detail, Row, RowName, Section } from "../components/Rows";
import { Select } from "../components/Select";
import { SettingRow } from "../components/SettingRow";
import { Status } from "../components/Status";
import { Switch } from "../components/Switch";
import { Tag } from "../components/Tag";
import { call, message, type JobEvent, type NodeAvailable, type NodeList, type PhpAvailable, type PhpExtensions, type PhpList, type SitesList, type Updates, type XdebugStatus } from "./api";
import { useChanges } from "./Change";
import { ConfigEditor } from "./ConfigEditor";
import { fewNames, useRead } from "./hooks";
import { ReadState } from "./ReadState";
import { mainSites, projectSites } from "./SitesPage";

const minor = (version: string) => version.split(".").slice(0, 2).join(".");
const mb = (bytes: number) => `${(bytes / 1_048_576).toFixed(1)} MB`;
const cols = "minmax(170px,1fr) minmax(120px,1.4fr) 140px 32px";

/** A download's progress from a job's `progress` lines (ADR 0055 §4). */
export function useProgress() {
  const [progress, setProgress] = useState<{ label: string; done: number; total: number | null } | null>(null);
  const onLine = (e: JobEvent) => {
    if (e.type === "progress") setProgress({ label: e.label ?? "Downloading", done: e.done ?? 0, total: e.total ?? null });
  };
  return { progress, onLine, clear: () => setProgress(null) };
}

type Progress = NonNullable<ReturnType<typeof useProgress>["progress"]>;

function DownloadMeter({ progress }: { progress: Progress }) {
  return (
    <Meter
      label={progress.label}
      value={progress.done}
      max={progress.total ?? Math.max(progress.done, 1)}
      display={progress.total ? `${mb(progress.done)} of ${mb(progress.total)}` : mb(progress.done)}
    />
  );
}

export function ProgressLine({ progress }: { progress: Progress | null }) {
  return (
    progress && (
      <div className="mt-4">
        <DownloadMeter progress={progress} />
      </div>
    )
  );
}

interface Offer {
  line: string;
  version: string;
  detail: string;
  installed: boolean;
}

/** What can be installed, read from the network only when the user asks (ADR 0053 §4). */
function InstallDialog({ what, load, args, note, onClose }: { what: string; load: () => Promise<Offer[]>; args: (o: Offer) => string[]; note?: string; onClose: () => void }) {
  const { run } = useChanges();
  const { progress, onLine } = useProgress();
  const [offers, setOffers] = useState<Offer[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  // Once, when the dialog opens, and when asked again: it asks the network.
  const [first] = useState(() => load);
  const [asking, setAsking] = useState(true);
  const ask = useCallback(() => {
    setAsking(true);
    first()
      .then(
        (found) => {
          setOffers(found);
          setError(null);
        },
        (e) => setError(message(e)),
      )
      .finally(() => setAsking(false));
  }, [first]);
  useEffect(ask, [ask]);
  return (
    <Dialog
      open
      wide
      onClose={() => !busy && onClose()}
      title={`Install ${what}`}
      footer={
        <Button onClick={onClose} disabled={busy !== null}>
          Close
        </Button>
      }
    >
      {note && <p className="mt-0">{note}</p>}
      <ReadState read={{ data: offers ?? undefined, error: error ?? undefined, loading: asking, reload: ask }} what={`which versions of ${what} there are`} />
      {offers && (
        <ul className="m-0 max-h-[360px] list-none overflow-auto p-0">
          {offers.map((o) => (
            <Row key={o.version} columns="minmax(120px,1fr) minmax(120px,1fr) 100px">
              <RowName sub={o.detail}>
                <span className="figures">
                  {what} {o.version}
                </span>
              </RowName>
              <Detail>{o.installed ? "installed" : ""}</Detail>
              <span className="flex justify-end">
                <Button
                  size="sm"
                  disabled={o.installed || busy !== null}
                  onClick={async () => {
                    setBusy(o.version);
                    const ok = await run(args(o), `Installed ${what} ${o.version}.`, onLine);
                    setBusy(null);
                    if (ok) onClose();
                  }}
                >
                  {busy === o.version ? "Installing…" : "Install"}
                </Button>
              </span>
            </Row>
          ))}
        </ul>
      )}
      <ProgressLine progress={progress} />
    </Dialog>
  );
}

// PHP (ADR 0055): the versions Kiln keeps, which sites use each, and their extensions.
export function PhpPage() {
  const php = useRead<PhpList>("php.list");
  // Patch releases from windows.php.net (ADR 0064); none shown when it can't be reached.
  const updates = useRead<Updates>("updates.check");
  const newest = (version: string) => updates.data?.php.find((u) => u.version === version && u.update)?.newest;
  const sites = useRead<SitesList>("sites.list");
  const { run, ask } = useChanges();
  const { progress, onLine, clear } = useProgress();
  const [installing, setInstalling] = useState(false);
  const versions = php.data?.versions ?? [];
  const [chosen, setChosen] = useState<string | null>(null);
  // php.ini edited whole (ADR 0089).
  const [editing, setEditing] = useState<string | null>(null);
  // What a site without a version of its own runs on: the one chosen, or else the newest.
  const serves = php.data?.serves ?? php.data?.default;
  const shownFor = chosen ?? (serves ? minor(serves) : versions[0] ? minor(versions[0].version) : null);
  // Which version is being updated: its own row shows how far it is.
  const [updating, setUpdating] = useState<string | null>(null);
  const update = async (version: string) => {
    setUpdating(version);
    await run(["php", "update", minor(version)], `PHP ${minor(version)} is up to date.`, onLine);
    clear();
    setUpdating(null);
  };
  // An alias is its site's other name, not another site.
  const usedBy = (version: string) => mainSites(sites.data?.sites ?? []).filter((s) => s.php?.version === version).map((s) => s.host);

  return (
    <Page title="PHP" actions={<Button icon={<Add16Regular />} onClick={() => setInstalling(true)}>Install a version</Button>}>
      <Section title="Versions" meta="Kiln's own builds; a site uses the default unless it picks one">
        <ReadState as="li" read={php} what="which PHP versions there are" />
        {php.data && versions.length === 0 && <li className="border-b border-line px-1 py-4 text-[13px] text-text-2">No PHP yet: "Install a version" above.</li>}
        {versions.map((v) => {
          const isDefault = serves === v.version;
          const users = usedBy(v.version);
          return (
            <Row
              key={v.version}
              columns={cols}
              actions={
                <Menu
                  label={`More for PHP ${v.version}`}
                  trigger={(props) => <Button variant="quiet" aria-label={`More for PHP ${v.version}`} icon={<MoreHorizontal16Regular />} {...props} />}
                  items={[
                    ...(isDefault ? [] : [{ label: "Make it the default", onSelect: () => run(["php", "default", v.version], `PHP ${v.version} serves sites by default now.`) }]),
                    { label: "Extensions", onSelect: () => setChosen(minor(v.version)) },
                    { label: "Edit php.ini…", onSelect: () => setEditing(`php:${v.version}`) },
                    ...(v.xdebug_available
                      ? [
                          {
                            label: v.xdebug ? "Turn Xdebug off" : "Turn Xdebug on",
                            onSelect: () =>
                              run(
                                ["php", "xdebug", v.xdebug ? "off" : "on", "--php", v.version],
                                v.xdebug ? `Xdebug is off for PHP ${minor(v.version)}.` : `Xdebug is on for PHP ${minor(v.version)}: requests with its cookie are debugged.`,
                              ),
                          },
                        ]
                      : []),
                    ...(updating ? [] : [{ label: "Update to its newest patch", icon: <ArrowSync16Regular />, onSelect: () => void update(v.version) }]),
                    {
                      label: "Remove…",
                      icon: <Delete16Regular />,
                      danger: true,
                      groupStart: true,
                      onSelect: () =>
                        ask(
                          `Remove PHP ${v.version}?`,
                          users.length ? `${users.join(", ")} use it; they will use the default instead.` : "No site uses it.",
                          "Remove",
                          ["php", "remove", v.version],
                          `Removed PHP ${v.version}.`,
                        ),
                    },
                  ]}
                />
              }
            >
              <RowName sub={v.system ? "your distribution's" : undefined}>
                <span className="figures">PHP {v.version}</span>
                {isDefault && (
                  <span className="ml-2">
                    <Tag>default</Tag>
                  </span>
                )}
                {v.xdebug && (
                  <span className="ml-2">
                    <Tag>Xdebug</Tag>
                  </span>
                )}
              </RowName>
              {updating === v.version ? (
                <span className="py-1">{progress ? <DownloadMeter progress={progress} /> : <Status state="busy" />}</span>
              ) : (
                <Detail truncate title={users.join(", ")}>
                  {users.length ? `used by ${fewNames(users)}` : "no site uses it"}
                </Detail>
              )}
              <span className="flex justify-end">
                {!v.installed ? (
                  <Status state="attention" label="Missing on disk" />
                ) : (
                  newest(v.version) && (
                    <Button size="sm" disabled={updating !== null} onClick={() => void update(v.version)}>
                      {updating === v.version ? "Updating…" : `Update to ${newest(v.version)}`}
                    </Button>
                  )
                )}
              </span>
            </Row>
          );
        })}
      </Section>
      {versions.some((v) => v.xdebug) && <XdebugSection />}
      {editing && <ConfigEditor target={editing} onClose={() => setEditing(null)} />}
      {shownFor && <Extensions php={shownFor} lines={[...new Set(versions.map((v) => minor(v.version)))]} onChoose={setChosen} />}
      {installing && (
        <InstallDialog
          what="PHP"
          onClose={() => setInstalling(false)}
          load={async () =>
            (await call<PhpAvailable>("php.available")).releases.map((r) => ({ line: r.line, version: r.version, detail: r.archive, installed: r.installed }))
          }
          args={(o) => ["php", "install", o.version]}
          note="phpredis comes with it, as with Herd: Laravel's fastest Redis client. Its switch is under the version's extensions."
        />
      )}
    </Page>
  );
}

/** The debug worker's modes, toggled one at a time; never none (ADR 0088 §1). */
export function toggledModes(modes: string[], mode: string, on: boolean): string[] {
  const order = ["debug", "profile", "trace"];
  const next = on ? [...new Set([...modes, mode])] : modes.filter((m) => m !== mode);
  return order.filter((m) => next.includes(m));
}

// Xdebug on demand (ADR 0061, 0088): what the debug worker runs on a trigger, and the
// profiles and traces it wrote.
function XdebugSection() {
  const status = useRead<XdebugStatus>("xdebug.status");
  const { run } = useChanges();
  const s = status.data;
  const code = (text: string) => <code className="font-mono text-xs text-text">{text}</code>;
  const words: Record<string, [string, ReactNode]> = {
    debug: ["Step through code", <>In your editor, on 127.0.0.1:9003. Your browser's Xdebug helper starts it (its {code("XDEBUG_SESSION")} cookie).</>],
    profile: ["Profile requests", <>A cachegrind file for each request with {code("?XDEBUG_TRIGGER=1")}, or a cookie of that name, for QCacheGrind or PhpStorm.</>],
    trace: ["Trace requests", <>Every function call of such a request, in a file.</>],
  };
  return (
    <Section title="Debugging" meta="with Xdebug, only for requests that ask for it" action={s && s.files.length > 0 ? <Button size="sm" onClick={() => run(["php", "xdebug", "clear"], "Deleted the profiles and traces.")}>Clear files</Button> : undefined}>
      {s &&
        ["debug", "profile", "trace"].map((mode) => (
          <SettingRow
            key={mode}
            title={words[mode][0]}
            control={
              <Switch
                hideLabel
                label={words[mode][0]}
                checked={s.modes.includes(mode)}
                disabled={s.modes.length === 1 && s.modes.includes(mode)}
                onChange={(on) => run(["php", "xdebug", "mode", toggledModes(s.modes, mode, on).join(",")], `The debug worker runs ${toggledModes(s.modes, mode, on).join(", ")} now.`)}
              />
            }
          >
            {words[mode][1]}
          </SettingRow>
        ))}
      <li className="border-b border-line px-1 py-3 text-xs text-text-2">Test coverage needs none of this: a run with --coverage on a site's Commands tab loads Xdebug itself.</li>
      {s && (s.modes.includes("profile") || s.modes.includes("trace") || s.files.length > 0) && (
        <li className="border-b border-line px-1 py-3 text-xs text-text-2">
          <span className="block break-all font-mono">{s.output_dir}</span>
          {s.files.length === 0
            ? "No profiles or traces yet."
            : s.files.slice(0, 8).map((f) => (
                <span key={f.name} className="mt-1 flex justify-between gap-3 font-mono">
                  <span className="truncate">{f.name}</span>
                  <span className="figures">{(f.bytes / 1048576).toFixed(1)} MB</span>
                </span>
              ))}
        </li>
      )}
    </Section>
  );
}

function Extensions({ php, lines, onChoose }: { php: string; lines: string[]; onChoose: (line: string) => void }) {
  const ext = useRead<PhpExtensions>("php.extensions", { php });
  const { run } = useChanges();
  return (
    <Section
      title={`Extensions in PHP ${php}`}
      meta="a change restarts that version's workers; History can undo it"
      action={lines.length > 1 ? <Select label="PHP version" hideLabel value={php} onChange={(e) => onChoose(e.target.value)} options={lines.map((l) => ({ value: l, label: `PHP ${l}` }))} /> : undefined}
    >
      <ReadState as="li" read={ext} what={`PHP ${php}'s extensions`} />
      {ext.data?.static_build && <li className="px-1 py-4 text-[13px] text-text-2">This build has its extensions compiled in: they can't be turned on or off.</li>}
      {ext.data && ext.data.toggles.length > 0 && (
        <li className="grid grid-cols-3 gap-x-10 gap-y-3 border-b border-line px-1 py-4">
          {ext.data.toggles.map((t) => (
            <Switch key={t.name} label={t.name} checked={t.on} onChange={(on) => run(["php", "ext", on ? "on" : "off", t.name, "--php", php], `${t.name} is ${on ? "on" : "off"} in PHP ${php}.`)} />
          ))}
        </li>
      )}
      {ext.data && ext.data.built_in.length > 0 && (
        <li className="px-1 py-3 text-xs text-text-3">
          Built in, always on: <span className="font-mono">{ext.data.built_in.join(", ")}</span>
        </li>
      )}
      {/* PECL extensions Kiln pins (ADR 0067): added once, then a switch like the others. */}
      {ext.data && !ext.data.static_build && !ext.data.toggles.some((t) => t.name === "redis") && (
        <li className="flex items-center justify-between gap-4 border-t border-line px-1 py-3">
          <span className="text-[13px] text-text-2">
            <span className="font-medium text-text">phpredis</span>: a fast Redis client from PECL, checked against Kiln's pin. Laravel then uses{" "}
            <code className="font-mono text-xs">REDIS_CLIENT=phpredis</code>.
          </span>
          <Button size="sm" onClick={() => run(["php", "ext", "add", "redis", "--php", php], `phpredis is on in PHP ${php}.`)}>
            Add phpredis
          </Button>
        </li>
      )}
    </Section>
  );
}

// Node (ADR 0055): the versions Kiln keeps, and which sites run each.
export function NodePage() {
  const node = useRead<NodeList>("node.list");
  const sites = useRead<SitesList>("sites.list");
  const { run, ask } = useChanges();
  const [installing, setInstalling] = useState(false);
  const versions = node.data?.versions ?? [];
  const usedBy = (version: string) => projectSites(sites.data?.sites ?? []).filter((s) => s.node.used !== false && s.node.version === version).map((s) => s.host);
  return (
    <Page title="Node" actions={<Button icon={<Add16Regular />} onClick={() => setInstalling(true)}>Install a version</Button>}>
      <Section title="Versions" meta="from nodejs.org, signatures checked; a project picks one with .nvmrc, .node-version or kiln.toml">
        <ReadState as="li" read={node} what="which Node versions there are" />
        {node.data && versions.length === 0 && <li className="border-b border-line px-1 py-4 text-[13px] text-text-2">No Node yet: "Install a version" above.</li>}
        {versions.map((v) => {
          const isDefault = node.data?.default === v.version;
          const users = usedBy(v.version);
          return (
            <Row
              key={v.version}
              columns={cols}
              actions={
                <Menu
                  label={`More for Node ${v.version}`}
                  trigger={(props) => <Button variant="quiet" aria-label={`More for Node ${v.version}`} icon={<MoreHorizontal16Regular />} {...props} />}
                  items={[
                    ...(isDefault ? [] : [{ label: "Make it the default", onSelect: () => run(["node", "default", v.version], `Node ${v.version} is the default now.`) }]),
                    {
                      label: "Remove…",
                      icon: <Delete16Regular />,
                      danger: true,
                      groupStart: true,
                      onSelect: () =>
                        ask(
                          `Remove Node ${v.version}?`,
                          `Its folder goes, with any packages installed globally in it.${users.length ? ` ${users.join(", ")} use it.` : ""}`,
                          "Remove",
                          ["node", "remove", v.version],
                          `Removed Node ${v.version}.`,
                        ),
                    },
                  ]}
                />
              }
            >
              <RowName sub={v.lts ? `LTS ${v.lts}` : undefined}>
                <span className="figures">Node {v.version}</span>
                {isDefault && (
                  <span className="ml-2">
                    <Tag>default</Tag>
                  </span>
                )}
              </RowName>
              <Detail truncate title={users.join(", ")}>
                {users.length ? `used by ${fewNames(users)}` : "no site uses it"}
              </Detail>
              <span />
            </Row>
          );
        })}
      </Section>
      {installing && (
        <InstallDialog
          what="Node"
          onClose={() => setInstalling(false)}
          load={async () =>
            (await call<NodeAvailable>("node.available")).releases.map((r) => ({
              line: String(r.line),
              version: r.version,
              detail: `${r.lts ? `LTS ${r.lts} · ` : ""}${r.date}`,
              installed: r.installed,
            }))
          }
          args={(o) => ["node", "install", o.version]}
        />
      )}
    </Page>
  );
}
