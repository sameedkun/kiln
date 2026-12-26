import { Add16Regular, Delete16Regular, Folder16Regular, MoreHorizontal16Regular, Open16Regular, Play16Filled } from "@fluentui/react-icons";
import { useState, type ReactNode } from "react";
import { appearance, setAppearance } from "../appearance";
import { BarChart } from "../components/BarChart";
import { Button } from "../components/Button";
import { Checkbox } from "../components/Checkbox";
import { Chips } from "../components/Chips";
import { Dialog } from "../components/Dialog";
import { Menu } from "../components/Menu";
import { Meter } from "../components/Meter";
import { Notice } from "../components/Notice";
import { Detail, Row, RowName, Section } from "../components/Rows";
import { Select } from "../components/Select";
import { Status } from "../components/Status";
import { Switch } from "../components/Switch";
import { Tabs } from "../components/Tabs";
import { Tag } from "../components/Tag";
import { TextField } from "../components/TextField";
import { useToast } from "../components/Toast";
import { TrayPopup } from "../components/TrayPopup";

// The design gallery (P4-02): the app's own components and its tray popup with sample data, each
// state beside the others, for review and for the screenshot and accessibility checks
// (e2e/gallery.spec.ts). Not part of the app, whose pages the dev harness shows (dev.html).

function Tray() {
  return (
    <div className="relative h-[600px] w-[520px] shrink-0 overflow-hidden rounded-lg bg-[linear-gradient(160deg,#5d6b7a,#3b4552_60%,#2c333d)]">
      <div className="absolute bottom-[58px] right-3">
        <TrayPopup
          summary="3 of 4 services running"
          attention={{ text: "Redis stopped at 14:02", actionLabel: "Start", onAction: () => {} }}
          sites={[
            { name: "shop.test", secure: true, detail: "PHP 8.4" },
            { name: "blog.test", secure: true, detail: "PHP 8.3" },
            { name: "api.test", secure: false, detail: "proxy" },
            { name: "mailpit.test", secure: true, detail: "3 new" },
          ]}
          services={[
            { id: "mysql", name: "MySQL", state: "running", port: 3306 },
            { id: "redis", name: "Redis", state: "attention" },
            { id: "postgres", name: "PostgreSQL", state: "running", port: 5432 },
            { id: "mailpit", name: "Mailpit", state: "running", port: 1025 },
          ]}
          onOpenSite={() => {}}
          onToggleService={() => {}}
          onOpenKiln={() => {}}
          onStopAll={() => {}}
          onQuit={() => {}}
        />
      </div>
      <div className="absolute inset-x-0 bottom-0 flex h-12 items-center justify-end gap-1 border-t border-black/10 bg-[rgba(32,32,32,.86)] pr-3 text-xs text-white">
        <span className="relative grid h-10 w-8 place-items-center rounded-md bg-white/10" aria-hidden="true">
          <svg width="18" height="18" viewBox="0 0 24 24">
            <path d="M4 21V11.5a8 8 0 0 1 16 0V21" fill="none" stroke="currentColor" strokeWidth="1.7" />
          </svg>
          <span className="absolute bottom-2.5 right-1 size-[7px] rounded-full bg-[#facc15]" />
        </span>
        <span className="figures px-2 text-right leading-4">
          14:12
          <br />
          12/11/2026
        </span>
      </div>
    </div>
  );
}

