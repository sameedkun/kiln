import {
  Alert20Regular,
  Code20Regular,
  Cube20Regular,
  Database20Regular,
  Globe20Regular,
  History20Regular,
  Stethoscope20Regular,
  Home20Regular,
  Settings20Regular,
  TextBulletListLtr20Regular,
} from "@fluentui/react-icons";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";
import { Button } from "../components/Button";
import { Dialog } from "../components/Dialog";
import { Sidebar, type NavItem } from "../components/Sidebar";
import { Dot } from "../components/Status";
import { TitleBar } from "../components/TitleBar";
import { closeNoticeRead, isDevProcess, setTray, windowAction, type DaemonState, type ServicesList, type SitesList, call, settingsGet, type SetupStatus } from "./api";
import { GoTo, useEntries } from "./GoTo";
import { Home } from "./Home";
import { Onboarding } from "./Onboarding";
import { DaemonContext, useDaemon, useRead } from "./hooks";
import { KilnUpdateProvider, useKilnUpdate } from "./KilnUpdate";
import { DoctorPage, HistoryPage } from "./HistoryDoctor";
import { LogsPage } from "./LogsPage";
import { MigratePage } from "./Migrate";
import { MigrateSitesPage } from "./MigrateSites";
import { Settings, settingsTabs } from "./Pages";
import { NodePage, PhpPage } from "./RuntimePages";
import { ServicePage } from "./ServicePage";
import { SitePage } from "./SitePage";
import { ServicesPage } from "./ServicesPage";
import { mainSites, SitesPage } from "./SitesPage";
import { NotificationsPage, useUnread } from "./Notifications";

function Screen({ page, go, setUp }: { page: string; go: (page: string) => void; setUp: () => void }) {
  if (page.startsWith("site:")) return <SitePage host={page.slice(5)} go={go} />;
  if (page.startsWith("service:")) return <ServicePage name={page.slice(8)} go={go} />;
  // A log chosen elsewhere, such as a site's queue worker: logs:<source>.
  if (page.startsWith("logs:")) return <LogsPage first={page.slice(5)} />;
  // Databases of one of Kiln's own servers, into another: migrate:from:<service>.
  if (page.startsWith("migrate:from:")) return <MigratePage first={page.slice(13)} go={go} />;
  // A tab of Settings: settings:<tab>.
  if (page.startsWith("settings:")) return <Settings tab={page.slice(9)} setUp={setUp} go={go} />;
  switch (page) {
    case "home":
      return <Home go={go} setUp={setUp} />;
    case "sites":
      return <SitesPage go={go} />;
    case "services":
      return <ServicesPage go={go} />;
    case "migrate":
      return <MigratePage go={go} />;
    case "migrate:sites":
      return <MigrateSitesPage go={go} />;
    case "php":
      return <PhpPage />;
    case "node":
      return <NodePage />;
    case "logs":
      return <LogsPage />;
    case "history":
      return <HistoryPage />;
    case "doctor":
      return <DoctorPage />;
    case "notifications":
      return <NotificationsPage />;
    case "settings":
      return <Settings setUp={setUp} go={go} />;
    default:
      return null;
  }
}

/** The tray icon's look, from what the app knows (ADR 0051 §6). */
export function trayState(daemon: DaemonState, services?: ServicesList): { state: "running" | "attention" | "stopped"; tooltip: string } {
  if (daemon !== "running") {
    return { state: "stopped", tooltip: daemon === "too-old" ? "Kiln: update Kiln to use this app" : "Kiln: not running" };
  }
  const down = services?.instances.filter((i) => i.enabled && !i.running) ?? [];
  if (down.length > 0) {
    return { state: "attention", tooltip: `Kiln: ${down.map((d) => d.name).join(", ")} not running` };
  }
  const running = services?.instances.filter((i) => i.running && !isDevProcess(i)).length ?? 0;
  return { state: "running", tooltip: running ? `Kiln: ${running} service${running === 1 ? "" : "s"} running` : "Kiln" };
}

