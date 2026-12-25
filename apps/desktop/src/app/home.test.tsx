import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Instance } from "./api";

// Home's sentence, and the smaller pages' lists (ADR 0103).
const answers: Record<string, (args: Record<string, unknown>) => unknown> = {};
const jobs: string[][] = [];
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (command: string, args: Record<string, unknown>) => {
    const key = command === "api" ? (args.method as string) : command;
    const answer = answers[key];
    if (!answer) throw new Error(`no answer for ${key}`);
    return answer(command === "api" ? ((args.params as Record<string, unknown>) ?? {}) : args);
  }),
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const { ToastProvider } = await import("../components/Toast");
const { ChangeProvider } = await import("./Change");
const { Home, wellText } = await import("./Home");
const { operationText } = await import("./HistoryDoctor");
const { PhpPage } = await import("./RuntimePages");
const { ServicesPage } = await import("./ServicesPage");
const { TrayPopup } = await import("../components/TrayPopup");

const instance = (name: string, extra: Partial<Instance> = {}): Instance => ({
  name, kind: "mysql", version: "9.7.4", ports: { mysql: 3306 }, main_port: 3306, used_by: [], web: null, databases: true, enabled: true, running: true, project: null, env: [], ...extra,
});
const site = (host: string) => ({ host, url: `https://${host}`, driver: "laravel", document_root: "", secure: true, source: "link", parked_in: null, php: null, in_hosts: true, project: `D:/Code/${host}`, node: { version: null } });

const shell = (page: ReactNode) =>
  render(
    <ToastProvider>
      <ChangeProvider>{page}</ChangeProvider>
    </ToastProvider>,
  );

beforeEach(() => {
  for (const key of Object.keys(answers)) delete answers[key];
  jobs.length = 0;
  answers["setup.status"] = () => ({ ready: true, web: { installed: true, running: true }, php: { versions: ["8.5.1"], default: "8.5.1" } });
  answers["sites.list"] = () => ({ parked: [], sites: Array.from({ length: 8 }, (_, i) => site(`s${i}.test`)), proxies: [], skipped: [], warnings: [] });
  answers["services.list"] = () => ({ supervisor_running: true, instances: [instance("mysql-9.7")] });
  answers["services.updates"] = () => ({ instances: [] });
  answers["jobs.list"] = () => [];
  answers["history.list"] = () => ({ hidden: 0, operations: [{ id: 3, at_ms: Date.now(), state: "undone", kind: "nrpt_rule", description: "every .test name answered by Kiln (Windows name resolution policy)" }, { id: 2, at_ms: 1, state: "in effect", kind: "other", description: "Something new" }] });
});
afterEach(cleanup);

describe("Home's sentence (ADR 0051 §4)", () => {
  const web = { installed: true, running: true };
  it("says everything runs only when it does", () => {
    const worker = instance("queue-shop", { kind: "queue", project: "D:/Code/shop" });
    expect(wellText(web, [instance("mysql-9.7"), worker])).toEqual({ title: "Everything's running", rest: "The web server, 1 service and 1 dev process." });
    expect(wellText(web, [])).toEqual({ title: "Everything's running", rest: "The web server." });
    expect(wellText({ installed: true, running: false }, [])).toBeNull();
    expect(wellText(web, [instance("redis", { running: false })])).toBeNull();
    // Not known yet is not well.
    expect(wellText(web, undefined)).toBeNull();
    expect(wellText(undefined, [])).toBeNull();
  });

  it("names what is turned off", () => {
    expect(wellText(web, [instance("mysql-9.7"), instance("redis-8", { enabled: false, running: false })])).toEqual({
      title: "Everything that's turned on is running",
      rest: "The web server and 1 service. redis-8 is stopped.",
    });
  });
});

describe("Home", () => {
  it("shows a few sites, leads to a service, and offers Undo only where there is something to undo", async () => {
    const go = vi.fn();
    shell(<Home go={go} setUp={() => {}} />);
    expect(await screen.findByText("Everything's running")).toBeTruthy();
    const sites = screen.getByRole("region", { name: "Sites" });
    expect(within(sites).getAllByRole("listitem")).toHaveLength(6);
    await userEvent.click(within(sites).getByRole("button", { name: "All 8 sites" }));
    await userEvent.click(screen.getByRole("button", { name: /mysql-9\.7/ }));
    expect(go.mock.calls).toEqual([["sites"], ["service:mysql-9.7"]]);
    expect(screen.queryByRole("button", { name: "Undo #3" })).toBeNull();
    expect(screen.getByRole("button", { name: "Undo #2" })).toBeTruthy();
  });

  it("leads to the log of what keeps crashing", async () => {
    answers["services.list"] = () => ({ supervisor_running: true, instances: [instance("mysql-9.7", { running: false, failing: true })] });
    const go = vi.fn();
    shell(<Home go={go} setUp={() => {}} />);
    expect(await screen.findByRole("heading", { name: "mysql-9.7 keeps crashing" })).toBeTruthy();
    expect(screen.queryByText(/Everything/)).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "See its log" }));
    expect(go).toHaveBeenCalledWith("logs:service:mysql-9.7");
  });

  it("opens the set-up while there is no web server or PHP", async () => {
    answers["setup.status"] = () => ({ ready: false, web: { installed: true, running: true }, php: { versions: [], default: null } });
    const setUp = vi.fn();
    shell(<Home go={() => {}} setUp={setUp} />);
    await userEvent.click(await screen.findByRole("button", { name: "Set it up…" }));
    await screen.findByRole("button", { name: /mysql-9\.7/ });
    // One sentence, not two that disagree.
    expect(screen.queryByText("Everything's running")).toBeNull();
    expect(setUp).toHaveBeenCalled();
  });
});