function Sheet() {
  const [startInTray, setStartInTray] = useState(true);
  const [atLogin, setAtLogin] = useState(false);
  const [dialog, setDialog] = useState(false);
  const [composer, setComposer] = useState(true);
  const [source, setSource] = useState<"all" | "sites" | "services">("all");
  const [tab, setTab] = useState("overview");
  const toast = useToast();
  return (
    <div className="backdrop w-[1120px] rounded-lg p-7 shadow-[0_30px_80px_rgba(0,0,0,.35)]">
      <div className="grid grid-cols-2 gap-x-12 gap-y-8">
        <Group title="Buttons">
          <div className="flex flex-wrap items-center gap-2">
            <Button variant="ink" icon={<Play16Filled />}>
              Start Redis
            </Button>
            <Button icon={<Add16Regular />}>New project</Button>
            <Button variant="quiet">View log</Button>
            <Button variant="quiet" aria-label="Open shop.test" icon={<Open16Regular />} />
            <Button disabled>Disabled</Button>
            <Button size="sm">Small</Button>
          </div>
        </Group>
        <Group title="Statuses: always a dot and a word">
          <div className="flex flex-wrap gap-5">
            <Status state="running" />
            <Status state="attention" label="Stopped after a crash" />
            <Status state="failed" label="Failed to start" />
            <Status state="stopped" />
            <Status state="busy" label="Starting…" />
          </div>
        </Group>
        <Group title="Switches">
          <div className="flex flex-col gap-4">
            <Switch checked={startInTray} onChange={setStartInTray} label="When Kiln starts, stay in the tray" description="Open the window from the tray icon." />
            <Switch checked={atLogin} onChange={setAtLogin} label="Start Kiln when I sign in" />
          </div>
        </Group>
        <Group title="Text fields">
          <div className="grid grid-cols-2 gap-4">
            <TextField label="Site name" defaultValue="shop" hint="Opens as https://shop.test" />
            <TextField label="Port" defaultValue="3306" mono error="Port 3306 is used by Laravel Herd's MySQL." />
          </div>
        </Group>
        <Group title="Tags">
          <div className="flex gap-2">
            <Tag>proxy</Tag>
            <Tag>PHP 8.4</Tag>
            <Tag>from herd.yml</Tag>
          </div>
        </Group>
        <Group title="Choices">
          <div className="flex flex-col items-start gap-4">
            <Chips
              label="Which logs"
              value={source}
              onChange={setSource}
              options={[
                { id: "all", label: "All", count: 7 },
                { id: "sites", label: "Sites", count: 4 },
                { id: "services", label: "Services", count: 3 },
              ]}
            />
            <Select label="PHP version" className="w-[160px]" options={["8.5", "8.4", "8.3"].map((v) => ({ value: v, label: `PHP ${v}` }))} />
            <Checkbox checked={composer} onChange={setComposer}>
              Include Composer
            </Checkbox>
          </div>
        </Group>
        <Group title="Progress and figures">
          <div className="flex flex-col gap-5">
            <Meter label="Downloading mysql-9.7.4.zip" value={34} max={120} display="34 of 120 MB" />
            <BarChart
              label="Requests in each hour, failed ones in red"
              bars={[4, 9, 12, 7, 0, 3, 16, 11].map((value, i) => ({ label: String(8 + i), value, bad: i === 6 ? 5 : 0, title: `${8 + i}:00: ${value} requests${i === 6 ? ", 5 failed" : ""}` }))}
            />
          </div>
        </Group>
        <Group title="Notices">
          <Notice tone="attention" title="Redis stopped at 14:02" actions={<Button size="sm">Start Redis</Button>}>
            shop.test keeps its cache there.
          </Notice>
          <Notice tone="failed" title="The web server didn't start">
            Port 443 is used by another program.
          </Notice>
        </Group>
        <Group title="Tabs">
          <Tabs
            current={tab}
            onSelect={setTab}
            tabs={[
              { id: "overview", label: "Overview" },
              { id: "databases", label: "Databases", detail: "3" },
              { id: "logs", label: "Logs" },
            ]}
          >
            <p className="m-0 text-[13px] text-text-2">The arrow keys move between them.</p>
          </Tabs>
        </Group>
        <Group title="A list">
          <Section title="Databases" meta="1 of 2 running">
            {(
              [
                ["mysql-9.7", "9.7.4", ":3306", "running"],
                ["postgres-18", "18.1", ":5432", "stopped"],
              ] as const
            ).map(([name, version, port, state]) => (
              <Row key={name} columns="1fr 70px 100px 40px" actions={<Button variant="quiet" aria-label={`Open ${name}`} icon={<Open16Regular />} />}>
                <RowName sub={version}>{name}</RowName>
                <Detail mono>{port}</Detail>
                <Status state={state} />
              </Row>
            ))}
          </Section>
        </Group>
        <Group title="Menu, dialog and toast">
          <div className="flex flex-wrap gap-2">
            <Menu
              label="More for shop.test"
              trigger={(props) => <Button variant="quiet" aria-label="More for shop.test" icon={<MoreHorizontal16Regular />} {...props} />}
              items={[
                { label: "Open in the browser", icon: <Open16Regular />, onSelect: () => {} },
                { label: "Open the folder", icon: <Folder16Regular />, onSelect: () => {} },
                { label: "Unlink…", icon: <Delete16Regular />, danger: true, groupStart: true, onSelect: () => {} },
              ]}
            />
            <Button onClick={() => setDialog(true)}>Unlink shop.test…</Button>
            <Button onClick={() => toast({ message: "shop.test uses redis-8.10 now.", action: { label: "Undo", onClick: () => {} } })}>
              Show a toast
            </Button>
          </div>
        </Group>
      </div>
      <Dialog
        open={dialog}
        onClose={() => setDialog(false)}
        title="Unlink shop.test?"
        footer={
          <>
            <Button onClick={() => setDialog(false)}>Cancel</Button>
            <Button variant="ink" onClick={() => setDialog(false)}>
              Unlink
            </Button>
          </>
        }
      >
        Kiln stops serving <b className="text-text">https://shop.test</b>. The folder D:\Code\shop and its database stay as they are.
        {/* A job's progress while a dialog is open: above its backdrop (P4D-03). */}
        <div className="mt-3">
          <Button size="sm" onClick={() => toast({ message: "Unpacking MySQL 9.7.4…", sticky: true })}>
            Show a working notice
          </Button>
        </div>
      </Dialog>
    </div>
  );
}

