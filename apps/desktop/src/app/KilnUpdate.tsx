import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { Button } from "../components/Button";
import { Dialog } from "../components/Dialog";
import { Section } from "../components/Rows";
import { SettingRow } from "../components/SettingRow";
import { Switch } from "../components/Switch";
import { call, message, onReconnected, openReleases, runJob, type KilnUpdate } from "./api";
import { useChanges } from "./Change";
import { ProgressLine, useProgress } from "./RuntimePages";

// A newer Kiln (ADR 0096). One read for the whole window, kept here and not with useRead: that
// asks again at every change in Kiln, and GitHub answers only so many questions an hour.

interface Updates {
  kiln: KilnUpdate | null;
  /** Asks GitHub now, whatever the setting says. */
  check: () => Promise<void>;
  checking: boolean;
  /** Reads again, after the setting changed. */
  reload: () => void;
}

const Context = createContext<Updates>({ kiln: null, check: async () => {}, checking: false, reload: () => {} });
export const useKilnUpdate = () => useContext(Context);

const HALF_A_DAY = 12 * 60 * 60 * 1000;

export function KilnUpdateProvider({ children }: { children: ReactNode }) {
  const [kiln, setKiln] = useState<KilnUpdate | null>(null);
  const [checking, setChecking] = useState(false);
  const latest = useRef(0);

  const read = useCallback(async (method: "updates.kiln" | "updates.check_now") => {
    const mine = ++latest.current;
    try {
      const answer = await call<{ kiln: KilnUpdate }>(method);
      if (mine === latest.current) setKiln(answer.kiln);
    } catch (e) {
      // The daemon isn't answering, which the window says already; a check the user asked for
      // still says why it has no answer.
      if (mine === latest.current && method === "updates.check_now") setKiln((k) => k && { ...k, error: message(e) });
    }
  }, []);
  const reload = useCallback(() => void read("updates.kiln"), [read]);
  const check = useCallback(async () => {
    setChecking(true);
    await read("updates.check_now");
    setChecking(false);
  }, [read]);

  // When the app starts and twice a day: without checking on, this asks nobody outside the PC.
  useEffect(() => {
    reload();
    const timer = setInterval(reload, HALF_A_DAY);
    let live = true;
    let stop: (() => void) | undefined;
    onReconnected(reload).then((u) => (live ? (stop = u) : u()));
    return () => {
      live = false;
      clearInterval(timer);
      stop?.();
    };
  }, [reload]);

  return <Context.Provider value={{ kiln, check, checking, reload }}>{children}</Context.Provider>;
}

const plain = (version: string) => version.replace(/^v/, "");

/** Settings' Updates: this version, a newer one, and whether Kiln looks by itself. */
export function UpdatesSection() {
  const { kiln, check, checking, reload } = useKilnUpdate();
  const { run } = useChanges();
  const [asked, setAsked] = useState(false);
  const [updating, setUpdating] = useState(false);
  if (!kiln) return null;
  const newer = kiln.update && kiln.latest ? plain(kiln.latest) : null;
  const status = newer
    ? `Kiln ${newer} is out.`
    : kiln.error
      ? `GitHub couldn't be reached: ${kiln.error}`
      : kiln.checking || asked
        ? "This is the newest version."
        : "Not checked for a newer version yet.";
  return (
    <Section title="Updates">
      <SettingRow
        title={`Kiln ${kiln.version}`}
        control={
          newer ? (
            <>
              <Button size="sm" onClick={() => openReleases()}>
                What's new
              </Button>
              {kiln.can_install && (
                <Button size="sm" variant="ink" onClick={() => setUpdating(true)}>
                  Update to {newer}
                </Button>
              )}
            </>
          ) : (
            <Button
              size="sm"
              disabled={checking}
              onClick={async () => {
                await check();
                setAsked(true);
              }}
            >
              {checking ? "Checking…" : "Check now"}
            </Button>
          )
        }
      >
        <span role="status">{status}</span>
        {newer && !kiln.can_install && " This copy runs from a build folder, so it can't update itself: get the installer from the releases page."}
      </SettingRow>
      <SettingRow
        title="Check GitHub for a new Kiln"
        control={
          <Switch
            hideLabel
            label="Check GitHub for a new Kiln"
            checked={kiln.checking}
            onChange={async (on) => {
              await run(["updates", "check-kiln", on ? "on" : "off"], on ? "Kiln checks GitHub for new releases now." : "Kiln doesn't check GitHub any more.");
              reload();
            }}
          />
        }
      >
        When the app starts and twice a day. It sends nothing about you or this PC, and never installs anything by itself.
      </SettingRow>
      {updating && newer && <UpdateDialog version={newer} onClose={() => setUpdating(false)} />}
    </Section>
  );
}

function UpdateDialog({ version, onClose }: { version: string; onClose: () => void }) {
  const { progress, onLine, clear } = useProgress();
  const [phase, setPhase] = useState<"ask" | "downloading" | "installing">("ask");
  const [error, setError] = useState<string | null>(null);
  const update = async () => {
    setPhase("downloading");
    setError(null);
    try {
      const end = await runJob(["updates", "install"], "apply", onLine);
      if (end.ok) return setPhase("installing");
      setError(end.last.message ?? "The update didn't work.");
    } catch (e) {
      setError(message(e));
    }
    clear();
    setPhase("ask");
  };
  return (
    <Dialog
      open
      onClose={() => phase !== "downloading" && onClose()}
      title={phase === "installing" ? `Installing Kiln ${version}` : `Update to Kiln ${version}?`}
      footer={
        phase === "installing" ? (
          <Button onClick={onClose}>Close</Button>
        ) : (
          <>
            <Button onClick={onClose} disabled={phase === "downloading"}>
              Not now
            </Button>
            <Button variant="ink" onClick={update} disabled={phase === "downloading"}>
              {phase === "downloading" ? "Downloading…" : error ? "Try again" : "Update"}
            </Button>
          </>
        )
      }
    >
      {phase === "installing" ? (
        <p className="m-0">The setup is running. Kiln closes in a moment, and opens again when it's done.</p>
      ) : (
        <p className="m-0">
          Kiln downloads it, checks its signature and installs it. Your sites and services stop for about a minute while it does, then start again. Your data and settings stay.
        </p>
      )}
      {phase === "downloading" && <ProgressLine progress={progress} />}
      {error && (
        <p role="alert" className="mb-0 mt-3 text-bad">
          {error}
        </p>
      )}
    </Dialog>
  );
}
