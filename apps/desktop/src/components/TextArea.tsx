import { useId, type TextareaHTMLAttributes } from "react";

/** A labelled field of several lines, in the look of `TextField`: for commands and settings. */
export function TextArea({ label, hint, error, className = "", rows = 2, ...rest }: TextareaHTMLAttributes<HTMLTextAreaElement> & { label: string; hint?: string; error?: string }) {
  const id = useId();
  const described = [hint && !error && `${id}-h`, error && `${id}-e`].filter(Boolean).join(" ") || undefined;
  return (
    <div className={`flex flex-col gap-1.5 ${className}`}>
      <label htmlFor={id} className="text-[13px] font-medium">
        {label}
      </label>
      <textarea
        id={id}
        rows={rows}
        spellCheck={false}
        aria-invalid={error ? true : undefined}
        aria-describedby={described}
        className={`min-h-8 w-full resize-y rounded-control border bg-[color-mix(in_srgb,var(--bg)_60%,white)] px-2.5 py-1.5 font-mono text-[13px] leading-[18px] text-text outline-none placeholder:text-text-3 focus:border-ember focus:shadow-[0_0_0_3px_var(--ember-soft)] dark:bg-hover ${
          error ? "border-bad" : "border-line-strong"
        }`}
        {...rest}
      />
      {hint && !error && (
        <p id={`${id}-h`} className="m-0 text-xs text-text-2">
          {hint}
        </p>
      )}
      {error && (
        <p id={`${id}-e`} className="m-0 text-xs text-bad">
          {error}
        </p>
      )}
    </div>
  );
}
