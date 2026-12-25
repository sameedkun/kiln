// Checks the built site, without going online: every link and picture leads somewhere (also the
// part after #), links to Kiln's own files on GitHub name files that exist here, and nothing a
// page loads comes from another host. Other sites' addresses aren't asked.
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { join, relative, sep } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../_site", import.meta.url));
const repo = fileURLToPath(new URL("../../", import.meta.url));
const base = `/${(process.env.KILN_DOCS_BASE ?? "").replace(/^\/+|\/+$/g, "")}/`.replace("//", "/");
const github = "https://github.com/sameedkun/kiln/";
const files = readdirSync(root, { recursive: true }).map((name) => join(root, name)).filter((path) => statSync(path).isFile());
const pages = new Map(files.filter((path) => path.endsWith(".html")).map((path) => [path, readFileSync(path, "utf8")]));
const ids = new Map([...pages].map(([path, html]) => [path, new Set([...html.matchAll(/\sid="([^"]+)"/g)].map((m) => m[1]))]));
const wrong = [];
let links = 0;

for (const [path, html] of pages) {
  const at = relative(root, path).split(sep).join("/");
  const double = [...html.matchAll(/\sid="([^"]+)"/g)].map((m) => m[1]).filter((id, i, list) => list.indexOf(id) !== i);
  if (double.length) wrong.push(`${at}: the id ${double[0]} is there twice`);
  for (const [, tag, rest] of html.matchAll(/<([a-z]+)\s([^>]*)>/g)) {
    for (const [, name, raw] of rest.matchAll(/(?:^|\s)(href|src|srcset)="([^"]*)"/g)) {
      links++;
      const url = raw.replace(/&amp;/g, "&");
      if (/^(https?:)?\/\//.test(url)) {
        if (tag !== "a") wrong.push(`${at}: <${tag}> loads ${url} from another host`);
        const file = /^(?:blob|edit)\/main\/([^#]+)/.exec(url.startsWith(github) ? url.slice(github.length) : "")?.[1];
        if (file && !existsSync(join(repo, file))) wrong.push(`${at}: ${file} isn't in the repository`);
        continue;
      }
      const [to, anchor] = url.split("#");
      if (to && !to.startsWith(base)) { wrong.push(`${at}: ${name}="${url}" is outside ${base}`); continue; }
      let target = to ? join(root, decodeURIComponent(to.slice(base.length))) : path;
      if (existsSync(target) && statSync(target).isDirectory()) target = join(target, "index.html");
      if (!existsSync(target)) wrong.push(`${at}: ${url} leads nowhere`);
      else if (anchor && !ids.get(target)?.has(decodeURIComponent(anchor))) wrong.push(`${at}: ${url} has no such heading`);
    }
  }
}
for (const path of files.filter((path) => path.endsWith(".css"))) {
  for (const [, url] of readFileSync(path, "utf8").matchAll(/(?:url\(|@import)\s*["']?((?:https?:)?\/\/[^"')\s]+)/g)) wrong.push(`${relative(root, path)}: loads ${url}`);
}
if (wrong.length) {
  console.error(wrong.join("\n"));
  process.exit(1);
}
console.log(`${pages.size} pages, ${links} links and pictures: all lead somewhere, and nothing is loaded from another host`);
