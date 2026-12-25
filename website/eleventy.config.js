// Kiln's documentation site (ADR 0104). The pages are the Markdown files in docs/guides, read
// where they are: nothing is copied into website/.
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { basename, posix, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import MarkdownIt from "markdown-it";
import nav from "./nav.js";

const here = fileURLToPath(new URL(".", import.meta.url));
const repo = resolve(here, "..");
const github = "https://github.com/sameedkun/kiln";
/** Where the site is served from: "/" or, on GitHub Pages without a domain, "/kiln/". */
const base = `/${(process.env.KILN_DOCS_BASE ?? "").replace(/^\/+|\/+$/g, "")}/`.replace("//", "/");

/** GitHub's ids for headings, so a link to one works there and here. */
function slug(text) {
  return text.trim().toLowerCase().replace(/[^\p{L}\p{N}\s_-]/gu, "").replace(/\s/g, "-");
}

/** Every guide: where its file is in the repository, and its address on the site. */
function guides() {
  const listed = nav.map(({ title, pages }) => ({
    title,
    pages: pages.map(([file, name]) => ({ file: posix.normalize(`docs/guides/${file}.md`), slug: basename(file).toLowerCase(), name })),
  }));
  const known = new Set(listed.flatMap((group) => group.pages.map((page) => page.file)));
  const more = readdirSync(resolve(repo, "docs/guides"))
    .filter((file) => file.endsWith(".md") && !known.has(`docs/guides/${file}`))
    .map((file) => ({ file: `docs/guides/${file}`, slug: file.slice(0, -3), name: null }));
  if (more.length) {
    console.warn(`Not in website/nav.js, so listed under "More": ${more.map((page) => page.file).join(", ")}`);
    listed.push({ title: "More", pages: more });
  }
  for (const page of listed.flatMap((group) => group.pages)) {
    if (!existsSync(resolve(repo, page.file))) throw new Error(`website/nav.js names ${page.file}, which isn't there`);
    page.text = readFileSync(resolve(repo, page.file), "utf8");
    page.title = /^# (.+)$/m.exec(page.text)?.[1];
    if (!page.title) throw new Error(`${page.file} has no "# title"`);
    page.name ??= page.title;
    page.url = `${base}${page.slug}/`;
  }
  return listed;
}

const groups = guides();
const pages = groups.flatMap((group) => group.pages);
const byFile = new Map(pages.map((page) => [page.file, page]));

/** A link as a guide writes it, relative to its file, as an address on the site or on GitHub. */
function address(href, from) {
  if (/^[a-z]+:|^#/i.test(href)) return href;
  const [path, anchor] = href.split("#");
  const target = posix.normalize(posix.join(posix.dirname(from), path)).replace(/\/$/, "");
  if (target.startsWith("..") || !existsSync(resolve(repo, target))) throw new Error(`${from} links to ${href}, which isn't there`);
  const page = byFile.get(target);
  const url = page ? page.url : `${github}/blob/main/${target}`;
  return anchor ? `${url}#${anchor}` : url;
}

/** A PNG's size, so the page doesn't move when the picture arrives. */
function pngSize(file) {
  const bytes = readFileSync(file);
  return { width: bytes.readUInt32BE(16), height: bytes.readUInt32BE(20) };
}

function picture(name, alt, { eager = false } = {}) {
  const shown = (file, extra) => {
    const path = resolve(repo, "docs/images", file);
    if (!existsSync(path)) throw new Error(`docs/images/${file} isn't there`);
    const { width, height } = pngSize(path);
    return `<img src="${base}images/${file}" alt="${alt}" width="${width}" height="${height}"${eager ? "" : ' loading="lazy"'}${extra}>`;
  };
  // A picture with a light version follows the page's theme. The one that is hidden isn't loaded.
  const light = name.replace(/\.png$/, "-light.png");
  if (!existsSync(resolve(repo, "docs/images", light))) return shown(name, "");
  return shown(name, ' class="in-dark"') + shown(light, ' class="in-light"');
}

function markdown() {
  const md = new MarkdownIt({ html: false, linkify: false, typographer: false });
  const { rules } = md.renderer;

  // Ids and links to headings, and the list of them for "On this page".
  md.core.ruler.push("kiln_headings", (state) => {
    const used = new Map();
    state.env.headings = [];
    state.tokens.forEach((token, i) => {
      if (token.type !== "heading_open") return;
      const text = state.tokens[i + 1].children.filter((t) => t.type === "text" || t.type === "code_inline").map((t) => t.content).join("");
      let id = slug(text);
      const times = used.get(id) ?? 0;
      used.set(id, times + 1);
      if (times) id += `-${times}`;
      token.attrSet("id", id);
      state.env.headings.push({ level: Number(token.tag.slice(1)), text, id });
    });
  });
  rules.heading_close = (tokens, i) => {
    const open = tokens[i - 2];
    const id = open.attrGet("id");
    if (open.tag === "h1") return "</h1>\n";
    return ` <a class="anchor" href="#${id}" aria-label="Link to “${md.utils.escapeHtml(tokens[i - 1].content.replace(/`/g, ""))}”" data-pagefind-ignore>#</a></${open.tag}>\n`;
  };

  rules.link_open = (tokens, i, options, env, self) => {
    tokens[i].attrSet("href", address(tokens[i].attrGet("href"), env.guide.file));
    return self.renderToken(tokens, i, options);
  };
  rules.image = (tokens, i, options, env) => {
    const src = posix.normalize(posix.join(posix.dirname(env.guide.file), tokens[i].attrGet("src")));
    if (!src.startsWith("docs/images/")) throw new Error(`${env.guide.file}: pictures come from docs/images, not ${src}`);
    return picture(src.slice("docs/images/".length), md.utils.escapeHtml(tokens[i].content));
  };

  rules.table_open = () => '<div class="scrolls"><table>\n';
  rules.table_close = () => "</table></div>\n";
  rules.fence = (tokens, i) => {
    const language = md.utils.escapeHtml(tokens[i].info.trim());
    return `<div class="code"${language ? ` data-language="${language}"` : ""}><pre class="scrolls"><code>${md.utils.escapeHtml(tokens[i].content)}</code></pre></div>\n`;
  };
  return md;
}

