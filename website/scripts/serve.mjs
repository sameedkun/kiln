// Serves _site as a web host would, at the address it was built for (KILN_DOCS_BASE).
import { createReadStream, existsSync, statSync } from "node:fs";
import { createServer } from "node:http";
import { extname, join, normalize, sep } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../_site", import.meta.url));
const base = `/${(process.env.KILN_DOCS_BASE ?? "").replace(/^\/+|\/+$/g, "")}/`.replace("//", "/");
const port = Number(process.env.PORT ?? 4180);
const types = { ".html": "text/html; charset=utf-8", ".css": "text/css", ".js": "text/javascript", ".json": "application/json", ".svg": "image/svg+xml", ".png": "image/png", ".woff2": "font/woff2", ".wasm": "application/wasm", ".txt": "text/plain; charset=utf-8" };

createServer((request, response) => {
  const path = decodeURIComponent(new URL(request.url, "http://localhost").pathname);
  let file = normalize(join(root, path.startsWith(base) ? path.slice(base.length) : "none"));
  if (file !== root && !file.startsWith(root + sep)) file = join(root, "none");
  if (existsSync(file) && statSync(file).isDirectory()) file = join(file, "index.html");
  const there = existsSync(file);
  if (!there) file = join(root, "404.html");
  response.writeHead(there ? 200 : 404, { "content-type": types[extname(file)] ?? "application/octet-stream" });
  createReadStream(file).pipe(response);
}).listen(port, "127.0.0.1", () => console.log(`http://127.0.0.1:${port}${base}`));
