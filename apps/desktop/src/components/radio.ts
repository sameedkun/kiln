import type { KeyboardEvent } from "react";

/**
 * The arrow keys of a radio group (the ARIA pattern): they move to the next choice and take it,
 * round the ends. On the group; each radio has `tabIndex` 0 only if it is the chosen one, or
 * the first while none is.
 */
export function radioKeys(e: KeyboardEvent<HTMLElement>) {
  const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
  if (!step && e.key !== "Home" && e.key !== "End") return;
  const all = [...e.currentTarget.querySelectorAll<HTMLButtonElement>('[role="radio"]:not(:disabled)')];
  const at = all.indexOf(document.activeElement as HTMLButtonElement);
  if (at < 0) return;
  e.preventDefault();
  const to = e.key === "Home" ? 0 : e.key === "End" ? all.length - 1 : (at + step! + all.length) % all.length;
  all[to].focus();
  all[to].click();
}
