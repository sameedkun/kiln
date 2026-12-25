// Writes docs/guides/commands.md from `kiln --help` and the help of every command under it, so
// the page can't say what the program doesn't. Also checks every `kiln …` line in the guides.
//
//   node website/scripts/commands.mjs [--check] [path to kiln.exe]
//
// With --check nothing is written: it fails when the page differs. CI runs that on Windows,
// as the help differs a little between systems. Needs no npm packages.
import { execFile } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

const repo = fileURLToPath(new URL("../../", import.meta.url));
const args = process.argv.slice(2);
const check = args.includes("--check");
const exe = args.find((arg) => !arg.startsWith("--")) ?? `${repo}target/debug/kiln${process.platform === "win32" ? ".exe" : ""}`;
const page = `${repo}docs/guides/commands.md`;

// Where a command is on the page. One that isn't named here is under "Other commands".
const topics = [
  ["Sites", "link unlink park unpark proxy unproxy sites domain group new init import code editor"],
  ["HTTPS, names and the web server", "secure unsecure ca dns hosts web"],
  ["PHP and Node", "php node isolate unisolate which composer shims path run test tinker"],
  ["Services and databases", "service services db env tool migrate"],
  ["Git and AI assistants", "git mcp"],
  ["Sharing", "share"],
  ["Seeing what happens", "doctor requests logs footprint"],
  ["Kiln itself", "setup settings config updates app daemon history undo plan cache state shutdown uninstall"],
].map(([title, names]) => ({ title, names: names.split(" ") }));

// A few at a time: starting some hundred programs one after another takes a while on Windows.
let free = 8;
const waiting = [];
async function help(path) {
  if (free) free--;
  else await new Promise((go) => { waiting.push(go); });
  try {
    const { stdout } = await promisify(execFile)(exe, [...path, "--help"], { encoding: "utf8", maxBuffer: 1 << 24 });
    return stdout.replace(/\r/g, "").replace(/kiln\.exe/g, "kiln");
  } catch (error) {
    console.error(`${exe} ${path.join(" ")} --help didn't run: ${error.message}\nBuild it first: cargo build -p kiln-cli --bin kiln`);
    process.exit(2);
  } finally {
    if (waiting.length) waiting.shift()();
    else free++;
  }
}

/** The entries of a section: a name in the first column, its text beside or under it. */
function entries(text) {
  const found = [];
  for (const line of text.split("\n").map((l) => l.trimEnd())) {
    const start = /^ {2,6}(\S(?:.*?\S)?)(?: {2,}(\S.*))?$/.exec(line);
    if (start && !/^ {8}/.test(line)) found.push({ name: start[1], text: start[2] ? [start[2]] : [] });
    else if (line.trim()) found.at(-1).text.push(line.trim());
  }
  return found.map(({ name, text }) => ({ name, text: text.join(" ") }));
}

async function read(path) {
  const text = await help(path);
  const usage = text.search(/^Usage: /m);
  const sections = {};
  for (const [, title, body] of text.slice(usage).matchAll(/^(Commands|Arguments|Options):\n([\s\S]*?)(?=\n^\S|(?![\s\S]))/gm)) sections[title] = entries(body);
  const command = {
    path,
    about: text.slice(0, usage).trim(),
    usage: /^Usage: (.*(?:\n {7}.*)*)/m.exec(text)[1].replace(/\n +/g, "\n"),
    arguments: sections.Arguments ?? [],
    options: sections.Options ?? [],
    commands: [],
  };
  command.commands = await Promise.all((sections.Commands ?? []).filter(({ name }) => name !== "help").map(({ name }) => read([...path, name])));
  return command;
}

const root = await read([]);
const everywhere = new Set(["--json", "--confirmed", "-h, --help", "-V, --version"]);

