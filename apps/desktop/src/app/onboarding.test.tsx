import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// The set-up in its window (ADR 0057, ADR 0103): what it asks for, how it waits, where focus goes.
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
const { MainApp } = await import("./MainApp");

const status = { ready: false, web: { installed: false, running: false }, php: { versions: [] as string[], default: null as string | null }, composer: false, node: 0, ca: { exists: false, trusted: null }, hosts: { sites: 0, missing: [] }, wildcard_dns: false, shims_on_path: false, login_item: "none" };
/** How each command ends; by default it does. */
let end: (args: string[]) => Promise<{ ok: boolean; message?: string }>;

beforeEach(() => {
  for (const key of Object.keys(answers)) delete answers[key];
  jobs.length = 0;
  end = async () => ({ ok: true });
  let now = status;
  answers.daemon_state = () => "running";
  answers.settings_get = () => ({ start_in: "window", close_notice_shown: true, onboarding_dismissed: false });
  answers.set_onboarding_dismissed = () => null;
  answers.set_tray = () => null;
  answers["setup.status"] = () => now;
  answers["sites.list"] = () => ({ parked: [], sites: [], proxies: [], skipped: [], warnings: [] });
  answers["services.list"] = () => ({ supervisor_running: true, instances: [] });
  answers["history.list"] = () => ({ operations: [], hidden: 0 });
  answers["php.available"] = () => ({ releases: [{ line: "8.4" }, { line: "8.5" }] });
  answers["jobs.start"] = ({ args }) => {
    jobs.push(args as string[]);
    return { job: jobs.length };
  };
  answers["jobs.get"] = async ({ job }) => {
    const args = jobs[Number(job) - 1];
    const { ok, message } = await end(args);
    if (ok && args[0] === "web") now = { ...now, web: { installed: true, running: args[1] === "start" } };
    if (ok && args[0] === "php") now = { ...now, php: { versions: ["8.5.1"], default: "8.5.1" } };
    return { running: false, events: [], finished: { job, ok, exit: ok ? 0 : 1, needs_confirmation: false, last: { type: ok ? "result" : "error", message } } };
  };
});
afterEach(cleanup);

const open = async () => {
  render(
    <ToastProvider>
      <ChangeProvider>
        <MainApp />
      </ChangeProvider>
    </ToastProvider>,
  );
  await screen.findByRole("heading", { name: "Welcome to Kiln" });
};

describe("the set-up (ADR 0057)", () => {
  it("keeps the window behind it out of reach, starts each step at its heading, and gives focus back", async () => {
    await open();
    const nav = document.querySelector("nav[aria-label=Pages]")!;
    expect(nav.closest("[inert]")).not.toBeNull();
    await waitFor(() => expect(document.activeElement?.textContent).toBe("Welcome to Kiln"));
    await userEvent.click(screen.getByRole("button", { name: /Projects$/ }));
    expect(document.activeElement?.textContent).toBe("Your projects");
    await userEvent.click(screen.getByRole("button", { name: "Finish later" }));
    expect(screen.queryByRole("dialog", { name: "Your projects" })).toBeNull();
    expect(nav.closest("[inert]")).toBeNull();
  });

  it("installs the web server and PHP with one button, which says it's working", async () => {
    await open();
    let go = () => {};
    end = (args) => (args[1] === "install" && args[0] === "web" ? new Promise((resolve) => (go = () => resolve({ ok: true }))) : Promise.resolve({ ok: true }));
    await userEvent.click(await screen.findByRole("button", { name: "Install the web server and PHP 8.5" }));
    expect(((await screen.findByRole("button", { name: "Working…" })) as HTMLButtonElement).disabled).toBe(true);
    await waitFor(() => expect(jobs).toHaveLength(1));
    go();
    await screen.findByText("The web server is running.");
    expect(jobs).toEqual([["web", "install"], ["php", "install", "8.5"], ["composer", "install"], ["web", "start"]]);
    expect(screen.getByRole("button", { name: "Next" })).toBeTruthy();
  });

  it("keeps a failure on the step, and goes on from there", async () => {
    await open();
    end = async (args) => (args[0] === "php" ? { ok: false, message: "windows.php.net didn't answer" } : { ok: true });
    await userEvent.click(await screen.findByRole("button", { name: "Install the web server and PHP 8.5" }));
    expect((await screen.findByRole("alert")).textContent).toBe("windows.php.net didn't answer");
    end = async () => ({ ok: true });
    // The web server is there already: only PHP is left.
    await userEvent.click(await screen.findByRole("button", { name: "Install PHP 8.5" }));
    await screen.findByText("The web server is running.");
    expect(jobs.filter((j) => j[0] === "web" && j[1] === "install")).toHaveLength(1);
  });

  it("asks for the PHP versions again when they couldn't be read", async () => {
    const releases = answers["php.available"];
    answers["php.available"] = () => {
      throw new Error("no network");
    };
    await open();
    await userEvent.click(await screen.findByRole("button", { name: "Try again" }).then((b) => ((answers["php.available"] = releases), b)));
    expect(await screen.findByRole("button", { name: "Install the web server and PHP 8.5" })).toBeTruthy();
  });
});

describe("Settings' update badge (ADR 0103)", () => {
  it("leads to the tab with the update", async () => {
    answers["setup.status"] = () => ({ ...status, ready: true });
    answers["updates.kiln"] = () => ({ kiln: { version: "0.1.0", checking: true, latest: "v0.2.0", update: true, can_install: true, error: null, page: "" } });
    render(
      <ToastProvider>
        <ChangeProvider>
          <MainApp />
        </ChangeProvider>
      </ToastProvider>,
    );
    await userEvent.click(await screen.findByRole("button", { name: /^Settings/ }));
    expect(screen.getByRole("tab", { name: "About" }).getAttribute("aria-selected")).toBe("true");
    expect(await screen.findByText("Kiln 0.2.0 is out.")).toBeTruthy();
  });
});
