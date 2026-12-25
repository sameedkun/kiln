import { useEffect } from "react";
import { MoreHorizontal16Regular } from "@fluentui/react-icons";
import { Button } from "../components/Button";
import { Menu } from "../components/Menu";
import { SettingRow } from "../components/SettingRow";
import { Status, type StatusState } from "../components/Status";
import type { Site, SiteApp } from "./api";
import { useChanges } from "./Change";

/** An app's state in words; a stopped one's status says it by itself. */
export function appStatus(app: SiteApp): { state: StatusState; label?: string } {
  switch (app.state) {
    case "running":
      return { state: "running" };
    case "starting":
      return { state: "busy", label: "Starting…" };
    case "crashing":
      return { state: "failed", label: "Keeps stopping" };
    case "down":
      return { state: "attention", label: "Not running" };
    default:
      return { state: "stopped" };
  }
}

/** What a site's own app needs from the user, or what runs it. */
export function appText(app: SiteApp): string {
  if (app.problem) return app.problem.split("\n")[0];
  if (app.instance && !app.agreed) return "How it runs changed since you agreed to it: starting it shows you what it is now.";
  if (app.state === "crashing") return "It ends soon after each start; its log says why. Kiln goes on trying.";
  const from = app.from_file ? "From its kiln.toml. " : "";
  return app.state === "stopped" ? `${from}Once started, Kiln keeps it running, also after you sign in again.` : `${from}Kiln keeps it running.`;
}

// The app of a project that serves itself (ADR 0102): the first row of "How it runs". Its first
// start, and each one after its command changed, goes through the preview; one the user has
// agreed to starts at once, by a command that runs nothing else.
export function SiteAppRow({ site, app, reload, onLog }: { site: Site; app: SiteApp; reload: () => void; onLog: (source: string) => void }) {
  const { run, ask, confirm } = useChanges();
  const name = app.instance;
  const known = name !== null && app.agreed;
  // Down is meant to run and isn't: Start is what helps.
  const on = app.state !== "stopped" && app.state !== "down";

  // It answers when it is built, which nothing of Kiln's hears of: looked for while it starts.
  useEffect(() => {
    if (app.state !== "starting") return;
    const timer = setInterval(reload, 2000);
    return () => clearInterval(timer);
  }, [app.state, reload]);

  // The row itself says how it goes: no toast repeats it.
  const start = async () => {
    if (known) await run(["service", "start", name], null);
    else await confirm(`Run ${site.host}?`, ["app", "start", site.host, "--no-wait"], `Kiln runs ${site.host}'s app from now on.`);
    reload();
  };
  const restart = async () => {
    if (known) await run(["service", "restart", name], null);
    else await confirm(`Run ${site.host} with its new command?`, ["app", "restart", site.host, "--no-wait"], `Kiln runs ${site.host} with its new command.`);
    reload();
  };
  const stop = async () => {
    await run(["app", "stop", site.host], `Stopped ${site.host}.`);
    reload();
  };

  return (
    <SettingRow
      title="Its own app"
      control={
        <>
          <Status {...appStatus(app)} />
          {on ? (
            <Button size="sm" aria-label={`Stop ${site.host}`} onClick={stop}>
              Stop
            </Button>
          ) : (
            <Button size="sm" aria-label={`Start ${site.host}`} disabled={app.problem !== null} onClick={start}>
              {known ? "Start" : "Start…"}
            </Button>
          )}
          {name && (
            <Menu
              label={`More for ${site.host}'s app`}
              trigger={(props) => <Button variant="quiet" size="sm" aria-label={`More for ${site.host}'s app`} icon={<MoreHorizontal16Regular />} {...props} />}
              items={[
                { label: "Show its log", onSelect: () => onLog(`service:${name}`) },
                ...(on && !app.problem ? [{ label: known ? "Restart" : "Restart…", onSelect: restart }] : []),
                {
                  label: "Forget…",
                  danger: true,
                  groupStart: true,
                  onSelect: () => ask(`Forget ${site.host}'s app?`, "Kiln stops it, and asks again before it runs it. The project stays as it is.", "Forget", ["service", "remove", name], `Forgot ${site.host}'s app.`),
                },
              ]}
            />
          )}
        </>
      }
    >
      {app.command && (
        <span className="block font-mono text-xs break-all text-text">
          {app.command}
          {app.port && on ? <span className="text-text-2"> on 127.0.0.1:{app.port}</span> : null}
        </span>
      )}
      {appText(app)}
    </SettingRow>
  );
}
