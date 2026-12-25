import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Site, SiteQueue as Queue } from "./api";

const answers: Record<string, (args: Record<string, unknown>) => unknown> = {};
const asked: { key: string; args: Record<string, unknown> }[] = [];
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (command: string, args: Record<string, unknown>) => {
    const key = command === "api" ? (args.method as string) : command;
    const params = command === "api" ? ((args.params as Record<string, unknown>) ?? {}) : args;
    asked.push({ key, args: params });
    if (!answers[key]) throw new Error(`no answer for ${key}`);
    return answers[key](params);
  }),
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const { ToastProvider } = await import("../components/Toast");
const { ChangeProvider } = await import("./Change");
const { SiteQueue, standing } = await import("./Queue");

const site = { host: "shop.test", project: "D:/Code/shop", driver: "laravel" } as Site;
const queue = (more: Partial<Queue> = {}): Queue => ({
  host: "shop.test",
  connection: "database",
  driver: "database",
  queues: [
    { queue: "default", jobs: 2 },
    { queue: "mail", jobs: 0 },
  ],
  queue_error: null,
  failed_total: 1,
  failed: [{ id: "a1", job: "App\\Jobs\\SendInvoice", connection: "database", queue: "mail", at: 1_798_000_000, error: "RuntimeException: the printer is on fire" }],
  failed_error: null,
  worker: null,
  ...more,
});
const onWorker = vi.fn();
const show = () =>
  render(
    <ToastProvider>
      <ChangeProvider>
        <SiteQueue site={site} onWorker={onWorker} />
      </ChangeProvider>
    </ToastProvider>,
  );
const started = () => asked.filter((a) => a.key === "jobs.start").map((a) => [a.args.args, a.args.mode]);

beforeEach(() => {
  for (const key of Object.keys(answers)) delete answers[key];
  asked.length = 0;
  onWorker.mockClear();
});
afterEach(cleanup);

describe("a site's queue (ADR 0107)", () => {
  it("says what waits, and whether anything will run it", () => {
    expect(standing(queue())).toBe("2 jobs in default. Kiln runs no queue worker for it, so jobs wait until one runs.");
    expect(standing(queue({ worker: false }))).toMatch(/worker is stopped/);
    expect(standing(queue({ worker: true, queues: [{ queue: "default", jobs: 0 }] }))).toBe("No jobs are waiting. Kiln runs a queue worker for it.");
    expect(standing(queue({ worker: true, worker_queue: "default", queues: [{ queue: "mail", jobs: 3 }] }))).toMatch(/^3 jobs in mail\. Kiln's queue worker takes only default: for mail/);
    expect(standing(queue({ driver: "sync", queues: [] }))).toMatch(/run at once/);
    expect(standing(queue({ queue_error: "no such table: jobs" }))).toMatch(/can't be read: no such table/);
  });

  it("runs a failed job again, and leads to the worker", async () => {
    answers["queue.get"] = () => queue();
    answers["jobs.start"] = () => ({ job: 1 });
    show();
    await userEvent.click(await screen.findByRole("button", { name: "Queue worker…" }));
    expect(onWorker).toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Run SendInvoice again" }));
    await vi.waitFor(() => expect(started()).toEqual([[["queue", "retry", "shop.test", "a1"], "apply"]]));
  });

  it("asks before it deletes one", async () => {
    answers["queue.get"] = () => queue();
    answers["jobs.start"] = () => ({ job: 1 });
    show();
    await userEvent.click(await screen.findByRole("button", { name: "Delete SendInvoice" }));
    await vi.waitFor(() => expect(started()).toEqual([[["queue", "forget", "shop.test", "a1"], "preview"]]));
  });

  it("opens the whole error", async () => {
    answers["queue.get"] = ({ job }) => (job ? { ...queue().failed[0], exception: "RuntimeException: the printer is on fire\n#0 app/Jobs/SendInvoice.php(9)" } : queue({ worker: true }));
    show();
    const row = await screen.findByRole("button", { name: /SendInvoice in mail/ });
    expect(row.getAttribute("aria-expanded")).toBe("false");
    await userEvent.click(row);
    expect(await screen.findByText(/#0 app\/Jobs\/SendInvoice\.php\(9\)/)).toBeTruthy();
    expect(asked.at(-1)?.args).toEqual({ host: "shop.test", job: "a1" });
  });

  it("says why failed jobs can't be read, not that there are none", async () => {
    answers["queue.get"] = () => queue({ failed: [], failed_total: 0, failed_error: "no such table: failed_jobs" });
    show();
    expect(await screen.findByText(/Failed jobs can't be read: no such table/)).toBeTruthy();
    expect(screen.queryByText("No job has failed.")).toBeNull();
  });
});
