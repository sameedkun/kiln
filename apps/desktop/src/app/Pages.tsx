import { useEffect, useState } from "react";
import { Button } from "../components/Button";
import { Dialog } from "../components/Dialog";
import { Select } from "../components/Select";
import { TextField } from "../components/TextField";
import { Page } from "../components/Page";
import { Row, Section } from "../components/Rows";
import { SettingRow } from "../components/SettingRow";
import { Switch } from "../components/Switch";
import { Tabs } from "../components/Tabs";
import { loginItem, onEvent, pickFolder, setStartIn, setToasts, settingsGet, type AppSettings, type Footprint, type EditorInfo, type KilnSettings, type SnapshotSettings, type SetupStatus } from "./api";
import { useChanges } from "./Change";
import { UpdatesSection } from "./KilnUpdate";
import { useRead } from "./hooks";
import { ReadState } from "./ReadState";

/** Settings' tabs (ADR 0103), each reached as the page `settings:<id>`. */
export const settingsTabs = [
  { id: "general", label: "General" },
  { id: "sites", label: "Sites" },
  { id: "data", label: "Data" },
  { id: "assistants", label: "AI assistants" },
  { id: "about", label: "About" },
];

// Settings: the app's own, then Kiln's (ADR 0058 §5), by what they are about.
export function Settings({ tab, setUp, go }: { tab?: string; setUp: () => void; go: (page: string) => void }) {
  const current = settingsTabs.some((t) => t.id === tab) ? tab! : "general";
  return (
    <Page title="Settings">
      <Tabs tabs={settingsTabs} current={current} onSelect={(id) => go(`settings:${id}`)}>
        {current === "general" && <GeneralSettings setUp={setUp} />}
        {current === "sites" && (
          <>
            <KilnSection />
            <NamesSection />
          </>
        )}
        {current === "data" && (
          <>
            <Section title="From other tools">
              <SettingRow title="Move sites in from Herd" control={<Button size="sm" onClick={() => go("migrate:sites")}>Open…</Button>}>
                Sets up Herd's folders, sites, HTTPS, PHP versions and proxies in Kiln. Herd stays as it is.
              </SettingRow>
              <SettingRow title="Move databases in" control={<Button size="sm" onClick={() => go("migrate")}>Open…</Button>}>
                Copies databases from DBngin, Herd, XAMPP or another server on this PC, and checks each copy.
              </SettingRow>
            </Section>
            <ServicesSection />
            <SnapshotsSection />
          </>
        )}
        {current === "assistants" && <AssistantsSection />}
        {current === "about" && (
          <>
            <UpdatesSection />
            <FootprintSection />
          </>
        )}
      </Tabs>
    </Page>
  );
}

function GeneralSettings({ setUp }: { setUp: () => void }) {
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [item, setItem] = useState<Awaited<ReturnType<typeof loginItem>> | null>(null);
  const { confirm } = useChanges();
  useEffect(() => {
    settingsGet().then(setSettings);
    loginItem().then(setItem);
    let stop: (() => void) | undefined;
    onEvent((note) => note.method === "state.changed" && loginItem().then(setItem)).then((u) => (stop = u));
    return () => stop?.();
  }, []);
  const itemWords = {
    app: "Starts Kiln's app in the tray, and the app starts Kiln's daemon.",
    daemon: "Now only Kiln's daemon starts at sign-in. Turning this on starts the app instead, which starts the daemon.",
    other: "Kiln's login item starts something else. Turning this on replaces it, and History can put it back.",
    none: "Starts Kiln's app in the tray, and the app starts Kiln's daemon.",
  };
  return (
    <>
      <Section title="Starting and closing">
        <SettingRow
          title="Start in the tray"
          control={
            settings && (
              <Switch
                hideLabel
                label="Start in the tray"
                checked={settings.start_in === "tray"}
                onChange={(on) => {
                  const value: AppSettings["start_in"] = on ? "tray" : "window";
                  setSettings({ ...settings, start_in: value });
                  setStartIn(value);
                }}
              />
            )
          }
        >
          When you open Kiln, it starts in the background, in the tray, without its window. Starting at sign-in always does. Closing the window leaves Kiln in the tray; Quit
          is in the tray's menu.
        </SettingRow>
        <SettingRow
          title="Start Kiln when I sign in"
          control={
            item && (
              <Switch
                hideLabel
                label="Start Kiln when I sign in"
                checked={item === "app"}
                onChange={(on) =>
                  confirm(
                    on ? "Start Kiln when you sign in?" : "Stop starting Kiln at sign-in?",
                    ["app", on ? "enable" : "disable"],
                    on ? "Kiln now starts in the tray when you sign in." : "Nothing of Kiln's starts at sign-in now.",
                  )
                }
              />
            )
          }
        >
          {item ? itemWords[item] : ""}
        </SettingRow>
      </Section>
      <Section title="On your desktop">
        <SettingRow
          title="Windows notifications"
          control={
            settings && (
              <Switch
                hideLabel
                label="Windows notifications"
                checked={!settings.toasts_off}
                onChange={(on) => {
                  setToasts(on);
                  setSettings({ ...settings, toasts_off: !on });
                }}
              />
            )
          }
        >
          Mail Mailpit caught, a dev process that failed and a long job done, shown by Windows (for an installed Kiln). The Notifications page keeps them either way.
        </SettingRow>
        <EditorSetting />
      </Section>
      <Section title="Set-up">
        <SettingRow title="Set up Kiln" control={<Button size="sm" onClick={setUp}>Open…</Button>}>
          The first-run steps: the web server and PHP, HTTPS and names, your projects, the terminal and starting at sign-in. Steps already done say so.
        </SettingRow>
      </Section>
    </>
  );
}

