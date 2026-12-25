// A small bar chart, such as requests by hour. One neutral colour, and red for the part of a
// bar that failed: never the whole bar for one failure. Every bar is labelled with its count
// for screen readers and on hover; an empty one shows nothing above the baseline.
export function BarChart({ label, bars }: { label: string; bars: { label: string; value: number; bad?: number; tone?: "slow" | "bad"; title?: string }[] }) {
  const max = Math.max(1, ...bars.map((b) => b.value));
  return (
    <figure className="m-0">
      <figcaption className="figures mb-3 text-xs text-text-2">{label}</figcaption>
      <ul className="m-0 flex h-28 list-none items-end gap-1.5 p-0">
        {bars.map((b, i) => (
          <li key={i} className="flex h-full min-w-0 flex-1 flex-col items-center gap-1" title={b.title ?? `${b.label}: ${b.value}`}>
            <span className="sr-only">
              {b.title ?? `${b.label}: ${b.value}`}
            </span>
            {/* The bars share one baseline: each label keeps its line, also where it's empty. */}
            <span aria-hidden="true" className="flex min-h-0 w-full flex-1 items-end border-b border-line-strong">
              {b.value > 0 && (
                <span className="flex min-h-[3px] w-full flex-col justify-end gap-px overflow-hidden rounded-t-[3px]" style={{ height: `${(b.value / max) * 100}%` }}>
                  <span className={`min-h-0 flex-1 forced-colors:bg-[CanvasText] ${b.tone === "bad" ? "bg-bad" : b.tone === "slow" ? "bg-warn" : "bg-text-3"}`} />
                  {/* At least two pixels, or one failure among a hundred requests couldn't be seen. */}
                  {!!b.bad && <span data-bad="" className="min-h-[2px] shrink-0 bg-bad forced-colors:bg-[Highlight]" style={{ height: `${(b.bad / b.value) * 100}%` }} />}
                </span>
              )}
            </span>
            <span aria-hidden="true" className="figures h-4 whitespace-nowrap text-[11px] leading-4 text-text-3">
              {b.label}
            </span>
          </li>
        ))}
      </ul>
    </figure>
  );
}
