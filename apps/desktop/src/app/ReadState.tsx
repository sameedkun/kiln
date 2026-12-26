import { useContext } from "react";
import { Button } from "../components/Button";
import { Dot } from "../components/Status";
import { DaemonContext, type Read } from "./hooks";

/**
 * What a read says while its content isn't there, the same on every page (ADR 0103): that Kiln
 * is reading, once that takes a moment, or why it couldn't, with "Try again". Beside older
 * content, only the failure shows. While kilnd isn't answering, the window says so already.
 * `busy` is for one that does more than read, such as asking two servers.
 */
export function ReadState({ read, what, busy = `Reading ${what}…`, as: As = "div" }: { read: Pick<Read<unknown>, "data" | "error" | "loading" | "reload">; what: string; busy?: string; as?: "div" | "li" }) {
  const daemon = useContext(DaemonContext);
  if (read.error !== undefined) {
    if (daemon !== "running") return null;
    return (
      <As role={As === "div" ? "alert" : undefined} className="flex items-start gap-3 border-b border-line px-1 py-3.5 text-[13px]">
        <span className="flex h-6 items-center">
          <Dot state="failed" />
        </span>
        <span role={As === "li" ? "alert" : undefined} className="mr-auto min-w-0 max-w-[76ch] whitespace-pre-line break-words py-0.5 text-text">
          Couldn't read {what}: {read.error}
        </span>
        <Button size="sm" disabled={read.loading} onClick={read.reload}>
          {read.loading ? "Trying…" : "Try again"}
        </Button>
      </As>
    );
  }
  if (read.data !== undefined || !read.loading) return null;
  // Most reads answer before this shows: no flash of a word between two pages.
  return (
    <As className="px-1 py-3.5 text-[13px] text-text-2">
      <span role="status" className="animate-[appear_.12s_.35s_both]">
        {busy}
      </span>
    </As>
  );
}
