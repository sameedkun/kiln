import type { ReactNode } from "react";

// One of several things to choose, on the browser's own checkbox: the keyboard, screen readers
// and high contrast come with it. A setting that is on or off is a Switch.
export function Checkbox({ checked, mixed, onChange, disabled, children }: { checked: boolean; /** Some of what it stands for. */ mixed?: boolean; onChange: (checked: boolean) => void; disabled?: boolean; children: ReactNode }) {
  return (
    <label className={`inline-flex min-w-0 items-center gap-2.5 ${disabled ? "opacity-40" : ""}`}>
      <input
        type="checkbox"
        checked={checked}
        disabled={disabled}
        ref={(input) => {
          if (input) input.indeterminate = Boolean(mixed) && !checked;
        }}
        onChange={(e) => onChange(e.target.checked)}
        className="m-0 size-4 shrink-0 accent-[var(--ink)]"
      />
      <span title={typeof children === "string" ? children : undefined} className="min-w-0 truncate">
        {children}
      </span>
    </label>
  );
}
