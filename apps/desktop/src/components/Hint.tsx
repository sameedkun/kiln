import { hintPieces } from "../app/words";

/** What to do about a finding: what is typed in the code font, the rest in words. */
export function Hint({ fix }: { fix: string }) {
  return (
    <span className="mt-1 block text-xs text-text-2">
      Fix:{" "}
      {hintPieces(fix).map((p, i) =>
        p.code ? (
          <code key={i} className="font-mono text-xs text-text">
            {p.text}
          </code>
        ) : (
          <span key={i}>{p.text}</span>
        ),
      )}
    </span>
  );
}
