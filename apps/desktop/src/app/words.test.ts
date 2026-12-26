import { describe, expect, test } from "vitest";
import { duration, hintPieces, sentence, stampTime } from "./words";

describe("words", () => {
  test("a duration is in seconds once it takes ten", () => {
    expect([37.14, 412.4, 9999, 22758.5].map(duration)).toEqual(["37.1 ms", "412 ms", "9999 ms", "22.8 s"]);
  });

  test("a finding is a sentence, and a name keeps its letters", () => {
    expect(sentence("not in the hosts file: shop.test")).toBe("Not in the hosts file: shop.test");
    expect(sentence("running (PID 4)")).toBe("Running (PID 4)");
    for (const name of ["mysql-9.7 (MySQL) should run", "php/composer shims aren't installed", "kiln runs under a packaged app", "curl.exe refuses", ".env is missing"]) expect(sentence(name)).toBe(name);
  });

  test("only what is typed is in the code font", () => {
    expect(hintPieces("kiln web start  (issues it)")).toEqual([{ text: "kiln web start", code: true }, { text: " (issues it)", code: false }]);
    expect(hintPieces("add them to .env")).toEqual([{ text: "Add them to .env", code: false }]);
    expect(hintPieces("run `kiln isolate 8.4` there")).toEqual([
      { text: "Run ", code: false },
      { text: "kiln isolate 8.4", code: true },
      { text: " there", code: false },
    ]);
  });

  test("a name that isn't a time is none", () => {
    expect(stampTime("odd.bak")).toBeNull();
  });
});
