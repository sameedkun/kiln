import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { GoTo, matches, type Entry } from "./GoTo";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
afterEach(cleanup);

const entry = (label: string, kind: string, more: Partial<Entry> = {}): Entry => ({ id: label, label, kind, run: vi.fn(), ...more });
const entries = [
  entry("shop.test", "Site", { words: "laravel" }),
  entry("admin.shop.test", "Site"),
  entry("workshop.test", "Site"),
  entry("mysql-9.7", "Service", { words: "mysql" }),
  entry("Services", "Page"),
  entry("Open shop.test", "In the browser", { command: true }),
  entry("Stop mysql-9.7", "Service", { words: "mysql", command: true }),
];
const labels = (typed: string) => matches(entries, typed).map((e) => e.label);

describe("Go to…", () => {
  it("offers places until something is typed, never a command", () => {
    expect(labels("")).toEqual(["shop.test", "admin.shop.test", "workshop.test", "mysql-9.7", "Services"]);
    expect(labels("  ")).toEqual(labels(""));
  });

  it("puts the name that starts with it first, and commands after places", () => {
    expect(labels("shop")).toEqual(["shop.test", "admin.shop.test", "Open shop.test", "workshop.test"]);
    expect(labels("mysql")).toEqual(["mysql-9.7", "Stop mysql-9.7"]);
    expect(labels("STOP my")).toEqual(["Stop mysql-9.7"]);
    expect(labels("laravel")).toEqual(["shop.test"]);
    expect(labels("nothing like it")).toEqual([]);
  });

  it("is worked by the keyboard alone", async () => {
    const onClose = vi.fn();
    render(<GoTo open onClose={onClose} entries={entries} />);
    const field = screen.getByRole("combobox");
    await userEvent.type(field, "shop{ArrowDown}");
    const chosen = screen.getByRole("option", { selected: true });
    expect(chosen.textContent).toContain("admin.shop.test");
    expect(field.getAttribute("aria-activedescendant")).toBe(chosen.id);
    // Past the end is the start again, and typing goes back to the best one.
    await userEvent.type(field, "{ArrowUp}{ArrowUp}");
    expect(screen.getByRole("option", { selected: true }).textContent).toContain("workshop.test");
    await userEvent.type(field, ".");
    expect(screen.getByRole("option", { selected: true }).textContent).toContain("shop.test");
    await userEvent.type(field, "{Enter}");
    expect(entries[0].run).toHaveBeenCalledOnce();
    expect(onClose).toHaveBeenCalledOnce();
  });

  it("says when there is nothing, and Enter then does nothing", async () => {
    const onClose = vi.fn();
    render(<GoTo open onClose={onClose} entries={entries} />);
    await userEvent.type(screen.getByRole("combobox"), "zzz{Enter}");
    expect(screen.getByRole("status").textContent).toContain("zzz");
    expect(onClose).not.toHaveBeenCalled();
    await userEvent.type(screen.getByRole("combobox"), "{Escape}");
    expect(onClose).toHaveBeenCalledOnce();
  });
});
