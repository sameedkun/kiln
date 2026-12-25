import { radioKeys } from "./radio";

// A row of filters where one is chosen, such as the levels of a log.
export function Chips<T extends string>({ label, options, value, onChange }: { label: string; options: { id: T; label: string; count?: number }[]; value: T; onChange: (id: T) => void }) {
  // One stop for Tab: the chosen one, or the first while what is chosen isn't here.
  const stop = options.some((o) => o.id === value) ? value : options[0]?.id;
  return (
    <div role="radiogroup" aria-label={label} onKeyDown={radioKeys} className="flex flex-wrap gap-1.5">
      {options.map((o) => {
        const on = o.id === value;
        return (
          <button
            key={o.id}
            type="button"
            role="radio"
            aria-checked={on}
            tabIndex={o.id === stop ? 0 : -1}
            onClick={() => onChange(o.id)}
            className={`h-7 rounded-full border px-3 text-[12.5px] font-medium ${
              on ? "border-transparent bg-ink text-on-ink forced-colors:border-[Highlight]" : "border-line-strong text-text-2 hover:bg-hover hover:text-text"
            }`}
          >
            {o.label}
            {o.count !== undefined && <span className={`figures ml-1.5 font-normal ${on ? "opacity-70" : "text-text-3"}`}>{o.count}</span>}
          </button>
        );
      })}
    </div>
  );
}