export default function (eleventy) {
  const md = markdown();
  pages.forEach((page, i) => {
    const intro = /^# .+\n+((?:[^\n#|>`!-][^\n]*\n)+)/m.exec(page.text)?.[1] ?? "";
    const env = { guide: page };
    const html = md.render(page.text, env);
    eleventy.addTemplate(`${page.slug}.html`, html, {
      layout: "guide.njk",
      permalink: `/${page.slug}/index.html`,
      title: page.title,
      description: intro.replace(/\[([^\]]+)\]\([^)]*\)/g, "$1").replace(/[*`]/g, "").replace(/\s+/g, " ").trim().slice(0, 200),
      guide: {
        ...page,
        previous: pages[i - 1],
        next: pages[i + 1],
        headings: env.headings.filter((h) => h.level === 2 || h.level === 3),
        edit: `${github}/edit/main/${page.file}`,
      },
      templateEngineOverride: "html",
    });
  });

  eleventy.addGlobalData("site", { groups, base, github });
  eleventy.addShortcode("picture", (name, alt) => picture(name, alt, { eager: true }));

  eleventy.addPassthroughCopy({
    "src/assets": "assets",
    "../docs/images": "images",
    // The app's colours, from the app (ADR 0051 §10).
    "../apps/desktop/src/styles/tokens.css": "assets/tokens.css",
    "../apps/desktop/src-tauri/icons/source/app.svg": "assets/kiln.svg",
    "node_modules/@fontsource-variable/inter/files/inter-latin-wght-normal.woff2": "assets/fonts/inter.woff2",
    "node_modules/@fontsource/cascadia-mono/files/cascadia-mono-latin-400-normal.woff2": "assets/fonts/cascadia-mono.woff2",
    "node_modules/@fontsource-variable/inter/LICENSE": "assets/fonts/inter-LICENSE.txt",
    "node_modules/@fontsource/cascadia-mono/LICENSE": "assets/fonts/cascadia-mono-LICENSE.txt",
  });
  eleventy.addWatchTarget("../docs/guides", { resetConfig: true });

  return { dir: { input: "src", output: "_site" }, pathPrefix: base, markdownTemplateEngine: false, htmlTemplateEngine: "njk" };
}
