// What a page does beyond being read: theme, copy buttons, the page list on a phone, search.
// Everything here is extra: without scripts the pages, links and sidebar still work.
const base = document.body.dataset.base;
const root = document.documentElement;
const all = (selector, from = document) => [...from.querySelectorAll(selector)];

const themeButton = document.querySelector("[data-theme-switch]");
const themeName = document.querySelector("[data-theme-name]");
function nameTheme() { themeName.textContent = root.dataset.theme === "dark" ? "Use the light theme" : "Use the dark theme"; }
themeButton.hidden = false;
nameTheme();
themeButton.addEventListener("click", () => window.kilnTheme(root.dataset.theme === "dark" ? "light" : "dark"));
new MutationObserver(nameTheme).observe(root, { attributeFilter: ["data-theme"] });

// Commands and files to copy. Not what a program prints.
for (const block of all(".code:not([data-language=text])")) {
  const button = document.createElement("button");
  button.type = "button";
  button.className = "copy";
  button.textContent = "Copy";
  button.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(block.querySelector("code").textContent.trimEnd());
      button.textContent = "Copied";
    } catch {
      getSelection().selectAllChildren(block.querySelector("code"));
      button.textContent = "Selected";
    }
    setTimeout(() => { button.textContent = "Copy"; }, 1600);
  });
  button.setAttribute("aria-live", "polite");
  block.append(button);
}

// A wide table or line scrolls by itself: then it can be reached by keyboard.
const widths = new ResizeObserver((entries) => {
  for (const { target } of entries) {
    if (target.scrollWidth > target.clientWidth) target.tabIndex = 0;
    else target.removeAttribute("tabindex");
  }
});
for (const box of all(".scrolls")) widths.observe(box);

const menu = document.querySelector("[data-menu]");
if (menu) {
  const pages = document.getElementById("pages");
  const open = (yes) => {
    menu.setAttribute("aria-expanded", String(yes));
    root.toggleAttribute("data-pages-open", yes);
  };
  menu.hidden = false;
  menu.addEventListener("click", () => open(menu.getAttribute("aria-expanded") !== "true"));
  addEventListener("keydown", (event) => {
    if (event.key !== "Escape" || !root.hasAttribute("data-pages-open")) return;
    open(false);
    menu.focus();
  });
  document.getElementById("content").addEventListener("click", () => open(false));
  // The sidebar scrolls by itself: bring the page we're on into view, without moving the page.
  const here = pages.querySelector("[aria-current]");
  if (here && here.offsetTop > pages.clientHeight - 80) pages.scrollTop = here.offsetTop - pages.clientHeight / 2;
}

const dialog = document.querySelector("[data-search-dialog]");
const input = dialog.querySelector("input");
const says = dialog.querySelector(".search-says");
const found = dialog.querySelector(".search-found");
const opener = document.querySelector("[data-search]");
let engine;

async function openSearch() {
  if (dialog.open) return;
  dialog.showModal();
  input.select();
  try {
    engine ??= import(`${base}pagefind/pagefind.js`).then(async (pagefind) => { await pagefind.init(); return pagefind; });
    await engine;
  } catch {
    engine = undefined;
    says.textContent = "Search couldn't be loaded. The list of pages has them all.";
  }
}

let turn = 0;
async function search() {
  const mine = ++turn;
  const text = input.value.trim();
  if (!text) { found.replaceChildren(); says.textContent = ""; return; }
  const pagefind = await engine;
  if (!pagefind) return;
  const { results } = await pagefind.search(text);
  const pages = await Promise.all(results.slice(0, 8).map((result) => result.data()));
  if (mine !== turn) return;
  // The best places in each page: a heading when one matches, not only the page.
  const worth = (part) => (part.weighted_locations ?? []).reduce((sum, { balanced_score: score }) => sum + score, 0);
  const best = (page) => (page.sub_results.length ? page.sub_results.toSorted((a, b) => worth(b) - worth(a)).slice(0, 3) : [page]);
  const places = pages.flatMap((page) => best(page).map((part) => ({
    url: part.url, page: page.meta.title, title: part.title ?? page.meta.title, excerpt: part.excerpt,
  })));
  found.replaceChildren(...places.map((place) => {
    const item = document.createElement("li");
    const link = document.createElement("a");
    link.href = place.url;
    const title = document.createElement("strong");
    title.textContent = place.title.replace(/\s*#$/, "");
    const where = document.createElement("span");
    where.textContent = place.title === place.page ? "" : place.page;
    const excerpt = document.createElement("p");
    // Pagefind marks the words with <mark>, and escapes the rest.
    excerpt.innerHTML = place.excerpt;
    link.append(title, where, excerpt);
    item.append(link);
    return item;
  }));
  says.textContent = places.length ? `${places.length} ${places.length === 1 ? "place" : "places"}` : `Nothing about “${text}”. Try another word.`;
}

let wait;
input.addEventListener("input", () => { clearTimeout(wait); wait = setTimeout(search, 120); });
dialog.addEventListener("keydown", (event) => {
  const links = all("a", found);
  const at = links.indexOf(document.activeElement);
  if (event.key === "ArrowDown" && links.length) links[Math.min(at + 1, links.length - 1)].focus();
  else if (event.key === "ArrowUp" && at >= 0) (at ? links[at - 1] : input).focus();
  // By itself, Escape would first only empty the field.
  else if (event.key === "Escape") dialog.close();
  else if (event.key === "Enter" && document.activeElement === input) links[0]?.click();
  else return;
  event.preventDefault();
});
found.addEventListener("click", (event) => { if (event.target.closest("a")) dialog.close(); });
dialog.addEventListener("click", (event) => { if (event.target === dialog) dialog.close(); });
opener.hidden = false;
opener.addEventListener("click", openSearch);
addEventListener("keydown", (event) => {
  if (event.key.toLowerCase() === "k" && (event.ctrlKey || event.metaKey) && !event.shiftKey && !event.altKey) {
    event.preventDefault();
    openSearch();
  }
});