describe("what History says", () => {
  const of = (kind: string, description: string) => operationText({ kind, description });
  // The descriptions are kiln-platform's own (describe.rs and its tests).
  it("tells each kind of change in one voice, with its path apart", () => {
    expect(of("project.env.keys", "D:\\Code\\shop\\.env: DB_HOST, DB_PORT")).toEqual({ text: "Set DB_HOST, DB_PORT in shop's .env", where: "D:\\Code\\shop\\.env" });
    expect(of("project.php.defines", "D:\\Code\\blog\\wp-config.php: DB_HOST")).toEqual({ text: "Set DB_HOST in blog's wp-config.php", where: "D:\\Code\\blog\\wp-config.php" });
    expect(of("dns.hosts.block", "hosts file: blog.test, shop.test").text).toBe("Put blog.test, shop.test in the hosts file");
    expect(of("dns.hosts.block", "hosts file: Kiln's block removed").text).toBe("Took Kiln's names out of the hosts file");
    expect(of("nrpt_rule", "every .test name answered by Kiln (Windows name resolution policy)").text).toBe("Turned on Kiln's own answers for every .test name");
    expect(of("nrpt_rule", ".test names from the hosts file again (Kiln's rule removed)").text).toBe("Went back to the hosts file for .test names");
    expect(of("php.ini.extension", "PHP 8.4.26: xsl turned off").text).toBe("Turned xsl off in PHP 8.4.26");
    expect(of("env.user_path.prepend", "C:\\Kiln\\bin\\shims first on your user PATH")).toEqual({ text: "Put php, composer and node first on your PATH", where: "C:\\Kiln\\bin\\shims" });
    expect(of("env.user_path.prepend", "C:\\Programs\\Kiln first on your user PATH").text).toBe("Put a folder first on your PATH");
    expect(of("daemon.autostart", "Kiln's app (in the tray) starts at login (HKCU\\Run)")).toEqual({ text: "Set Kiln's app (in the tray) to start when you sign in", where: "HKCU\\Run" });
  });

  it("keeps Kiln's words for a kind it doesn't know, or words it can't read", () => {
    expect(of("future.kind", "future.kind")).toEqual({ text: "future.kind" });
    expect(of("project.env.keys", "something else")).toEqual({ text: "something else" });
  });
});

describe("Services", () => {
  it("is one list while it is short, with headings once it is long", async () => {
    shell(<ServicesPage go={() => {}} />);
    const list = await screen.findByRole("list", { name: "Services" });
    expect(within(list).getByText("Database")).toBeTruthy();
    expect(screen.queryByRole("region", { name: "Databases" })).toBeNull();
    cleanup();
    answers["services.list"] = () => ({ supervisor_running: true, instances: [...Array.from({ length: 8 }, (_, i) => instance(`mysql-${i}`)), instance("strange", { kind: "newer-than-the-app" })] });
    shell(<ServicesPage go={() => {}} />);
    expect(within(await screen.findByRole("region", { name: "Databases" })).getAllByRole("listitem")).toHaveLength(8);
    // A kind this app doesn't know is listed all the same.
    expect(within(screen.getByRole("region", { name: "Other" })).getByText("strange")).toBeTruthy();
  });
});

describe("PHP", () => {
  it("offers a version's update in its row, and shows how far it is there", async () => {
    answers["php.list"] = () => ({ default: "8.5.1", versions: ["8.5.1", "8.4.29"].map((version) => ({ version, dir: "", installed: true, system: false, xdebug: false, xdebug_available: false })) });
    answers["updates.check"] = () => ({ php: [{ version: "8.4.29", newest: "8.4.30", update: true }] });
    answers["php.extensions"] = () => ({ toggles: [], built_in: [], static_build: true });
    answers["jobs.start"] = ({ args }) => (jobs.push(args as string[]), { job: 1 });
    answers["jobs.get"] = () => new Promise(() => {});
    shell(<PhpPage />);
    await userEvent.click(await screen.findByRole("button", { name: "Update to 8.4.30" }));
    const row = screen.getByRole("button", { name: "Updating…" }).closest("li")!;
    expect(row.textContent).toContain("PHP 8.4.29");
    expect(row.textContent).toContain("Working…");
    expect(jobs).toEqual([["php", "update", "8.4"]]);
    expect(screen.queryByText("Installed")).toBeNull();
  });
});

describe("the tray's list", () => {
  it("says how many sites it leaves out, and why a service isn't running", async () => {
    const onOpenKiln = vi.fn();
    render(
      <TrayPopup
        summary=""
        sites={[{ name: "shop.test", secure: true, detail: "" }]}
        more={8}
        services={[{ id: "redis", name: "redis", state: "attention", label: "Keeps crashing" }]}
        onOpenSite={() => {}} onToggleService={() => {}} onOpenKiln={onOpenKiln} onStopAll={() => {}} onQuit={() => {}}
      />,
    );
    await userEvent.click(screen.getByRole("button", { name: "8 more in Kiln" }));
    expect(onOpenKiln).toHaveBeenCalled();
    await waitFor(() => expect(screen.getByText("Keeps crashing")).toBeTruthy());
  });
});
