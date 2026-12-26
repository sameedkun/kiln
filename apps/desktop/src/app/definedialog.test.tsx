import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { toToml, type Definition } from "./definition";

// The form for a program of the user's own (ADR 0115): what it hands kilnd, and that nothing is kept
// before the question was answered.
const answers: Record<string, (args: Record<string, unknown>) => unknown> = {};
const jobs: { args: string[]; mode: string }[] = [];
const staged: string[] = [];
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
const { DefineDialog } = await import("./DefineDialog");

const nats: Definition = { name: "NATS", version: null, program: "D:\\Tools\\nats.exe", args: ["--port", "{port}"], ports: [["main", 4222]], dotenv: {}, variables: {}, stop: null, web: null, license: null, download: null };
const digest = "AB12";
const shell = (page: ReactNode) =>
  render(
    <ToastProvider>
      <ChangeProvider>{page}</ChangeProvider>
    </ToastProvider>,
  );
const button = (name: string) => screen.getByRole<HTMLButtonElement>("button", { name });

beforeEach(() => {
  for (const key of Object.keys(answers)) delete answers[key];
  jobs.length = staged.length = 0;
  answers["settings.get"] = () => ({ tld: "test", wildcard_dns: true });
  answers["services.catalog"] = () => ({ kinds: [{ kind: "mysql", name: "MySQL", license: "", versions: ["9.7"], ports: [], runs_in_project: false }], wrong: [] });
  answers["config.stage"] = ({ text }) => {
    staged.push(text as string);
    return { token: "ab" };
  };
  answers["jobs.start"] = ({ args, mode }) => ({ job: jobs.push({ args: args as string[], mode: mode as string }) });
  answers["jobs.get"] = ({ job }) => {
    const { mode } = jobs[(job as number) - 1];
    const asks = mode === "preview";
    return {
      running: false,
      started: String(job),
      events: asks
        ? [
            { type: "note", text: "It runs as you, with all you may do." },
            { type: "preview", summary: "NATS (nats), a service of your own", changes: [{ target: "Runs", before: null, after: "D:\\Tools\\nats.exe --port {port}" }, { target: "Ports", before: null, after: "main 4222" }] },
            { type: "confirm", question: "Keep this service?", with: ["--shown", digest] },
          ]
        : [],
      finished: { job, ok: !asks, exit: asks ? 3 : 0, needs_confirmation: asks, last: { type: "result" } },
    };
  };
});
afterEach(cleanup);

async function type() {
  await userEvent.type(screen.getByLabelText("Name"), "NATS");
  await userEvent.type(screen.getByLabelText("Program"), "D:\\Tools\\nats.exe");
  await userEvent.type(screen.getByLabelText("Arguments"), "--port {{port}");
  await userEvent.type(screen.getByLabelText("Port 1"), "4222");
}

