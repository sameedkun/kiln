import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { RecordedRequest, Site } from "./api";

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
const { SiteQueries, remarks } = await import("./Queries");

const site = { host: "shop.test", project: "D:/Code/shop", driver: "laravel" } as Site;
const request = (more: Partial<RecordedRequest> = {}): RecordedRequest => ({ id: "a1", at: 1_798_000_000, method: "GET", uri: "/orders", route: "orders", action: "App\\Http\\Controllers\\OrderController@index", status: 200, ms: 412.4, queries: 63, sql_ms: 231.7, repeated: 58, slow: 1, http: 0, error: null, ...more });
const show = () =>
  render(
    <ToastProvider>
      <ChangeProvider>
        <SiteQueries site={site} />
      </ChangeProvider>
    </ToastProvider>,
  );
const started = () => asked.filter((a) => a.key === "jobs.start").map((a) => a.args.args);

beforeEach(() => {
  for (const key of Object.keys(answers)) delete answers[key];
  asked.length = 0;
});
afterEach(cleanup);

describe("a site's queries (ADR 0105)", () => {
  it("says what is wrong with a request, and nothing when nothing is", () => {
    expect(remarks(request())).toEqual(["58 repeated", "1 slow one"]);
    expect(remarks(request({ repeated: 0, slow: 2, error: "Illuminate\\Database\\QueryException" }))).toEqual(["QueryException", "2 slow ones"]);
    expect(remarks(request({ repeated: 0, slow: 0 }))).toEqual([]);
  });

  it("records only once the switch is on, and says what that means", async () => {
    answers["queries.get"] = () => ({ host: "shop.test", recording: false, available: true, requests: [] });
    answers["jobs.start"] = () => ({ job: 1 });
    show();
    const turn = await screen.findByRole("switch", { name: "Record the requests to shop.test" });
    expect(turn.getAttribute("aria-checked")).toBe("false");
    expect(screen.getByText(/values given to them aren't kept/)).toBeTruthy();
    expect(started()).toEqual([]);
    await userEvent.click(turn);
    await vi.waitFor(() => expect(started()).toEqual([["record", "on", "shop.test"]]));
  });

  it("opens a request, with what to look at and where each query came from", async () => {
    answers["queries.get"] = ({ request: id }) =>
      id
        ? {
            ...request(),
            advice: ["The same query ran 58 times (88.4 ms) from app/Http/Controllers/OrderController.php:31"],
            memory: 1,
            more: 3,
            groups: [
              { sql: "select 1", from: null, on: "mysql", count: 1, ms: 1, slowest_ms: 1 },
              { sql: "select * from customers where id = ?", from: { file: "app/Http/Controllers/OrderController.php", line: 31 }, on: "mysql", count: 58, ms: 88.4, slowest_ms: 2 },
              { sql: "select 2", from: { file: "resources/views/orders.blade.php", line: null }, on: "mysql", count: 1, ms: 1, slowest_ms: 1 },
            ],
            calls: [],
            cache: { hits: 0, misses: 0 },
            jobs: [],
          }
        : { host: "shop.test", recording: true, available: true, requests: [request()] };
    answers["jobs.start"] = () => ({ job: 1 });
    show();
    await userEvent.click(await screen.findByRole("button", { name: /GET \/orders/ }));
    expect(await screen.findByText(/ran 58 times/)).toBeTruthy();
    expect(screen.getByText("58 ×")).toBeTruthy();
    expect(screen.getByText("Laravel or a package")).toBeTruthy();
    expect(screen.getByText(/And 3 more/)).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "app/Http/Controllers/OrderController.php:31" }));
    await userEvent.click(screen.getByRole("button", { name: "resources/views/orders.blade.php" }));
    expect(started()).toEqual([
      ["code", "shop.test", "--goto", "app/Http/Controllers/OrderController.php:31"],
      ["code", "shop.test", "--goto", "resources/views/orders.blade.php"],
    ]);
    await userEvent.click(screen.getByRole("button", { name: "All requests" }));
    expect(await screen.findByRole("switch")).toBeTruthy();
  });

  it("says why it can't be read, with a way to try again", async () => {
    answers["queries.get"] = () => {
      throw new Error("kilnd isn't answering");
    };
    show();
    expect((await screen.findByRole("alert")).textContent).toContain("isn't answering");
    answers["queries.get"] = () => ({ host: "shop.test", recording: true, available: true, requests: [] });
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(await screen.findByText(/Open a page of shop.test/)).toBeTruthy();
  });
});
