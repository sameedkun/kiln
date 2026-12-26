// A service of the user's own (ADR 0110) between the app's form and its file (ADR 0115). Kiln reads
// and checks the file and shows what it would run: nothing here decides what is allowed.

/** What a definition says, as `kiln service definition` answers it. */
export interface Definition {
  name: string;
  version: string | null;
  program: string;
  args: string[];
  /** In the file's order: the first is the one apps connect to. */
  ports: [string, number][];
  dotenv: Record<string, string>;
  variables: Record<string, string>;
  stop: string[] | null;
  web: string | null;
  license: string | null;
  download: { url: string; sha256: string; folder: string | null } | null;
}

/** The form: the same as text, as it is typed. */
export interface Draft {
  kind: string;
  name: string;
  program: string;
  args: string;
  ports: { role: string; port: string }[];
  dotenv: string;
  variables: string;
  stop: string;
  web: string;
}

/** A command line's words, by Windows' own rule: spaces part them unless in quotes, and a
 * backslash counts only before a quote. `null` while a quote isn't closed. */
export function splitWords(text: string): string[] | null {
  const words: string[] = [];
  let word: string | null = null;
  let quoted = false;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (c === "\\") {
      let n = 1;
      while (text[i + n] === "\\") n++;
      const before = text[i + n] === '"';
      word = (word ?? "") + "\\".repeat(before ? n >> 1 : n);
      i += n - 1;
      if (before && n % 2) {
        word += '"';
        i++;
      }
    } else if (c === '"') {
      word ??= "";
      // Twice inside quotes, it is meant as one.
      if (quoted && text[i + 1] === '"') {
        word += '"';
        i++;
      } else quoted = !quoted;
    } else if (!quoted && /[ \t\r\n]/.test(c)) {
      if (word !== null) words.push(word);
      word = null;
    } else word = (word ?? "") + c;
  }
  if (quoted) return null;
  if (word !== null) words.push(word);
  return words;
}

