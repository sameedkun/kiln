import { act, cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// What every page shares (ADR 0103): how it says it's reading or couldn't, where focus goes,
// and the keyboard.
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

const { Chips } = await import("../components/Chips");
const { ToastProvider } = await import("../components/Toast");
const { ChangeProvider } = await import("./Change");
const { DaemonContext, useRead } = await import("./hooks");
const { ReadState } = await import("./ReadState");
const { MainApp, pageIds } = await import("./MainApp");
const { LogPanel } = await import("./LogsPage");
const { AddDialog } = await import("./ServicesPage");

const shell = (page: ReactNode) =>
  render(
    <ToastProvider>
      <ChangeProvider>{page}</ChangeProvider>
    </ToastProvider>,
  );

beforeEach(() => {
  for (const key of Object.keys(answers)) delete answers[key];
  jobs.length = 0;
  answers.daemon_state = () => "running";
  answers.settings_get = () => ({ start_in: "window", close_notice_shown: true, onboarding_dismissed: true });
  answers.set_tray = () => null;
  answers.login_item = () => "none";
  answers["editor.get"] = () => ({ chosen: null, using: null, found: [], known: [] });
  answers["snapshots.settings"] = () => ({ auto: true, daily: false, keep: 10 });
  answers["settings.get"] = () => ({ tld: "test" });
  answers["setup.status"] = () => ({ ready: true, web: { installed: true, running: true }, ca: { exists: true, trusted: true } });
  answers["sites.list"] = () => ({ parked: [], sites: [], proxies: [], skipped: [], warnings: [] });
  answers["services.list"] = () => ({ supervisor_running: true, instances: [] });
  answers["history.list"] = () => ({ operations: [], hidden: 0 });
  answers["jobs.list"] = () => [];
  answers["jobs.start"] = ({ args }) => {
    jobs.push(args as string[]);
    return { job: 1 };
  };
  answers["jobs.get"] = () => ({ running: false, events: [], finished: { job: 1, ok: true, exit: 0, needs_confirmation: false, last: { type: "result" } } });
});
afterEach(cleanup);

function Things() {
  const read = useRead<{ name: string }>("things.list");
  return (
    <>
      <ReadState read={read} what="the things" />
      {read.data && <p>{read.data.name}</p>}
    </>
  );
}

describe("a read's states", () => {
  it("says it's reading, then why it couldn't, and tries again", async () => {
    let answer: (error?: string) => void = () => {};
    answers["things.list"] = () => new Promise((resolve, reject) => (answer = (error) => (error ? reject(error) : resolve({ name: "A thing" }))));
    shell(<Things />);
    expect(screen.getByText("Reading the things…")).toBeTruthy();
    await act(async () => answer("the state database is locked"));
    expect(screen.getByRole("alert").textContent).toContain("Couldn't read the things: the state database is locked");
    expect(screen.queryByText("Reading the things…")).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect((screen.getByRole("button", { name: "Trying…" }) as HTMLButtonElement).disabled).toBe(true);
    await act(async () => answer());
    expect(screen.getByText("A thing")).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("keeps what was read when a later read fails", async () => {
    const read = { data: { name: "A thing" }, error: "gone", loading: false, reload: () => {} };
    shell(<ReadState read={read} what="the things" />);
    expect(screen.getByRole("alert")).toBeTruthy();
    cleanup();
    // Reading again isn't "Reading…": the page keeps what it shows.
    shell(<ReadState read={{ ...read, error: undefined, loading: true }} what="the things" />);
    expect(screen.queryByRole("status", { name: /Reading/ })).toBeNull();
    expect(screen.queryByText(/Reading/)).toBeNull();
  });

  it("leaves it to the window to say that kilnd isn't answering", () => {
    const { container } = render(
      <DaemonContext value="unreachable">
        <ReadState read={{ data: undefined, error: "no pipe", loading: false, reload: () => {} }} what="the things" />
      </DaemonContext>,
    );
    expect(container.textContent).toBe("");
  });

  it("isn't reading when there is nothing to read", () => {
    function Nothing() {
      return <ReadState read={useRead(null)} what="its databases" />;
    }
    const { container } = render(<Nothing />);
    expect(container.textContent).toBe("");
  });
});

describe("getting around with the keyboard", () => {
  it("opens the sidebar's pages with Ctrl+1 to Ctrl+9, and starts each at its heading", async () => {
    shell(<MainApp />);
    await screen.findByRole("heading", { name: "Home", level: 1 });
    const nav = screen.getByRole("navigation", { name: "Pages" });
    // The keys follow the sidebar's own order, and there is a page for every one.
    expect([...nav.querySelectorAll("button")].map((b) => b.title)).toEqual([...pageIds.map((_, i) => `Ctrl+${i + 1}`), "Ctrl+,"]);
    // Nothing takes focus as the app opens.
    expect(document.activeElement).toBe(document.body);
    await userEvent.keyboard("{Control>}2{/Control}");
    expect(document.activeElement).toBe(screen.getByRole("heading", { name: "Sites", level: 1 }));
    await userEvent.keyboard("{Control>},{/Control}");
    expect(document.activeElement).toBe(screen.getByRole("heading", { name: "Settings", level: 1 }));
    // A tab isn't a page: focus stays on it.
    await userEvent.click(screen.getByRole("tab", { name: "Data" }));
    expect(document.activeElement).toBe(screen.getByRole("tab", { name: "Data" }));
    // Not over a dialog.
    await userEvent.keyboard("{Control>}k{/Control}");
    await userEvent.keyboard("{Control>}1{/Control}");
    expect(screen.getByRole("heading", { name: "Settings", level: 1 })).toBeTruthy();
  });

  it("presses a dialog's main button with Enter, once it can be pressed", async () => {
    answers["services.catalog"] = () => ({ kinds: [] });
    const { ProxyDialog } = await import("./SitesPage");
    const closed = vi.fn();
    shell(<ProxyDialog onClose={closed} />);
    await userEvent.type(screen.getByRole("textbox", { name: "Name" }), "vite{Enter}");
    expect(jobs).toEqual([]);
    await userEvent.type(screen.getByRole("textbox", { name: "Port" }), "5173{Enter}");
    await waitFor(() => expect(closed).toHaveBeenCalled());
    // Pressed once; what follows is the offer to make the new name work.
    expect(jobs.filter((j) => j[0] === "proxy")).toEqual([["proxy", "vite", "5173"]]);
    expect(jobs.slice(1).every((j) => j[0] === "hosts" || j[0] === "dns")).toBe(true);
  });

  it("adds a service of the user's own, and says why one can't be", async () => {
    answers["settings.get"] = () => ({ services_data_default: "D:/data" });
    answers["services.catalog"] = () => ({
      kinds: [
        { kind: "redis", name: "Redis", license: "AGPL", versions: ["8.2"], ports: [], runs_in_project: false },
        { kind: "postbox", name: "Postbox", license: "not said", versions: ["local"], ports: [], runs_in_project: false, defined: true },
      ],
      wrong: [{ kind: "nats", why: "line 2: invalid type" }],
    });
    shell(<AddDialog onClose={() => {}} />);
    expect(await screen.findByText(/Your own nats isn't offered.*line 2: invalid type/)).toBeTruthy();
    expect(screen.getByText(/checks it against a pinned hash/)).toBeTruthy();
    await userEvent.click(screen.getByRole("radio", { name: /Postbox/ }));
    // Kiln vouches for its own downloads only.
    expect(screen.queryByText(/pinned hash/)).toBeNull();
    expect(screen.getByRole("button", { name: "Add Postbox" }).hasAttribute("disabled")).toBe(false);
  });

  it("moves through a radio group with the arrows, past what can't be chosen", async () => {
    answers["settings.get"] = () => ({});
    answers["services.catalog"] = () => ({
      kinds: [
        { kind: "mysql", name: "MySQL", license: "", versions: ["9.7"], ports: [], runs_in_project: false },
        { kind: "opensearch", name: "OpenSearch", license: "", versions: [], ports: [], runs_in_project: false },
        { kind: "redis", name: "Redis", license: "", versions: ["8.2"], ports: [], runs_in_project: false },
      ],
    });
    shell(<AddDialog onClose={() => {}} />);
    const group = await screen.findByRole("radiogroup", { name: "Service" });
    await within(group).findByRole("radio", { name: /MySQL/ });
    const stops = () => within(group).getAllByRole("radio").filter((r) => r.tabIndex === 0).map((r) => r.textContent);
    // One stop for Tab, the first while none is chosen.
    expect(stops()).toEqual(["MySQL9.7"]);
    within(group).getByRole("radio", { name: /MySQL/ }).focus();
    await userEvent.keyboard("{ArrowRight}");
    const redis = within(group).getByRole("radio", { name: /Redis/ });
    expect(document.activeElement).toBe(redis);
    expect(redis.getAttribute("aria-checked")).toBe("true");
    expect(stops()).toEqual(["Redis8.2"]);
    await userEvent.keyboard("{ArrowRight}");
    expect(document.activeElement?.textContent).toContain("MySQL");
  });
});

describe("chips", () => {
  it("can be reached by Tab when what is chosen isn't among them", () => {
    render(<Chips label="Which log" value={"gone" as string} onChange={() => {}} options={[{ id: "app", label: "App" }, { id: "queue", label: "Queue" }]} />);
    expect(screen.getAllByRole("radio").map((r) => r.tabIndex)).toEqual([0, -1]);
  });
});

describe("a log's filter that matches nothing", () => {
  it("says so, and shows everything again", async () => {
    answers["logs.tail"] = ({ source }) => ({ source, path: "C:/k/caddy.log", lines: ["2026-12-07T10:30:01Z ready"], offset: 1, reset: false });
    shell(<LogPanel source="web" label="Web server" />);
    await screen.findByRole("log");
    await userEvent.type(screen.getByRole("textbox", { name: "Find" }), "nowhere");
    expect(screen.queryByRole("log")).toBeNull();
    expect(screen.getByText("None of its last 1 line matches.")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Show everything" }));
    expect(screen.getByRole("log").textContent).toContain("ready");
  });
});