/** The sidebar's pages in order, for Ctrl+1 to Ctrl+9. */
export const pageIds = ["home", "sites", "services", "php", "node", "logs", "history", "doctor", "notifications"];

const daemonWords: Record<Exclude<DaemonState, "running">, string> = {
  starting: "Starting Kiln's daemon…",
  "too-old": "This Kiln is older than the app: its API is version 1. Update Kiln, then reopen the app.",
  unreachable: "Kiln's daemon isn't answering. In a terminal, `kiln daemon start` starts it; the app keeps trying.",
};

export function MainApp() {
  return (
    <KilnUpdateProvider>
      <Main />
    </KilnUpdateProvider>
  );
}

function Main() {
  // `?page=` opens on a page: the dev harness uses it (dev.html); the app has no query.
  const [page, setPage] = useState(() => new URLSearchParams(location.search).get("page") ?? "home");
  const [firstClose, setFirstClose] = useState(false);
  const [goingTo, setGoingTo] = useState(false);
  const [onboarding, setOnboarding] = useState(false);
  const [askedSetUp, setAskedSetUp] = useState(false);
  const daemon = useDaemon();
  const { kiln: update } = useKilnUpdate();
  const sites = useRead<SitesList>("sites.list");
  const services = useRead<ServicesList>("services.list");

  useEffect(() => {
    const { state, tooltip } = trayState(daemon, services.data);
    setTray(state, tooltip);
  }, [daemon, services.data]);

  // First run (ADR 0057 §3): once the daemon answers, onboarding opens if Kiln isn't set up
  // and the user hasn't said "Not now".
  useEffect(() => {
    if (daemon !== "running" || askedSetUp) return;
    setAskedSetUp(true);
    // Right after kilnd starts, a first read can fail (the state database being set up by
    // several `kiln` processes at once, a cold start): ask again a few times before giving
    // up, or a first run could miss its onboarding.
    // (The main window lives as long as the app, so nothing cancels this.)
    const ask = (left: number) =>
      Promise.all([call<SetupStatus>("setup.status"), settingsGet()])
        .then(([status, settings]) => !status.ready && !settings.onboarding_dismissed && setOnboarding(true))
        .catch(() => {
          if (left > 0) setTimeout(() => ask(left - 1), 2000);
        });
    ask(5);
  }, [daemon, askedSetUp]);

  useEffect(() => {
    let stop: (() => void) | undefined;
    listen("kiln-first-close", () => setFirstClose(true)).then((u) => (stop = u));
    return () => stop?.();
  }, []);

  // Ctrl+K anywhere, Ctrl+1 to Ctrl+9 for the sidebar's pages and Ctrl+, for Settings, but not
  // over a dialog that is asking something.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey) return;
      const to = e.key === "," ? "settings" : pageIds[Number(e.key) - 1];
      if (e.key.toLowerCase() !== "k" && !to) return;
      e.preventDefault();
      if (document.querySelector('dialog[open], [aria-modal="true"]')) return;
      if (to) setPage(to);
      else setGoingTo(true);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // A new page starts at its heading, for the keyboard and for screen readers: without this,
  // focus stayed on a button that was gone. Not when the app opens, and not for a tab.
  const screen = page.startsWith("settings:") ? "settings" : page;
  const shown = useRef(screen);
  useEffect(() => {
    if (shown.current === screen) return;
    shown.current = screen;
    document.querySelector<HTMLElement>("main h1")?.focus({ preventScroll: true });
  }, [screen]);

  // The Services entry flags services; a site's processes show on its page (ADR 0092 §4).
  const down = services.data?.instances.some((i) => i.enabled && !i.running && !isDevProcess(i)) ?? false;
  const unreadCount = useUnread(page === "notifications");
  const pages: NavItem[] = (
    [
    { id: "home", label: "Home", icon: <Home20Regular /> },
    { id: "sites", label: "Sites", icon: <Globe20Regular />, detail: sites.data ? String(mainSites(sites.data.sites).length + sites.data.proxies.length) : undefined },
    { id: "services", label: "Services", icon: <Database20Regular />, attention: down },
    { id: "php", label: "PHP", icon: <Code20Regular /> },
    { id: "node", label: "Node", icon: <Cube20Regular /> },
    { id: "logs", label: "Logs", icon: <TextBulletListLtr20Regular />, groupStart: true },
    { id: "history", label: "History", icon: <History20Regular /> },
    { id: "doctor", label: "Doctor", icon: <Stethoscope20Regular /> },
    { id: "notifications", label: "Notifications", icon: <Alert20Regular />, detail: unreadCount ? String(unreadCount) : undefined },
    ] as NavItem[]
  ).map((p) => ({ ...p, keys: `Ctrl+${pageIds.indexOf(p.id) + 1}` }));

  const entries = useEntries(sites.data, services.data, [...pages, { id: "settings", label: "Settings", keys: "Ctrl+," }, ...settingsTabs.slice(1).map((t) => ({ id: `settings:${t.id}`, label: `Settings: ${t.label}` }))], setPage);

  return (
    <DaemonContext value={daemon}>
    <div className="backdrop relative grid h-screen w-screen grid-rows-[44px_1fr] overflow-hidden">
      <TitleBar onGoTo={onboarding ? undefined : () => setGoingTo(true)} onMinimise={() => windowAction("minimise")} onMaximise={() => windowAction("maximise")} onClose={() => windowAction("close")} />
      {/* Behind the set-up nothing can be focused or read; the window's own buttons stay. */}
      <div inert={onboarding} className="grid min-h-0 grid-cols-[220px_1fr] gap-2 px-2 pb-2">
        <Sidebar
          items={pages}
          footer={[{ id: "settings", label: "Settings", icon: <Settings20Regular />, detail: update?.update ? "Update" : undefined, keys: "Ctrl+," }]}
          current={page.startsWith("site:") || page === "migrate:sites" ? "sites" : page.startsWith("service:") || page === "migrate" || page.startsWith("migrate:from:") ? "services" : page.startsWith("logs:") ? "logs" : page.startsWith("settings:") ? "settings" : page}
          // Its "Update" leads to where the update is.
          onSelect={(id) => setPage(id === "settings" && update?.update ? "settings:about" : id)}
          status={
            <>
              <Dot state={daemon === "running" ? "running" : daemon === "starting" ? "busy" : "failed"} />
              {daemon === "running" ? "Kiln is running" : daemon === "starting" ? "Starting…" : "Kiln isn't answering"}
            </>
          }
        />
        <div className="grid min-h-0 grid-rows-[auto_1fr]">
          {daemon !== "running" ? (
            <div role="status" className="mx-1 mt-1.5 rounded-xl border border-line bg-warn-soft px-4 py-2.5 text-[13px]">
              {daemonWords[daemon]}
            </div>
          ) : (
            <span />
          )}
          <Screen key={screen} page={page} go={setPage} setUp={() => setOnboarding(true)} />
        </div>
      </div>

      <GoTo open={goingTo} onClose={() => setGoingTo(false)} entries={entries} />

      {onboarding && (
        <Onboarding
          onClose={() => setOnboarding(false)}
          onMigrate={(what) => {
            setOnboarding(false);
            setPage(what === "sites" ? "migrate:sites" : "migrate");
          }}
        />
      )}

      <Dialog
        open={firstClose}
        onClose={() => {
          setFirstClose(false);
          closeNoticeRead();
        }}
        title="Kiln keeps running"
        footer={
          <Button
            variant="ink"
            onClick={() => {
              setFirstClose(false);
              closeNoticeRead();
            }}
          >
            Got it
          </Button>
        }
      >
        Your sites and services keep running, and Kiln stays in the tray at the right of the taskbar. Click its icon to open this window again; right-click it for the
        quick menu. Quit is in that menu.
      </Dialog>
    </div>
    </DaemonContext>
  );
}