/** A port the user typed: a number from 1 to 65535, or nothing. */
export function portError(text: string): string | undefined {
  if (!/^[0-9]+$/.test(text)) return "A number, such as 8080";
  const n = Number(text);
  return n >= 1 && n <= 65535 ? undefined : "From 1 to 65535";
}

const MAX_WORKERS = 32;

// Kiln's own settings, from `kiln settings`; each change is a job like any other.
function KilnSection() {
  const settings = useRead<KilnSettings>("settings.get");
  const setup = useRead<SetupStatus>("setup.status");
  const { run } = useChanges();
  const [editing, setEditing] = useState(false);
  const s = settings.data;
  const portsWords = s
    ? `HTTP on ${s.http.port}, HTTPS on ${s.https.port}. ${s.http.auto && s.https.auto ? "Kiln picks them: 80 and 443 when they're free, 8080 and 8443 when another program (such as Herd) has them, and back to 80 and 443 once they're free again." : "You chose them; Kiln keeps them."}`
    : "";
  return (
    <>
    <Section title="Web server">
      <ReadState as="li" read={settings} what="Kiln's settings" />
      <SettingRow title="Web server ports" control={s && <Button size="sm" onClick={() => setEditing(true)}>Change…</Button>}>
        {portsWords}
      </SettingRow>
      <SettingRow
        title="PHP workers"
        control={
          s && (
            <Select
              hideLabel
              label="PHP workers"
              value={String(s.php_workers)}
              onChange={(e) => run(["php", "workers", e.target.value], `Each PHP version runs ${e.target.value} workers now.`)}
              options={[1, 2, 4, 6, 8, 12, 16, 24, MAX_WORKERS].concat(s.php_workers).filter((n, i, all) => all.indexOf(n) === i).sort((a, b) => a - b).map((n) => ({ value: String(n), label: String(n) }))}
            />
          )
        }
      >
        How many requests each PHP version handles at once. More helps a site that calls itself (an API on the same PC); each uses memory.
      </SettingRow>
      <SettingRow title="Development TLD" control={s && <code className="font-mono text-[13px]">.{s.tld}</code>}>
        Sites are named after their folder with this ending.
      </SettingRow>
    </Section>
      {s && editing && (
        <PortsDialog
          settings={s}
          running={setup.data?.web.running ?? false}
          onClose={() => setEditing(false)}
          apply={async (args) => {
            setEditing(false);
            if (setup.data?.web.running && !(await run(["web", "stop"], "The web server stopped to change its ports."))) return;
            if (await run(["web", "start", ...args], "The web server is running on its new ports.")) return;
            // Refused (a port is taken): nothing was saved, so it starts again where it was.
            if (setup.data?.web.running) await run(["web", "start"], "Those ports couldn't be used: the web server is running on its earlier ones.");
          }}
        />
      )}
    </>
  );
}