/** Help text as Markdown: without the decision records it names, and safe on GitHub too. */
function prose(text) {
  return text
    .replace(/ ?\(([^()]*)\)/g, (whole, inner) => {
      if (!/ADR \d{4}/.test(inner)) return whole;
      const rest = inner.split(/[;,] */).filter((part) => !/^ADR \d{4}/.test(part));
      return rest.length ? ` (${rest.join(", ")})` : "";
    })
    .split(/(`[^`]*`)/)
    .map((part) => (part.startsWith("`") && part.endsWith("`") && part.length > 1 ? part : part.replace(/[<*_[\]]/g, "\\$&")))
    .join("")
    .replace(/\s+\n/g, "\n")
    .trim();
}
const item = ({ name, text }) => `- \`${name}\`: ${prose(text).replace(/\n+/g, " ")}`;
const sentence = (text) => (/[.!?:]$/.test(text) ? text : `${text}.`);

function section(command, level) {
  const name = `kiln ${command.path.join(" ")}`;
  const lines = [`${"#".repeat(level)} \`${name}\``, "", sentence(prose(command.about)), ""];
  const own = command.options.filter(({ name }) => !everywhere.has(name));
  // A command that only holds others isn't run by itself.
  if (!command.commands.length || own.length || command.arguments.length || !/<COMMAND>/.test(command.usage)) {
    lines.push("```text", command.usage, "```", "");
  }
  // An argument without help says it by its name.
  const rows = [...command.arguments, ...own].filter(({ text }) => text);
  if (rows.length) lines.push(...rows.map(item), "");
  for (const sub of command.commands) lines.push(...section(sub, 4));
  return lines;
}

const placed = new Set(topics.flatMap(({ names }) => names));
const other = root.commands.map(({ path }) => path[0]).filter((name) => !placed.has(name));
if (other.length) topics.push({ title: "Other commands", names: other });

const global = root.options.filter(({ name }) => everywhere.has(name));
const lines = [
  "# Commands",
  "",
  "Every command of `kiln`, from the program's own help. `kiln <command> --help` shows the same in a",
  "terminal. In a line that shows how a command is written, `<NAME>` is something you fill in, and",
  "`[NAME]` may be left out.",
  "",
  "This page is written by `website/scripts/commands.mjs`: change the help text in the code, not here.",
  "",
  "These work with every command:",
  "",
  ...global.map(item),
  "",
];
for (const { title, names } of topics) {
  const commands = names.map((name) => root.commands.find(({ path }) => path[0] === name)).filter(Boolean);
  if (commands.length) lines.push(`## ${title}`, "", ...commands.flatMap((command) => section(command, 3)));
}
const written = `${lines.join("\n").replace(/\n{3,}/g, "\n\n").trimEnd()}\n`;

// The guides' own commands: each must be one Kiln has, with options it has.
const wrong = [];
function options(command) {
  return new Set([...command.options, ...root.options].flatMap(({ name }) => name.match(/--?[a-zA-Z][\w-]*/g) ?? []));
}
function checkLine(line, where, whole) {
  // What comes after a pipe is another program.
  const words = line.split(" | ")[0].match(/'[^']*'|"[^"]*"|\S+/g).slice(1);
  let command = root;
  while (words.length) {
    const next = command.commands.find(({ path }) => path.at(-1) === words[0]);
    if (!next) break;
    command = next;
    words.shift();
  }
  const name = `kiln ${command.path.join(" ")}`.trim();
  if (/<COMMAND>/.test(command.usage) && !command.arguments.length && words.length && !words[0].startsWith("-")) return wrong.push(`${where}: ${name} has no command “${words[0]}”`);
  const known = options(command);
  // What follows is given to another program: kiln run, kiln share's and the like.
  const passes = /\.\.\./.test(command.usage);
  for (const word of words) {
    if (word === "--") break;
    if (/^--?[a-zA-Z]/.test(word) && !known.has(word.split("=")[0]) && !passes) wrong.push(`${where}: ${name} has no ${word}`);
  }
  if (whole && !passes && command !== root) {
    let given = 0;
    for (let i = 0; i < words.length; i++) {
      if (!words[i].startsWith("-")) { given++; continue; }
      const option = command.options.find(({ name }) => (name.match(/--?[a-zA-Z][\w-]*/g) ?? []).includes(words[i].split("=")[0]));
      if (option && /[<[]/.test(option.name) && !words[i].includes("=")) i++;
    }
    const most = command.arguments.length;
    const least = command.arguments.filter(({ name }) => name.startsWith("<")).length;
    if (given > most || given < least) wrong.push(`${where}: ${name} takes ${least === most ? most : `${least} to ${most}`} words, not ${given}`);
  }
  return undefined;
}
const guides = [...readdirSync(`${repo}docs/guides`).filter((name) => name.endsWith(".md") && name !== "commands.md").map((name) => `docs/guides/${name}`), "README.md"];
let checked = 0;
for (const guide of guides) {
  let fenced = false;
  readFileSync(`${repo}${guide}`, "utf8").split(/\r?\n/).forEach((line, i) => {
    if (/^\s*```/.test(line)) { fenced = !fenced; return; }
    const said = fenced ? [/^\s*(kiln(?: .*)?)$/.exec(line)?.[1]] : [...line.matchAll(/`(kiln [^`]+)`/g)].map((m) => m[1]);
    for (const text of said.filter(Boolean)) {
      if (/[<…]/.test(text)) continue; // a pattern, not a command to run
      checked++;
      checkLine(text.replace(/\s+#.*$/, ""), `${guide}:${i + 1}`, fenced);
    }
  });
}

if (check) {
  const there = existsSync(page) ? readFileSync(page, "utf8").replace(/\r/g, "") : "";
  if (there !== written) {
    const [a, b] = [there.split("\n"), written.split("\n")];
    const at = b.findIndex((line, i) => line !== a[i]);
    wrong.push(`docs/guides/commands.md isn't what kiln --help says (line ${at + 1}). Write it again and commit it:\n  node website/scripts/commands.mjs <path to kiln.exe>\n  there: ${a[at]}\n  now:   ${b[at]}`);
  }
} else {
  writeFileSync(page, written);
}
if (wrong.length) {
  console.error(wrong.join("\n"));
  process.exit(1);
}
const count = (command) => command.commands.reduce((sum, sub) => sum + 1 + count(sub), 0);
console.log(`docs/guides/commands.md: ${count(root)} commands${check ? ", as kiln --help says" : " written"}; ${checked} commands in the guides checked`);
