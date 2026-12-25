import type { ReactNode } from "react";

// A tag keeps its own width, also as a grid or flex item (the third run's point 7).
export function Tag({ children }: { children: ReactNode }) {
  return (
    <span className="inline-block w-fit whitespace-nowrap justify-self-start self-center rounded-[5px] border border-line-strong px-[5px] text-[11.5px] leading-[17px] font-medium text-text-2">
      {children}
    </span>
  );
}