function PortsDialog({ settings, running, onClose, apply }: { settings: KilnSettings; running: boolean; onClose: () => void; apply: (args: string[]) => void }) {
  const [auto, setAuto] = useState(settings.http.auto && settings.https.auto);
  const [http, setHttp] = useState(String(settings.http.port));
  const [https, setHttps] = useState(String(settings.https.port));
  const errors = auto ? {} : { http: portError(http), https: portError(https) ?? (http === https ? "Not the same as HTTP" : undefined) };
  const ok = !errors.http && !errors.https;
  return (
    <Dialog
      open
      onClose={onClose}
      title="Web server ports"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="ink" disabled={!ok} onClick={() => apply(auto ? ["--auto-ports"] : ["--http-port", http, "--https-port", https])}>
            {running ? "Restart on these ports" : "Start on these ports"}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Switch checked={auto} onChange={setAuto} label="Let Kiln pick" description="80 and 443 when they're free; 8080 and 8443 when not" />
        {!auto && (
          <div className="flex gap-4">
            <TextField label="HTTP" mono inputMode="numeric" value={http} onChange={(e) => setHttp(e.target.value.trim())} error={errors.http} />
            <TextField label="HTTPS" mono inputMode="numeric" value={https} onChange={(e) => setHttps(e.target.value.trim())} error={errors.https} />
          </div>
        )}
        <p className="m-0 text-[13px] text-text-2">
          {running ? "The web server stops and starts again on these ports: a second or two in which sites don't answer." : "The web server starts on these ports."} Sites' addresses
          carry the port when it isn't 80 or 443.
        </p>
      </div>
    </Dialog>
  );
}