function Group({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section aria-label={title}>
      <h3 className="m-0 mb-3 text-xs font-medium tracking-[.02em] text-text-3">{title}</h3>
      {children}
    </section>
  );
}

function ReviewBar() {
  const [now, setNow] = useState(appearance());
  const set = (next: Parameters<typeof setAppearance>[0]) => {
    setAppearance(next);
    setNow(appearance());
  };
  const seg = (on: boolean) => `rounded-md px-2.5 py-0.5 text-xs ${on ? "bg-white text-[#111]" : "bg-white/10 text-white"}`;
  return (
    <div role="group" aria-label="Gallery controls (not part of the design)" className="sticky top-0 z-40 flex items-center gap-1.5 bg-black/55 px-4 py-2 text-xs text-white backdrop-blur">
      <b className="mr-2">Kiln design gallery</b>
      {(["system", "light", "dark"] as const).map((t) => (
        <button key={t} type="button" aria-pressed={now.theme === t} className={seg(now.theme === t)} onClick={() => set({ theme: t })}>
          {t[0].toUpperCase() + t.slice(1)}
        </button>
      ))}
      <span className="w-3" />
      <button type="button" aria-pressed={now.solid === true} className={seg(now.solid === true)} onClick={() => set({ solid: now.solid === true ? "system" : true })}>
        Transparency off
      </button>
    </div>
  );
}

export function Gallery() {
  return (
    <div className="min-h-full bg-[linear-gradient(160deg,#5d6b7a,#3b4552_60%,#2c333d)] text-text">
      <ReviewBar />
      <div className="flex flex-col gap-10 overflow-x-auto p-8">

        <Shown title="Tray popup (right-click on the tray icon)">
          <Tray />
        </Shown>
        <Shown title="Components">
          <Sheet />
        </Shown>
      </div>
    </div>
  );
}

function Shown({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section aria-label={title} data-shown={title}>
      <h2 className="m-0 mb-3 text-sm font-medium text-white/80">{title}</h2>
      {children}
    </section>
  );
}
