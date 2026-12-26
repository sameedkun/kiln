import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { definitionOf, draftOf, emptyDraft, fitsForm, hasComments, isRight, joinWords, kindFrom, readPairs, splitWords, toToml, wrongWith, type Definition } from "./definition";

// The form of a service of the user's own, and its file (ADR 0115).
const odd: Definition = {
  name: 'Odd "words"',
  version: null,
  program: String.raw`C:\Program Files\Odd\new\tool.exe`,
  args: ["--port", "{port}", "a b", "", String.raw`C:\x` + "\\", 'say "hi"', "{{as it is}}", "tab\there", "é \u{1f600}", "\u007f"],
  ports: [
    ["main", 4222],
    ["http", 8222],
  ],
  dotenv: { ODD_URL: "x://127.0.0.1:{port}/?a=b#c" },
  variables: { ODD_LOG: String.raw`{data}\log` },
  stop: ["{program}", "stop"],
  web: "http",
  license: null,
  download: null,
};

describe("the file the form writes", () => {
  // Rust reads this very file and says what it finds: what_the_apps_form_writes_is_read_as_it_was_typed.
  it("is the one Kiln's own test reads", () => {
    expect(toToml(odd)).toBe(readFileSync("src/app/definition.toml", "utf8").replaceAll("\r\n", "\n"));
  });

  it("keeps what the form doesn't ask about", () => {
    const pinned: Definition = { ...odd, version: "2.1", license: "MIT", program: "x/nats.exe", download: { url: "https://example.com/x.zip", sha256: "ab".repeat(32), folder: "x" } };
    const again = definitionOf(draftOf("odd", pinned), pinned)!;
    expect(again).toEqual(pinned);
    expect(toToml(again)).toContain(`[download]\nurl = "https://example.com/x.zip"\nsha256 = "${"ab".repeat(32)}"\nfolder = "x"\n`);
  });

  it("can't be broken out of by what is typed", () => {
    const text = toToml({ ...odd, name: '"\nprogram = "evil.exe', args: ["'''\n[download]"], dotenv: { A: '"\nB="' } });
    // One line for each setting, whatever is in it.
    expect(text.split("\n").filter((l) => l.startsWith("program"))).toHaveLength(1);
    expect(text).not.toMatch(/^\[download\]/m);
  });
});

describe("what is typed", () => {
  it("takes a command line apart as Windows does, and puts it together again", () => {
    expect(splitWords(String.raw`-a "b c" D:\x\y "D:\my files\\" "say \"hi\"" ""  x`)).toEqual(["-a", "b c", String.raw`D:\x\y`, "D:\\my files\\", 'say "hi"', "", "x"]);
    expect(splitWords('"say ""hi""" ""')).toEqual(['say "hi"', ""]);
    expect(splitWords('one\n two\t"three')).toBeNull();
    expect(splitWords("one\n two")).toEqual(["one", "two"]);
    expect(splitWords("  ")).toEqual([]);
    for (const words of [odd.args, ["\\\\server\\x y\\", '\\"', "a\\\\", "\\", '"'], [""], []]) expect(splitWords(joinWords(words))).toEqual(words);
  });

  it("reads KEY=value lines, and says which isn't one", () => {
    expect(readPairs("A=1\n\n B_2 = x=y \r\nC=")).toEqual({ pairs: { A: "1", B_2: "x=y", C: "" } });
    expect(readPairs("A=1\nB C=2").wrong).toContain("B C=2");
    expect(readPairs("=2").wrong).toBeDefined();
    expect(readPairs("A=1\nA=2").wrong).toBe("A is there twice.");
    expect(readPairs("toString=1\n__proto__=2")).toEqual({ pairs: Object.fromEntries([["toString", "1"], ["__proto__", "2"]]), wrong: undefined });
  });

  it("makes a short name of the name", () => {
    expect(["NATS", "NATS Server 2", "3proxy", "Ünïcode", "--x--", "東京"].map(kindFrom)).toEqual(["nats", "nats-server-2", "proxy", "n-code", "x", ""]);
  });

  it("knows what is missing before Kiln is asked", () => {
    const draft = { ...emptyDraft(), kind: "nats", name: "NATS", program: "D:\\Tools\\nats.exe", ports: [{ role: "main", port: "4222" }] };
    expect(isRight(wrongWith(draft, false))).toBe(true);
    expect(wrongWith({ ...draft, program: "nats.exe" }, false).program).toBeDefined();
    expect(wrongWith({ ...draft, program: "x/nats.exe" }, true).program).toBeUndefined();
    expect(wrongWith(draft, false, ["nats"]).kind).toContain("already");
    expect(wrongWith({ ...draft, args: '"open' }, false).args).toBeDefined();
    for (const stop of ["", "{program} --signal quit", "C:\\nats\\stop.exe", '"C:\\my tools\\stop.exe" now']) expect(wrongWith({ ...draft, stop }, false).stop).toBeUndefined();
    for (const stop of ["nats-server --stop", "stop.cmd", '"open', '""']) expect(wrongWith({ ...draft, stop }, false).stop).toBeDefined();
    for (const port of ["80", "", "x", "70000"]) expect(isRight(wrongWith({ ...draft, ports: [{ role: "main", port }] }, false))).toBe(false);
    expect(wrongWith({ ...draft, ports: [{ role: "main", port: "4222" }, { role: "main", port: "4223" }] }, false).ports[1]).toContain("twice");
  });

  it("says when a file holds what the form can't, and when it has comments", () => {
    expect(fitsForm(odd)).toBe(true);
    expect(fitsForm({ ...odd, dotenv: { A: " x" } })).toBe(false);
    expect(fitsForm({ ...odd, variables: { A: "x\ny" } })).toBe(false);
    expect(fitsForm({ ...odd, stop: [] })).toBe(false);
    expect(hasComments('name = "x" # mine\n')).toBe(true);
    expect(hasComments("# mine\n")).toBe(true);
    expect(hasComments("port = 1#mine\n")).toBe(true);
    expect(hasComments('url = "http://x/#a"\nb = "a \\" #b"\nc = \'C:\\ #\'\n')).toBe(false);
  });
});
