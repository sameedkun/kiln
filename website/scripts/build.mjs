// Builds the site into _site: the pages, then the search index over them. Nothing goes online.
import { rmSync } from "node:fs";
import { fileURLToPath } from "node:url";
import Eleventy from "@11ty/eleventy";
import { createIndex, close } from "pagefind";

process.chdir(fileURLToPath(new URL("..", import.meta.url)));
rmSync("_site", { recursive: true, force: true });
const eleventy = new Eleventy("src", "_site", { quietMode: true, configPath: "eleventy.config.js" });
await eleventy.write();

const said = [];
const { index, errors } = await createIndex({});
said.push(...errors);
const added = await index.addDirectory({ path: "_site" });
said.push(...added.errors);
const written = await index.writeFiles({ outputPath: "_site/pagefind" });
said.push(...written.errors);
await close();
if (said.length) {
  console.error(said.join("\n"));
  process.exit(1);
}
console.log(`website/_site: ${added.page_count} pages searchable`);
