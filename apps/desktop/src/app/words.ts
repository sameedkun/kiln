// How the app writes a time, a duration and a finding, in one place.

/** Milliseconds as people read them: `37.1 ms`, `412 ms`, and seconds from ten of them on: `22.8 s`. */
export function duration(ms: number): string {
  if (ms >= 10_000) return `${(ms / 1000).toFixed(1)} s`;
  return `${ms >= 100 ? Math.round(ms) : Math.round(ms * 10) / 10} ms`;
}

/** The time in a file's name, on this PC's clock: `20261115-093000`, which Kiln writes in UTC. */
export function stampTime(stamp: string): string | null {
  const m = /^(\d{4})(\d{2})(\d{2})-(\d{2})(\d{2})(\d{2})/.exec(stamp);
  if (!m) return null;
  const d = new Date(Date.UTC(+m[1], +m[2] - 1, +m[3], +m[4], +m[5], +m[6]));
  const two = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())} ${two(d.getHours())}:${two(d.getMinutes())}:${two(d.getSeconds())}`;
}

// Words that start a finding and are written small wherever they stand.
const small = ["kiln", "php", "node", "npm", "curl", "certutil", "git", "composer"];

/** A finding as a sentence of its own. A name keeps its letters: `mysql-9.7`, `shop.test`, `php.ini`. */
export function sentence(text: string): string {
  const word = /^[a-z]+(?=[\s,:])/.exec(text)?.[0];
  return word && !small.includes(word) ? text[0].toUpperCase() + text.slice(1) : text;
}

/** What a hint says in words and what is typed: `kiln web start  (issues it)`, "add them to .env", "run `kiln isolate 8.4`". */
export function hintPieces(fix: string): { text: string; code: boolean }[] {
  if (/^(kiln|sudo|composer|npm|php|git) /.test(fix)) {
    const note = fix.indexOf("  (");
    return note < 0 ? [{ text: fix, code: true }] : [{ text: fix.slice(0, note), code: true }, { text: fix.slice(note + 1), code: false }];
  }
  return sentence(fix)
    .split("`")
    .map((text, i) => ({ text, code: i % 2 === 1 }))
    .filter((p) => p.text);
}
