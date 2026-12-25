import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";

export interface ToastOptions {
  message: string;
  action?: { label: string; onClick: () => void };
  /** Stays until dismissed or replaced, for work still going on ("Unpacking MySQL…"). */
  sticky?: boolean;
  /** Replaces the toast with this id instead of adding one. */
  replaces?: number;
  /** Something failed: the one kind of toast shown inside an open dialog. */
  error?: boolean;
}
interface Shown extends ToastOptions {
  id: number;
}

interface Toasts {
  show: (toast: ToastOptions) => number;
  dismiss: (id: number) => void;
}
const Context = createContext<Toasts>({ show: () => -1, dismiss: () => {} });

/** Shows a short message at the bottom of the window, such as "Linked api.test · Undo". */
export function useToast() {
  return useContext(Context).show;
}

/** Removes a toast, such as a sticky one whose work has ended. */
export function useDismissToast() {
  return useContext(Context).dismiss;
}

const SHOWN_FOR_MS = 6000;
/** Longer than this, a message wraps in a box rather than a pill. */
const LONG = 90;

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<Shown[]>([]);
  const next = useRef(0);
  // The toasts whose time on screen has started.
  const timed = useRef(new Set<number>());
  const dismiss = useCallback((id: number) => {
    timed.current.delete(id);
    setToasts((all) => all.filter((t) => t.id !== id));
  }, []);
  const show = useCallback((toast: ToastOptions) => {
    const replaced = toast.replaces;
    const id = replaced ?? next.current++;
    setToasts((all) =>
      replaced !== undefined && all.some((t) => t.id === replaced)
        ? all.map((t) => (t.id === replaced ? { ...toast, id } : t))
        : [...all.slice(-2), { ...toast, id }],
    );
    return id;
  }, []);
  const value = useMemo(() => ({ show, dismiss }), [show, dismiss]);

  // Dialogs are the browser's modal <dialog>, above everything else in the window. No toast
  // is drawn over one (the user's third run, points 4 and 5): the pressed button shows the
  // work and the dialog its outcome. Only a failure shows inside it, under its content;
  // anything else waits until the dialog has closed.
  const [host, setHost] = useState<HTMLDialogElement | null>(null);
  useEffect(() => {
    const find = () => {
      const open = [...document.querySelectorAll<HTMLDialogElement>("dialog[open]")];
      setHost(open.at(-1) ?? null);
    };
    find();
    const watch = new MutationObserver(find);
    watch.observe(document.body, {
      subtree: true,
      attributes: true,
      attributeFilter: ["open"],
      childList: true,
    });
    return () => watch.disconnect();
  }, []);
  const visible = toasts.filter((t) => !host || t.error);

  // A toast's six seconds start once it can be seen.
  useEffect(() => {
    for (const t of visible) {
      if (t.sticky || timed.current.has(t.id)) continue;
      timed.current.add(t.id);
      setTimeout(() => dismiss(t.id), SHOWN_FOR_MS);
    }
  });

  // A long message (an error that explains itself) wraps in a box of three lines at most, its
  // whole text on hover, instead of stretching the pill (P4G-06).
  const items = visible.map((t) => {
    const long = t.message.length > LONG;
    return (
    <div
      key={t.id}
      className={`backdrop pop-frame pointer-events-auto flex min-h-11 animate-[rise_.16s_var(--ease-out)] items-center gap-3 pl-[18px] text-[13px] ${long ? "rounded-2xl py-2.5" : "rounded-full py-1.5"} ${t.action ? "pr-1.5" : "pr-[18px]"}`}
    >
      {t.sticky && <span aria-hidden className="size-3 shrink-0 animate-spin rounded-full border-2 border-text-3 border-t-ember" />}
      <span className={long ? "line-clamp-3 break-words" : undefined} title={long ? t.message : undefined}>
        {t.message}
      </span>
      {t.action && (
        <button
          type="button"
          onClick={() => {
            t.action?.onClick();
            dismiss(t.id);
          }}
          className="h-[30px] rounded-full px-3 font-medium text-text hover:bg-hover"
        >
          {t.action.label}
        </button>
      )}
    </div>
    );
  });

  return (
    <Context.Provider value={value}>
      {children}
      {host ? (
        createPortal(
          <div role="status" aria-live="polite" className="flex flex-col items-center gap-2 px-6 pb-4 empty:p-0">
            {items}
          </div>,
          host,
        )
      ) : (
        <div
          role="status"
          aria-live="polite"
          className="pointer-events-none fixed bottom-[18px] left-1/2 z-[60] flex w-[min(520px,calc(100%-32px))] -translate-x-1/2 flex-col items-center gap-2"
        >
          {items}
        </div>
      )}
    </Context.Provider>
  );
}