/** Bytes in words: 85.9 MB, 1.2 GB. */
export function size(bytes: number): string {
  if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(1)} GB`;
  if (bytes >= 1024 ** 2) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
  return `${Math.round(bytes / 1024)} KB`;
}

// What Kiln uses on this PC (ADR 0063): its processes' memory and CPU, its folders on disk,
// and the one part that is safe to clear.
function FootprintSection() {
  const footprint = useRead<Footprint>("footprint.get");
  const { ask } = useChanges();
  const f = footprint.data;
  return (
    <>
      <Section title="Memory and CPU" meta={f ? `${size(f.private_bytes ?? f.memory_bytes)} together` : undefined} action={<Button variant="quiet" size="sm" disabled={footprint.loading} onClick={footprint.reload}>{footprint.loading ? "Measuring…" : "Measure again"}</Button>}>
        <ReadState as="li" read={footprint} what="how much Kiln uses" />
        {f && f.processes.length === 0 && <li className="border-b border-line px-1 py-4 text-[13px] text-text-2">No Kiln process is running.</li>}
        {f?.processes.map((p) => (
          <Row key={p.label} columns="minmax(200px,1fr) 110px 90px">
            <span className="text-[13px]">
              {p.label}
              {p.count > 1 && <span className="figures ml-1.5 text-text-3">×{p.count}</span>}
            </span>
            <span className="figures text-right text-[12.5px]" title={p.private_bytes === null ? undefined : `${size(p.memory_bytes)} with what is shared`}>{size(p.private_bytes ?? p.memory_bytes)}</span>
            <span className="figures text-right text-[12.5px] text-text-2">{p.cpu_percent.toFixed(1)}% CPU</span>
          </Row>
        ))}
      </Section>
      <Section
        title="On disk"
        meta={f ? `${size(f.disk_bytes)} together` : undefined}
        action={
          f && f.cache_bytes > 0 ? (
            <Button
              variant="quiet"
              size="sm"
              onClick={() =>
                ask(
                  "Clear the download cache?",
                  `It holds verified copies of what Kiln has already installed (${size(f.cache_bytes)}). Nothing installed changes; Kiln downloads again what it needs later.`,
                  "Clear it",
                  ["cache", "clear"],
                  "The download cache is cleared.",
                )
              }
            >
              Clear the download cache
            </Button>
          ) : undefined
        }
      >
        {f?.folders.map((d) => (
          <Row key={d.label} columns="minmax(200px,1fr) 110px">
            <span className="min-w-0">
              <span className="block text-[13px]">{d.label}</span>
              <span className="block truncate font-mono text-[11.5px] text-text-3" title={d.path}>
                {d.path}
              </span>
            </span>
            <span className="figures text-right text-[12.5px]">{size(d.bytes)}</span>
          </Row>
        ))}
      </Section>
    </>
  );
}

/** Where new services keep their data (ADR 0092 §5); existing ones stay where they are. */
function ServicesSection() {
  const settings = useRead<KilnSettings>("settings.get");
  const { run } = useChanges();
  const s = settings.data;
  if (!s) return <ReadState read={settings} what="Kiln's settings" />;
  if (!s.services_data_default) return null;
  const chosen = s.services_data_folder ?? null;
  const choose = async () => {
    const folder = await pickFolder("Where new services keep their data");
    if (folder) await run(["service", "data-folder", folder], `New services keep their data in ${folder}.`);
  };
  return (
    <Section title="Services">
      <SettingRow
        title="Data folder"
        control={
          <span className="flex items-center gap-2">
            {chosen && (
              <Button variant="quiet" size="sm" onClick={() => run(["service", "data-folder", "--default"], "New services keep their data in Kiln's folder.")}>
                Use Kiln's folder
              </Button>
            )}
            <Button size="sm" onClick={() => void choose()}>
              Choose…
            </Button>
          </span>
        }
      >
        <span className="block break-all font-mono text-[12px] text-text">{chosen ?? s.services_data_default}</span>
        Where a new service, such as a database, keeps its data and log. Services you already have stay where they are.
      </SettingRow>
    </Section>
  );
}

/** Snapshots Kiln takes itself (ADR 0086): before risky steps, daily, how many kept. */
function SnapshotsSection() {
  const settings = useRead<SnapshotSettings>("snapshots.settings");
  const { run } = useChanges();
  const s = settings.data;
  if (!s) return <ReadState read={settings} what="how Kiln takes snapshots" />;
  return (
    <Section title="Snapshots">
      <SettingRow
        title="Before risky steps"
        control={<Switch hideLabel label="Before risky steps" checked={s.auto} onChange={(on) => run(["db", "snapshot-settings", "--auto", on ? "on" : "off"], on ? "Kiln snapshots first again." : "Kiln won't snapshot before risky steps.")} />}
      >
        A snapshot of the site's database before a branch switch, migrations from the Commands tab, a drop and a rollback, when the database is on one of Kiln's services.
      </SettingRow>
      <SettingRow
        title="Every day"
        control={<Switch hideLabel label="Every day" checked={s.daily} onChange={(on) => run(["db", "snapshot-settings", "--daily", on ? "on" : "off"], on ? "A snapshot of each site's database every day." : "No daily snapshots.")} />}
      >
        Each database a site uses, once a day, while Kiln's daemon runs.
      </SettingRow>
      <SettingRow
        title="How many to keep"
        control={
          <Select
            hideLabel
            label="Kept per database"
            value={String(s.keep)}
            onChange={(e) => run(["db", "snapshot-settings", "--keep", e.target.value], `Kiln keeps ${e.target.value} of its own snapshots per database.`)}
            options={[3, 5, 10, 20, 50].map((n) => ({ value: String(n), label: `${n} per database` }))}
          />
        }
      >
        Only Kiln's own snapshots are deleted past this; yours, and ones you keep, stay.
      </SettingRow>
    </Section>
  );
}

/** The editor sites and log lines open in (ADR 0085 §4). */
function EditorSetting() {
  const editor = useRead<EditorInfo>("editor.get");
  const { run } = useChanges();
  const e = editor.data;
  const using = e?.found.find((f) => f.id === e.using);
  return (
      <SettingRow
        title={using ? `Sites open in ${using.name}` : "No editor found"}
        control={
          e && (
            <Select
              hideLabel
              label="Editor"
              value={e.chosen ?? "auto"}
              onChange={(ev) => run(["editor", "use", ev.target.value], ev.target.value === "auto" ? "Kiln picks the editor it finds first." : "Sites open in it now.")}
              options={[
                { value: "auto", label: `The first found${e.found[0] ? ` (${e.found[0].name})` : ""}` },
                ...e.known.map((k) => ({ value: k.id, label: e.found.some((f) => f.id === k.id) ? k.name : `${k.name} (not found)` })),
              ]}
            />
          )
        }
      >
        {e && e.found.length === 0
          ? "Kiln looks for VS Code, Cursor, PhpStorm, Zed and Sublime Text in their usual places."
          : "The site page's Open button and file links in a site's logs open here."}
      </SettingRow>
  );
}

// AI assistants (ADR 0066): the command an assistant runs, and whether it may change anything.
/** Site names (ADR 0078): the hosts file, or Kiln answering every name under its TLD. */
function NamesSection() {
  const settings = useRead<KilnSettings>("settings.get");
  const { confirm } = useChanges();
  const on = settings.data?.wildcard_dns ?? false;
  if (!settings.data) return null;
  return (
    <Section title="Site names">
      <SettingRow
        title={on ? "Kiln answers every .test name" : "Names come from the hosts file"}
        control={
          settings.data && (
            <Button
              onClick={() =>
                on
                  ? confirm("Use the hosts file again?", ["dns", "off"], "Names come from the hosts file again.")
                  : confirm("Answer every .test name?", ["dns", "on"], "Every .test name reaches this PC now: new sites need no hosts-file change.")
              }
            >
              {on ? "Use the hosts file again…" : "Answer every name…"}
            </Button>
          )
        }
      >
        {on
          ? "One rule in Windows' name resolution policy sends .test names to Kiln on this PC; new sites work at once, with no administrator prompt. Kiln's daemon has to be running for names to resolve."
          : "Each site's name is written to the hosts file, which needs Windows' administrator prompt each time. Kiln can instead answer every .test name itself: one rule in Windows' name resolution policy, added once with your approval, and undone from History."}
      </SettingRow>
    </Section>
  );
}

/** How far assistants may go, as `kiln mcp access` takes it (ADR 0100). */
const assistantAccess = [
  { value: "read", label: "Only read", what: "Sites, services, logs, databases' names and sizes, history. Nothing changes.", done: "Assistants can only read now." },
  {
    value: "isolate",
    label: "Work on their own copies",
    what: "Make worktrees and databases of their own, run tests on a database no site uses, and change or remove what they made. Your checkout, sites and databases stay as they are.",
    done: "Assistants can make worktrees and databases of their own.",
  },
  {
    value: "change",
    label: "Change what is yours",
    what: "All of that on your own sites and databases too: roll a database back, share one with a worktree, start and stop services, undo changes.",
    done: "Assistants can change your sites, databases and services.",
  },
];

function AssistantsSection() {
  const settings = useRead<KilnSettings>("settings.get");
  const { run } = useChanges();
  const s = settings.data;
  return (
    <Section title="AI assistants">
      <ReadState as="li" read={settings} what="Kiln's settings" />
      <SettingRow title="Kiln's MCP server" control={<code className="rounded-md bg-hover px-2 py-1 font-mono text-[12.5px]">kiln mcp</code>}>
        Add an MCP server that runs <code className="font-mono text-xs text-text">kiln mcp</code> in your assistant's settings (Claude Code, Cursor, VS Code). It reads your
        sites, services, logs, request timing, history and the doctor's checks. Kiln adds itself to no assistant.
      </SettingRow>
      <SettingRow
        title="What assistants may do"
        control={
          s && (
            <Select
              hideLabel
              label="What assistants may do"
              value={s.mcp_access ?? "read"}
              onChange={(e) => {
                const chosen = assistantAccess.find((a) => a.value === e.target.value)!;
                run(["mcp", "access", chosen.value], chosen.done);
              }}
              options={assistantAccess.map(({ value, label }) => ({ value, label }))}
            />
          )
        }
      >
        {assistantAccess.find((a) => a.value === (s?.mcp_access ?? "read"))?.what} Every change is recorded: Logs → What AI assistants changed. Restart the assistant's connection
        to Kiln after switching.
      </SettingRow>
      {s?.mcp_allow_changes && s.mcp_access !== "change" && (
        <SettingRow
          title="Services and undo"
          control={
            <Button size="sm" onClick={() => run(["mcp", "access", s.mcp_access ?? "read"], "Assistants can't start or stop services any more.")}>
              Take it back
            </Button>
          }
        >
          You also let assistants start, stop and restart services and undo changes from History.
        </SettingRow>
      )}
    </Section>
  );
}