/** The words as a command line that `splitWords` takes apart again. */
export function joinWords(words: string[]): string {
  return words
    .map((w) => (w && !/[ \t\r\n"]/.test(w) ? w : `"${w.replace(/(\\*)"/g, '$1$1\\"').replace(/(\\+)$/, "$1$1")}"`))
    .join(" ");
}

/** `KEY=value` lines, as in a `.env`; the value is what stands after the first `=`. */
export function readPairs(text: string): { pairs: Record<string, string>; wrong?: string } {
  const read = new Map<string, string>();
  let wrong: string | undefined;
  for (const line of text.split("\n").map((l) => l.trim())) {
    if (!line || wrong) continue;
    const at = line.indexOf("=");
    const key = line.slice(0, at).trim();
    if (at < 1 || !/^[A-Za-z_][A-Za-z0-9_]*$/.test(key)) wrong = `"${line}" isn't KEY=value.`;
    else if (read.has(key)) wrong = `${key} is there twice.`;
    else read.set(key, line.slice(at + 1).trim());
  }
  return { pairs: Object.fromEntries(read), wrong };
}

const pairsText = (pairs: Record<string, string>) =>
  Object.entries(pairs)
    .map(([k, v]) => `${k}=${v}`)
    .join("\n");

/** A short name from what the service is called: "NATS Server" is `nats-server`. */
export const kindFrom = (name: string) =>
  name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^[^a-z]+/, "")
    .slice(0, 30)
    .replace(/-+$/, "");

export const isKind = (kind: string) => /^[a-z]([a-z0-9-]{0,28}[a-z0-9])?$/.test(kind);

export const emptyDraft = (kind = ""): Draft => ({ kind, name: "", program: "", args: "", ports: [{ role: "main", port: "" }], dotenv: "", variables: "", stop: "", web: "" });

export const draftOf = (kind: string, d: Definition): Draft => ({
  kind,
  name: d.name,
  program: d.program,
  args: joinWords(d.args),
  ports: d.ports.map(([role, port]) => ({ role, port: String(port) })),
  dotenv: pairsText(d.dotenv),
  variables: pairsText(d.variables),
  stop: d.stop ? joinWords(d.stop) : "",
  web: d.web ?? "",
});

/** Values a line of text can't hold, such as one with a line break: the form would change them. */
export const fitsForm = (d: Definition): boolean => {
  const back = definitionOf(draftOf("x", d), d);
  const same = (a: Record<string, string>, b: Record<string, string>) => JSON.stringify(Object.entries(a).sort()) === JSON.stringify(Object.entries(b).sort());
  return back !== null && JSON.stringify([back.name, back.program, back.args, back.ports, back.stop, back.web]) === JSON.stringify([d.name, d.program, d.args, d.ports, d.stop, d.web]) && same(back.dotenv, d.dotenv) && same(back.variables, d.variables);
};

export type Wrong = Partial<Record<"kind" | "name" | "program" | "args" | "dotenv" | "variables" | "stop", string>> & { ports: (string | undefined)[] };

/** What can be told while typing, by the field it is in. The rest Kiln says when it reads the file. */
export function wrongWith(d: Draft, download: boolean, taken: string[] = []): Wrong {
  const text = (value: string, what: string) => (value.trim() ? undefined : what);
  const quote = (value: string) => (splitWords(value) === null ? "A quote isn't closed." : undefined);
  const roles = d.ports.map((p) => p.role.trim());
  return {
    name: text(d.name, "What it is called."),
    kind: !isKind(d.kind) ? "Small letters, digits and -, beginning with a letter." : taken.includes(d.kind) ? `Kiln has a service called ${d.kind} already.` : undefined,
    program: download || isWhole(d.program.trim()) ? undefined : "The program's whole path, such as D:\\Tools\\nats-server.exe.",
    args: quote(d.args),
    ports: d.ports.map((p, i) => {
      const port = Number(p.port);
      if (!isKind(roles[i])) return "A name in small letters.";
      if (roles.indexOf(roles[i]) !== i) return `${roles[i]} is there twice.`;
      return /^\d+$/.test(p.port.trim()) && port >= 1024 && port <= 65535 ? undefined : "A number from 1024 to 65535.";
    }),
    dotenv: readPairs(d.dotenv).wrong,
    variables: readPairs(d.variables).wrong,
    stop: quote(d.stop) ?? stopFirst(splitWords(d.stop)?.[0]),
  };
}

const isWhole = (path: string) => /^([A-Za-z]:[\\/]|\\\\)/.test(path);
/** Kiln looks for no program by its name alone. */
const stopFirst = (first?: string) => (first === undefined || first === "{program}" || isWhole(first) ? undefined : "It begins with {program}, or with a program's whole path.");

export const isRight = (w: Wrong) => Object.entries(w).every(([field, why]) => (field === "ports" ? (why as (string | undefined)[]).every((p) => !p) : !why));

/** The form as a definition; what it doesn't ask about stays as it was. `null` while a quote isn't closed. */
export function definitionOf(d: Draft, was: Definition | null): Definition | null {
  const [args, stop] = [splitWords(d.args), splitWords(d.stop)];
  if (!args || !stop) return null;
  return {
    name: d.name.trim(),
    version: was?.version ?? null,
    program: d.program.trim(),
    args,
    ports: d.ports.map((p) => [p.role.trim(), Number(p.port)]),
    dotenv: readPairs(d.dotenv).pairs,
    variables: readPairs(d.variables).pairs,
    stop: stop.length ? stop : null,
    web: d.ports.some((p) => p.role.trim() === d.web) ? d.web : null,
    license: was?.license ?? null,
    download: was?.download ?? null,
  };
}

/** Text as TOML: in single quotes where that reads better, as for a Windows path. */
function quote(text: string): string {
  // Half of a pair can't be written.
  const t = text.replace(/[\ud800-\udfff]/gu, "\ufffd");
  if (t.includes("\\") && !/['\u0000-\u001f\u007f]/.test(t)) return `'${t}'`;
  return `"${t.replace(/["\\]/g, "\\$&").replace(/[\u0000-\u001f\u007f]/g, (c) => `\\u${c.charCodeAt(0).toString(16).padStart(4, "0")}`)}"`;
}

/** The file Kiln keeps. */
export function toToml(d: Definition): string {
  const list = (words: string[]) => `[${words.map(quote).join(", ")}]`;
  const table = (name: string, pairs: [string, string | number][]) => (pairs.length ? `\n[${name}]\n${pairs.map(([k, v]) => `${/^[A-Za-z0-9_-]+$/.test(k) ? k : quote(k)} = ${typeof v === "number" ? v : quote(v)}\n`).join("")}` : "");
  const lines = [
    `name = ${quote(d.name)}`,
    d.version !== null && `version = ${quote(d.version)}`,
    `program = ${quote(d.program)}`,
    d.args.length > 0 && `args = ${list(d.args)}`,
    d.stop && `stop = ${list(d.stop)}`,
    d.web !== null && `web = ${quote(d.web)}`,
    d.license !== null && `license = ${quote(d.license)}`,
  ].filter(Boolean);
  const from = d.download;
  return `${lines.join("\n")}\n${table("ports", d.ports)}${table("dotenv", Object.entries(d.dotenv))}${table("variables", Object.entries(d.variables))}${table("download", from ? [["url", from.url], ["sha256", from.sha256], ...(from.folder !== null ? [["folder", from.folder] as [string, string]] : [])] : [])}`;
}

/** Whether the file has words of its own beside the settings, which saving from the form loses. */
export const hasComments = (text: string) => text.replace(/"(?:[^"\\\n]|\\.)*"|'[^'\n]*'/g, "").includes("#");
