import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";

/**
 * Why axe may leave a contrast check unfinished: it can't see through layers, or the text is
 * a single character (a count), or an empty field showing its placeholder. All are measured from the design values instead.
 */
const layered = new Set(["bgOverlap", "bgGradient", "bgImage", "bgFilter", "pseudoContent", "elmPartiallyObscured", "elmPartiallyObscuring", "nonBmp", "shortTextContent", "emptyValue"]);

/** What axe finds on a page, and the contrast checks it left unfinished for no known reason. */
export async function scan(page: Page) {
  const result = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21aa", "wcag22aa"]).analyze();
  const unexplained = result.incomplete
    .filter((rule) => rule.id === "color-contrast")
    .flatMap((rule) => rule.nodes)
    .filter((node) => !node.any.some((check) => layered.has((check.data as { messageKey?: string } | null)?.messageKey ?? "")))
    .map((node) => `${node.target.join(" ")}: ${node.any.map((c) => c.message).join("; ")}`);
  return { violations: result.violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(", ")}`), unexplained };
}