describe("a program of your own", () => {
  it("is staged, shown, and kept only as it was shown, after a yes", async () => {
    const onKept = vi.fn();
    shell(<DefineDialog onKept={onKept} onClose={() => {}} />);
    expect(button("Show what it runs").disabled).toBe(true);
    await type();
    expect(screen.getByLabelText<HTMLInputElement>("Short name").value).toBe("nats");
    await userEvent.click(button("Show what it runs"));
    expect(await screen.findByText("D:\\Tools\\nats.exe --port {port}")).toBeTruthy();
    // Lines that go look the same as lines that come: the list says which these are.
    expect(screen.getByText("All of this is new:")).toBeTruthy();
    expect(screen.getByText("It runs as you, with all you may do.")).toBeTruthy();
    expect(staged).toEqual([toToml(nats)]);
    const args = ["service", "define", "--staged", "ab", "--kind", "nats"];
    expect(jobs).toEqual([{ args, mode: "preview" }]);
    expect(onKept).not.toHaveBeenCalled();
    await userEvent.click(button("Confirm"));
    // The yes carries what the question gave: Kiln keeps nothing else for it.
    await vi.waitFor(() => expect(onKept).toHaveBeenCalledWith("nats"));
    expect(jobs[1]).toEqual({ args: [...args, "--shown", digest], mode: "apply" });
  });

  it("stays with what was typed after a no", async () => {
    const [onKept, onClose] = [vi.fn(), vi.fn()];
    shell(<DefineDialog onKept={onKept} onClose={onClose} />);
    await type();
    await userEvent.click(button("Show what it runs"));
    await screen.findByText("Keep this service?");
    await userEvent.click(screen.getAllByRole("button", { name: "Cancel" }).at(-1)!);
    expect(screen.getByLabelText<HTMLInputElement>("Name").value).toBe("NATS");
    expect(jobs).toHaveLength(1);
    expect(onKept).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("doesn't take a name Kiln has, and says so by the field", async () => {
    shell(<DefineDialog onClose={() => {}} />);
    await type();
    await userEvent.clear(screen.getByLabelText("Short name"));
    await userEvent.type(screen.getByLabelText("Short name"), "mysql");
    expect(await screen.findByText("Kiln has a service called mysql already.")).toBeTruthy();
    expect(button("Show what it runs").disabled).toBe(true);
  });

  it("changes one there is, and keeps what the form doesn't show", async () => {
    const pinned: Definition = { ...nats, version: "2.1", license: "Apache-2.0", program: "nats/nats.exe", download: { url: "https://example.com/nats.zip", sha256: "ab".repeat(32), folder: null } };
    answers["services.definition"] = ({ kind }) => ({ kind, path: "C:\\k\\nats.toml", text: `# mine\n${toToml(pinned)}`, said: pinned, wrong: null, instances: ["nats"] });
    shell(<DefineDialog of="nats" onClose={() => {}} />);
    const args = await screen.findByLabelText<HTMLTextAreaElement>("Arguments");
    expect(args.value).toBe("--port {port}");
    expect(screen.getByLabelText<HTMLInputElement>("Short name").disabled).toBe(true);
    expect(screen.getByText(/Saving from here writes it anew/)).toBeTruthy();
    // Nothing changed is nothing to show.
    expect(button("Show what it runs").disabled).toBe(true);
    await userEvent.type(args, " -V");
    await userEvent.click(button("Show what it runs"));
    await screen.findByText("Keep this service?");
    expect(staged).toEqual([toToml({ ...pinned, args: ["--port", "{port}", "-V"] })]);
  });

  it("writes one anew whose file can't be read, and leaves alone one it can't hold", async () => {
    answers["services.definition"] = ({ kind }) => ({ kind, path: "C:\\k\\nats.toml", text: "name = 1", said: null, wrong: "line 1: invalid type", instances: [] });
    shell(<DefineDialog of="nats" onClose={() => {}} />);
    expect((await screen.findByRole("alert")).textContent).toContain("line 1: invalid type. What you write here replaces it.");
    expect(screen.getByLabelText<HTMLInputElement>("Short name").value).toBe("nats");
    cleanup();
    const said = { ...nats, variables: { A: "one\ntwo" } };
    answers["services.definition"] = ({ kind }) => ({ kind, path: "C:\\k\\nats.toml", text: toToml(said), said, wrong: null, instances: [] });
    shell(<DefineDialog of="nats" onClose={() => {}} />);
    expect((await screen.findByRole("alert")).textContent).toContain("can't hold");
    expect(screen.queryByLabelText("Name")).toBeNull();
    expect(button("Show what it runs").disabled).toBe(true);
  });

  it("has no web page unless one was chosen, and it follows its port's name", async () => {
    shell(<DefineDialog onClose={() => {}} />);
    await type();
    await userEvent.clear(screen.getByLabelText("Name of port 1"));
    await userEvent.type(screen.getByLabelText("Name of port 1"), "client");
    const page = screen.getByLabelText<HTMLSelectElement>("Web page");
    expect(page.value).toBe("");
    await userEvent.selectOptions(page, "client");
    await userEvent.type(screen.getByLabelText("Name of port 1"), "s");
    expect(page.value).toBe("clients");
    await userEvent.click(button("Show what it runs"));
    await screen.findByText("Keep this service?");
    expect(staged[0]).toContain('web = "clients"');
  });

  it("keeps its last part open while something in it is deleted", async () => {
    const said = { ...nats, stop: ["{program}", "x"] };
    answers["services.definition"] = ({ kind }) => ({ kind, path: "C:\\k\\nats.toml", text: toToml(said), said, wrong: null, instances: [] });
    shell(<DefineDialog of="nats" onClose={() => {}} />);
    const stop = await screen.findByLabelText<HTMLTextAreaElement>("Command that stops it");
    expect(stop.closest("details")!.open).toBe(true);
    await userEvent.clear(stop);
    expect(stop.closest("details")!.open).toBe(true);
    await userEvent.type(stop, "nats");
    await userEvent.tab();
    expect(screen.getByText(/It begins with \{program\}/)).toBeTruthy();
  });

  it("says at once what is wrong with one that was kept, whatever part of it is changed", async () => {
    const said = { ...nats, stop: ["nats", "stop"] };
    answers["services.definition"] = ({ kind }) => ({ kind, path: "C:\\k\\nats.toml", text: toToml(said), said, wrong: null, instances: [] });
    shell(<DefineDialog of="nats" onClose={() => {}} />);
    expect(await screen.findByText(/It begins with \{program\}/)).toBeTruthy();
  });

  it("says that a service has to go before another version of a download can come", async () => {
    const pinned: Definition = { ...nats, version: "2.1", program: "nats/nats.exe", download: { url: "https://example.com/nats.zip", sha256: "ab".repeat(32), folder: null } };
    answers["services.definition"] = ({ kind }) => ({ kind, path: "C:\\k\\nats.toml", text: toToml(pinned), said: pinned, wrong: null, instances: ["nats-2"] });
    shell(<DefineDialog of="nats" onClose={() => {}} />);
    expect(await screen.findByText(/remove nats-2 first \(the data stays\), then take it from a file\./)).toBeTruthy();
  });

  it("looks again when what was shown isn't what it is now, with the new answer", async () => {
    let digest = "OLD";
    const get = answers["jobs.get"];
    answers["jobs.get"] = (p) => {
      const { args, mode } = jobs[(p.job as number) - 1];
      const got = get(p) as { events: { type: string; with?: string[] }[]; finished: Record<string, unknown> };
      if (mode === "preview") got.events.find((e) => e.type === "confirm")!.with = ["--shown", digest];
      else if (args.at(-1) === "OLD") got.finished = { ...got.finished, ok: false, last: { type: "error", message: "what nats would run isn't what was shown" } };
      return got;
    };
    const onKept = vi.fn();
    shell(<DefineDialog onKept={onKept} onClose={() => {}} />);
    await type();
    await userEvent.click(button("Show what it runs"));
    await screen.findByText("Keep this service?");
    await userEvent.click(button("Confirm"));
    expect((await screen.findByRole("alert")).textContent).toContain("isn't what was shown");
    expect(screen.queryByRole("button", { name: "Confirm" })).toBeNull();
    digest = "NEW";
    await userEvent.click(button("Look again"));
    await userEvent.click(await screen.findByRole("button", { name: "Confirm" }));
    await vi.waitFor(() => expect(onKept).toHaveBeenCalledWith("nats"));
    expect(jobs.map((j) => `${j.mode} ${j.args.at(-1)}`)).toEqual(["preview nats", "apply OLD", "preview nats", "apply NEW"]);
  });

  it("changes the one that is open from a file, whatever the file is called", async () => {
    answers["services.definition"] = ({ kind }) => ({ kind, path: "C:\\k\\nats.toml", text: toToml(nats), said: nats, wrong: null, instances: [] });
    answers.pick_definition = () => ({ kind: "nats-copy", text: "name = \"NATS\"\n" });
    shell(<DefineDialog of="nats" onClose={() => {}} />);
    await screen.findByLabelText("Arguments");
    await userEvent.click(button("Take it from a file…"));
    await screen.findByText("Keep this service?");
    expect(jobs[0].args.slice(-2)).toEqual(["--kind", "nats"]);
  });

  it("takes a file the user picked, under the file's own name", async () => {
    answers.pick_definition = () => ({ kind: "qdrant", text: "name = \"Qdrant\"\n" });
    const onKept = vi.fn();
    shell(<DefineDialog onKept={onKept} onClose={() => {}} />);
    await userEvent.click(button("Have a file for it?"));
    await screen.findByText("Keep this service?");
    expect(staged).toEqual(['name = "Qdrant"\n']);
    expect(jobs[0].args.slice(-2)).toEqual(["--kind", "qdrant"]);
    await userEvent.click(button("Confirm"));
    await vi.waitFor(() => expect(onKept).toHaveBeenCalledWith("qdrant"));
  });
});
