import { createContext, useCallback, useEffect, useRef, useState } from "react";
import { call, daemonState, message, onDaemon, onEvent, onReconnected, type DaemonState, type SetupStatus } from "./api";

export interface Read<T> {
  data?: T;
  error?: string;
  loading: boolean;
  reload: () => void;
}

/** A read method's answer, kept fresh; `null` reads nothing (yet), such as a stopped service's databases. */
export function useRead<T>(method: string | null, params?: unknown): Read<T> {
  const [state, setState] = useState<{ data?: T; error?: string; loading: boolean }>({ loading: true });
  const key = JSON.stringify(params ?? null);
  const load = useCallback(() => {
    if (method === null) return;
    call<T>(method, JSON.parse(key))
      .then((data) => setState({ data, loading: false }))
      .catch((e) => setState((s) => ({ ...s, error: message(e), loading: false })));
  }, [method, key]);
  useEffect(() => {
    load();
    let live = true;
    const stops: (() => void)[] = [];
    const keep = (stop: () => void) => (live ? stops.push(stop) : stop());
    onEvent((note) => note.method === "state.changed" && load()).then(keep);
    onReconnected(load).then(keep);
    return () => {
      live = false;
      stops.forEach((stop) => stop());
    };
  }, [load]);
  const reload = useCallback(() => {
    setState((s) => ({ ...s, loading: true }));
    load();
  }, [load]);
  // Reading nothing isn't reading: a stopped service's databases aren't on their way.
  return { ...state, loading: method !== null && state.loading, reload };
}

/**
 * Asked once, and not kept fresh: where a page starts, or a plan the user is looking at. It is asked
 * again by `reload`, when `key` changes, and when kilnd is back after a failure.
 */
export function useOnce<T>(key: string, ask: () => Promise<T>): Read<T> {
  const [state, setState] = useState<{ data?: T; error?: string; loading: boolean }>({ loading: true });
  const [turn, setTurn] = useState(0);
  const latest = useRef(ask);
  latest.current = ask;
  const asked = useRef(key);
  useEffect(() => {
    let live = true;
    let stop: (() => void) | undefined;
    let failed = false;
    // The answer to another question isn't this one's.
    const again = asked.current === key;
    asked.current = key;
    setState((s) => (again ? { ...s, loading: true } : { loading: true }));
    latest
      .current()
      .then((data) => live && setState({ data, loading: false }))
      .catch((e) => {
        failed = true;
        if (live) setState({ error: message(e), loading: false });
      });
    onReconnected(() => failed && setTurn((n) => n + 1)).then((u) => (live ? (stop = u) : u()));
    return () => {
      live = false;
      stop?.();
    };
  }, [key, turn]);
  return { ...state, reload: useCallback(() => setTurn((n) => n + 1), []) };
}

/** Whether kilnd answers, for what a page says when a read fails; the main window provides it. */
export const DaemonContext = createContext<DaemonState>("running");

/**
 * Whether a new site starts on HTTPS: once Windows trusts Kiln's CA (P4G-02). Browsers try
 * `https://` first for a typed name, so a plain-HTTP site looked broken there.
 */
export function useHttpsByDefault(): boolean {
  return useRead<SetupStatus>("setup.status").data?.ca.trusted === true;
}

/** Whether `kilnd` answers, as the app's Rust side sees it. */
export function useDaemon(): DaemonState {
  const [state, setState] = useState<DaemonState>("starting");
  useEffect(() => {
    let live = true;
    let stop: (() => void) | undefined;
    daemonState().then((s) => live && setState(s));
    onDaemon(setState).then((u) => (live ? (stop = u) : u()));
    return () => {
      live = false;
      stop?.();
    };
  }, []);
  return state;
}

/** Two names and how many more: "api.test, shop.test and 3 more". */
export function fewNames(names: string[], shown = 2): string {
  if (names.length <= shown + 1) return names.join(", ");
  return `${names.slice(0, shown).join(", ")} and ${names.length - shown} more`;
}
