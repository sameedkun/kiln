import { Add16Regular, ArrowDownload16Regular, ArrowImport16Regular, Delete16Regular, Folder16Regular, Globe20Regular, Link16Regular, LockClosed12Regular, MoreHorizontal16Regular, Open16Regular } from "@fluentui/react-icons";
import { useState } from "react";
import { Button } from "../components/Button";
import { FrameworkMark } from "../components/FrameworkMark";
import { Dialog } from "../components/Dialog";
import { Menu } from "../components/Menu";
import { Page } from "../components/Page";
import { Select } from "../components/Select";
import { Detail, Empty, Row, RowName, Section } from "../components/Rows";
import { Switch } from "../components/Switch";
import { Tag } from "../components/Tag";
import { TextField } from "../components/TextField";
import { openFolder, pickFolder, proxyTarget, siteName, type Proxy, type ServicesList, type Site, type SitesList } from "./api";
import { useChanges } from "./Change";
import { useHttpsByDefault, useRead } from "./hooks";
import { WebStopped } from "./Home";
import { NewSiteDialog } from "./NewSiteDialog";
import { ReadState } from "./ReadState";

const cols = "minmax(150px,1fr) 128px 64px 64px 96px";

/** Under the name of a site that browsers can't find. */
const lost = <span className="block font-sans text-warn">browsers can't find it by name yet</span>;

/** Every site but another name of one: an alias shows under its main site's row (the third
 * run's point 15), unless its main site isn't in the list. */
export function mainSites(sites: Site[]): Site[] {
  const named = new Set(sites.flatMap((s) => (s.aliases ?? []).map((a) => a.host)));
  return sites.filter((s) => s.source !== "alias" || !(named.has(s.host) || sites.some((m) => m.host === s.alias_of)));
}

/** The projects among them: phpMyAdmin and Adminer are served as sites too, but belong with
 * the proxies, as Kiln's other tools do (ADR 0043). */
export const projectSites = (sites: Site[]) => mainSites(sites).filter((s) => !s.tool);
export const toolSites = (sites: Site[]) => sites.filter((s) => s.tool);

/** The framework's id: the CLI's own name for it, or the driver's for an older `kiln`. */
export const frameworkId = (site: Site) => site.framework ?? site.driver;

/** A framework as a word, with its version when Kiln could read it (ADR 0051 §4). */
export function framework(site: Site): string {
  const names: Record<string, string> = {
    laravel: "Laravel",
    statamic: "Statamic",
    symfony: "Symfony",
    drupal: "Drupal",
    craft: "Craft",
    "wordpress-bedrock": "Bedrock",
    wordpress: "WordPress",
    static: "Static HTML",
    // Projects that serve themselves (ADR 0102).
    go: "Go",
    rust: "Rust",
    django: "Django",
    fastapi: "FastAPI",
    flask: "Flask",
    next: "Next.js",
    nuxt: "Nuxt",
    nest: "NestJS",
    express: "Express",
    node: "Node",
    app: "Own app",
  };
  const name = names[frameworkId(site)] ?? "PHP";
  return site.framework_version ? `${name} ${site.framework_version.split(".").slice(0, 2).join(".")}` : name;
}

const phpLabel = (s: Site) => (s.php?.version ? `PHP ${s.php.version.split(".").slice(0, 2).join(".")}` : s.php ? "no PHP" : "—");

const lockIcon = (secure: boolean) => (
  <LockClosed12Regular aria-label={secure ? "HTTPS" : undefined} aria-hidden={secure ? undefined : true} className={`shrink-0 text-text-3 ${secure ? "" : "invisible"}`} />
);

/** What unlinking does; it isn't in History, so it says the way back. */
export const unlinkText = (project: string) =>
  `Kiln stops serving it, and forgets that it was on HTTPS and its other names. Its folder (${project}) stays as it is: link it again to bring it back.`;

function folderName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? "";
}

// Every site, grouped by how Kiln found it (ADR 0055): a parked folder, a link, a proxy.
export function SitesPage({ go }: { go: (page: string) => void }) {
  const sites = useRead<SitesList>("sites.list");
  const { run, ask, confirm, open } = useChanges();
  const httpsDefault = useHttpsByDefault();
  const [filter, setFilter] = useState("");
  const [grouping, setGrouping] = useState<Site | null>(null);
  const [adding, setAdding] = useState<null | { kind: "link"; folder: string } | { kind: "init"; folder: string } | { kind: "proxy" } | { kind: "new" }>(null);

  const match = (text: string) => text.toLowerCase().includes(filter.trim().toLowerCase());
  // A site's other names find it too.
  const matching = projectSites(sites.data?.sites ?? []).filter(
    (s) => match(s.host) || match(framework(s)) || (s.group ? match(s.group) : false) || (s.aliases ?? []).some((a) => match(a.host)),
  );
  // Sites in a group are shown in its section, above the parked and linked ones (ADR 0074).
  const groupNames = [...new Set(matching.flatMap((s) => (s.group ? [s.group] : [])))].sort((a, b) => a.localeCompare(b));
  const shown = matching.filter((s) => !s.group);
  const proxies = (sites.data?.proxies ?? []).filter((p) => match(p.host));
  const tools = toolSites(sites.data?.sites ?? []).filter((s) => match(s.host) || match(s.tool!.display));
  const total = mainSites(sites.data?.sites ?? []).length + (sites.data?.proxies.length ?? 0);

  const link = async () => {
    const folder = await pickFolder("Choose a project folder to serve");
    if (folder) setAdding({ kind: "link", folder });
  };
  // The apps in one repository, each under a name of its own (ADR 0112): shown before they are linked.
  const linkApps = async () => {
    const folder = await pickFolder("Choose a repository with several apps in it");
    if (folder) confirm(`Link the apps in ${folderName(folder)}?`, ["link", "--apps", "--path", folder, ...(httpsDefault ? ["--secure"] : [])], "Linked: each app is a site now.");
  };
  const setUp = async () => {
    const folder = await pickFolder("Choose the project you cloned");
    if (folder) setAdding({ kind: "init", folder });
  };
  const park = async () => {
    const folder = await pickFolder("Choose a folder of projects: each folder in it becomes a site");
    if (folder) run(["park", folder], `Parked ${folder}: each project folder in it is a site.`);
  };

  const siteRow = (s: Site) => (
    <Row
      key={s.host}
      columns={cols}
      actions={
        <>
          <Button variant="quiet" aria-label={`Open ${s.host}`} icon={<Open16Regular />} onClick={() => open(s.host)} />
          <Button variant="quiet" aria-label={`Open ${s.host}'s folder`} icon={<Folder16Regular />} onClick={() => openFolder(s.host)} />
          <Menu
            label={`More for ${s.host}`}
            trigger={(props) => <Button variant="quiet" aria-label={`More for ${s.host}`} icon={<MoreHorizontal16Regular />} {...props} />}
            items={[
              { label: "Details", onSelect: () => go(`site:${s.host}`) },
              { label: s.group ? `Group: ${s.group}…` : "Put in a group…", onSelect: () => setGrouping(s) },
              {
                label: s.secure ? "Serve over plain HTTP" : "Serve over HTTPS",
                onSelect: () => run([s.secure ? "unsecure" : "secure", s.host], `${s.host} is served over ${s.secure ? "HTTP" : "HTTPS"} now; an APP_URL on it follows.`),
              },
              ...(s.source === "link"
                ? [
                    {
                      label: "Unlink…",
                      icon: <Delete16Regular />,
                      danger: true,
                      groupStart: true,
                      onSelect: () =>
                        ask(`Unlink ${s.host}?`, unlinkText(s.project), "Unlink", ["unlink", s.host], `Unlinked ${s.host}.`),
                    },
                  ]
                : []),
            ]}
          />
        </>
      }
    >
      <RowName
        before={
          <>
            {lockIcon(s.secure)}
            <FrameworkMark framework={frameworkId(s)} label={framework(s)} />
          </>
        }
        sub={
          <>
            {s.project}
            {!s.in_hosts && lost}
            {(s.aliases ?? []).length > 0 && <span className="block truncate font-sans">also {s.aliases!.map((a) => a.host).join(", ")}</span>}
          </>
        }
        mono
      >
        <button type="button" className="hover:underline" onClick={() => go(`site:${s.host}`)}>
          {s.host}
        </button>
        {s.source === "alias" && (
          <span className="ml-2">
            <Tag>alias</Tag>
          </span>
        )}
      </RowName>
      <Detail>
        <Tag>{framework(s)}</Tag>
      </Detail>
      <Detail>{phpLabel(s)}</Detail>
      <Detail>{s.node.version && s.node.used !== false ? `Node ${s.node.version.split(".")[0]}` : "—"}</Detail>
    </Row>
  );

  const toolRow = (s: Site) => (
    <Row
      key={s.host}
      columns={cols}
      actions={
        <>
          <Button variant="quiet" aria-label={`Open ${s.host}`} icon={<Open16Regular />} onClick={() => open(s.host)} />
          <Button
            variant="quiet"
            aria-label={`Remove ${s.host}`}
            icon={<Delete16Regular />}
            onClick={() =>
              ask(
                `Remove ${s.tool!.display}?`,
                `Kiln stops serving ${s.host} and deletes its copy of ${s.tool!.display}. Your databases stay as they are. You can add it again from a database service's page.`,
                "Remove",
                ["tool", "remove", s.tool!.name],
                `Removed ${s.tool!.display}.`,
              )
            }
          />
        </>
      }
    >
      <RowName before={lockIcon(s.secure)} sub={<span className="font-sans">{s.tool!.display}{!s.in_hosts && lost}</span>} mono>
        {s.host}
      </RowName>
      <Detail>
        <Tag>tool</Tag>
      </Detail>
      <Detail>{phpLabel(s)}</Detail>
      <Detail>—</Detail>
    </Row>
  );

  const proxyRow = (p: Proxy) => (
    <Row
      key={p.host}
      columns={cols}
      actions={
        <>
          <Button variant="quiet" aria-label={`Open ${p.host}`} icon={<Open16Regular />} onClick={() => open(p.host)} />
          <Button
            variant="quiet"
            aria-label={`Remove ${p.host}`}
            icon={<Delete16Regular />}
            onClick={() => ask(`Remove ${p.host}?`, `Kiln stops sending ${p.host} to ${p.target ?? "its target"}. Add it again to bring it back.`, "Remove", ["unproxy", p.host], `Removed ${p.host}.`)}
          />
        </>
      }
    >
      <RowName before={lockIcon(p.url.startsWith("https"))} sub={
          <>
            {p.target && `→ ${p.target}`}
            {!p.in_hosts && lost}
          </>
        } mono>
        {p.host}
      </RowName>
      <Detail>
        <Tag>proxy</Tag>
      </Detail>
      <Detail>—</Detail>
      <Detail>—</Detail>
    </Row>
  );

  const parked = sites.data?.parked ?? [];
  return (
    <Page
      title="Sites"
      after={sites.data && <span className="figures text-[13px] text-text-3">{total}</span>}
      actions={
        <Menu
          label="Add a site"
          trigger={(props) => (
            <Button icon={<Add16Regular />} {...props}>
              Add a site
            </Button>
          )}
          items={[
            { label: "New site from a template…", icon: <Add16Regular />, onSelect: () => setAdding({ kind: "new" }) },
            { label: "Set up a cloned project…", icon: <ArrowDownload16Regular />, onSelect: setUp },
            { label: "Link a folder…", icon: <Link16Regular />, groupStart: true, onSelect: link },
            { label: "Link a repository's apps…", icon: <Link16Regular />, onSelect: linkApps },
            { label: "Park a folder of projects…", icon: <Folder16Regular />, onSelect: park },
            { label: "Proxy to a port…", icon: <Globe20Regular className="size-4" />, groupStart: true, onSelect: () => setAdding({ kind: "proxy" }) },
            { label: "Move sites in from Herd…", icon: <ArrowImport16Regular />, groupStart: true, onSelect: () => go("migrate:sites") },
          ]}
        />
      }
    >
      <WebStopped />
      <TextField label="Find a site" placeholder="Name or framework" value={filter} onChange={(e) => setFilter(e.target.value)} className="mb-6 max-w-[320px]" />
      <ReadState read={sites} what="your sites" />
      {sites.data && total === 0 && (
        <p className="m-0 max-w-[60ch] text-[13px] text-text-2">No sites yet. Link a project's folder, park a folder of projects, or proxy a name to a dev server: "Add a site" above.</p>
      )}
      {groupNames.map((g) => {
        const inside = matching.filter((s) => s.group === g);
        return (
          <Section key={`group:${g}`} title={g} meta={`${inside.length} · a group`}>
            {inside.map(siteRow)}
          </Section>
        );
      })}
      {parked.map((folder) => {
        const inside = shown.filter((s) => s.parked_in === folder);
        return (
          <Section
            key={folder}
            title={`Parked in ${folder}`}
            meta={`${inside.length} · every folder inside is a site`}
            action={
              <Button
                variant="quiet"
                size="sm"
                onClick={() =>
                  ask(`Unpark ${folder}?`, `Kiln stops serving the projects in it. The folder and its projects stay as they are: park it again to bring them back.`, "Unpark", ["unpark", folder], `Unparked ${folder}.`)
                }
              >
                Unpark
              </Button>
            }
          >
            {inside.length === 0 ? <Empty>{filter ? "None match." : "No project folders in it yet."}</Empty> : inside.map(siteRow)}
          </Section>
        );
      })}
      {shown.some((s) => s.source !== "parked") && (
        <Section title="Linked" meta="folders added one by one">
          {shown.filter((s) => s.source !== "parked").map(siteRow)}
        </Section>
      )}
      {tools.length + proxies.length > 0 && (
        <Section title="Proxies and tools" meta="served by Kiln, but not projects">
          {tools.map(toolRow)}
          {proxies.map(proxyRow)}
        </Section>
      )}

      {adding?.kind === "link" && <LinkDialog folder={adding.folder} onClose={() => setAdding(null)} />}
      {adding?.kind === "init" && <SetUpDialog folder={adding.folder} onClose={() => setAdding(null)} />}
      {adding?.kind === "proxy" && <ProxyDialog onClose={() => setAdding(null)} />}
      {adding?.kind === "new" && <NewSiteDialog folders={parked} onClose={() => setAdding(null)} />}
      {grouping && <GroupDialog site={grouping} groups={[...new Set((sites.data?.sites ?? []).flatMap((s) => (s.group ? [s.group] : [])))]} onClose={() => setGrouping(null)} />}
    </Page>
  );
}

function LinkDialog({ folder, onClose }: { folder: string; onClose: () => void }) {
  const { run } = useChanges();
  const [name, setName] = useState(siteName(folderName(folder)) ?? "");
  // HTTPS unless turned off, once Kiln's CA is trusted (P4G-02).
  const httpsDefault = useHttpsByDefault();
  const [chosenSecure, setSecure] = useState<boolean | null>(null);
  const secure = chosenSecure ?? httpsDefault;
  const [busy, setBusy] = useState(false);
  const valid = siteName(name);
  return (
    <Dialog
      open
      onClose={() => !busy && onClose()}
      title="Link a folder"
      footer={
        <>
          <Button onClick={onClose} disabled={busy}>
            Cancel
          </Button>
          <Button
            variant="ink"
            disabled={!valid || busy}
            onClick={async () => {
              setBusy(true);
              const ok = await run(["link", valid!, "--path", folder, ...(secure ? ["--secure"] : [])], `Linked ${valid}.test.`);
              setBusy(false);
              if (ok) onClose();
            }}
          >
            {busy ? "Linking…" : "Link"}
          </Button>
        </>
      }
    >
      <p className="mt-0 font-mono text-xs break-all">{folder}</p>
      <TextField label="Site name" value={name} onChange={(e) => setName(e.target.value)} hint={valid ? `Opens as ${valid}.test` : undefined} error={name && !valid ? "Letters, digits and hyphens only." : undefined} />
      <div className="mt-4">
        <Switch checked={secure} onChange={setSecure} label="HTTPS" description="With Kiln's own certificate" />
      </div>
    </Dialog>
  );
}

/** `kiln init`'s arguments for the dialog's choices (ADR 0080). */
export function initArgs(o: { folder: string; db: string; secure: boolean; seed: boolean; build: boolean }): string[] {
  return [
    "init",
    o.folder,
    ...(o.db ? ["--db", o.db] : []),
    ...(o.secure ? ["--secure"] : []),
    ...(o.seed && o.db ? ["--seed"] : []),
    ...(o.build ? [] : ["--no-build"]),
  ];
}

/** A cloned project set up in one go (ADR 0080): the choices here, then the steps to confirm. */
function SetUpDialog({ folder, onClose }: { folder: string; onClose: () => void }) {
  const { confirm } = useChanges();
  const services = useRead<ServicesList>("services.list");
  const [db, setDb] = useState("");
  const [secure, setSecure] = useState(false);
  const [seed, setSeed] = useState(false);
  const [build, setBuild] = useState(true);
  const databases = (services.data?.instances ?? []).filter((i) => ["mysql", "mariadb", "postgres"].includes(i.kind) && i.enabled);
  return (
    <Dialog
      open
      onClose={onClose}
      title="Set up a cloned project"
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button
            variant="ink"
            onClick={() => {
              onClose();
              confirm(`Set up ${folderName(folder)}?`, initArgs({ folder, db, secure, seed, build }), `${folderName(folder)} is in Kiln now.`);
            }}
          >
            Show the steps…
          </Button>
        </>
      }
    >
      <p className="mt-0 font-mono text-xs break-all">{folder}</p>
      <p className="text-[13px] text-text-2">
        Kiln serves it, installs its packages, makes its .env and key, and builds its front end, skipping what's already done. You'll see each step before anything runs: Composer, npm and artisan run the
        project's own scripts.
      </p>
      <div className="grid gap-4">
        <Select
          label="Database"
          className="w-full"
          value={db}
          onChange={(e) => setDb(e.target.value)}
          options={[{ value: "", label: "As its .env says (migrations left to you)" }, ...databases.map((i) => ({ value: i.name, label: `${i.name} (${i.kind}), then migrate` }))]}
        />
        <Switch checked={seed} onChange={setSeed} label="Seed it" description={db ? "After the migrations" : "With a database of Kiln's"} disabled={!db} />
        <Switch checked={build} onChange={setBuild} label="Build the front end" description="npm with Kiln's Node" />
        <Switch checked={secure} onChange={setSecure} label="HTTPS" description="With Kiln's own certificate" />
      </div>
    </Dialog>
  );
}

export function ProxyDialog({ onClose }: { onClose: () => void }) {
  const { run } = useChanges();
  const [name, setName] = useState("");
  const [target, setTarget] = useState("");
  const [secure, setSecure] = useState(false);
  const [busy, setBusy] = useState(false);
  const validName = siteName(name);
  const validTarget = proxyTarget(target);
  return (
    <Dialog
      open
      onClose={() => !busy && onClose()}
      title="Proxy to a port"
      footer={
        <>
          <Button onClick={onClose} disabled={busy}>
            Cancel
          </Button>
          <Button
            variant="ink"
            disabled={!validName || !validTarget || busy}
            onClick={async () => {
              setBusy(true);
              const ok = await run(["proxy", validName!, validTarget!, ...(secure ? ["--secure"] : [])], `${validName}.test now goes to ${validTarget}.`);
              setBusy(false);
              if (ok) onClose();
            }}
          >
            {busy ? "Adding…" : "Add"}
          </Button>
        </>
      }
    >
      <p className="mt-0">A name for a dev server running on this PC, such as Vite or a Node app.</p>
      <div className="grid grid-cols-2 gap-4">
        <TextField label="Name" value={name} onChange={(e) => setName(e.target.value)} hint={validName ? `${validName}.test` : undefined} error={name && !validName ? "Letters, digits and hyphens only." : undefined} />
        <TextField label="Port" mono placeholder="5173" value={target} onChange={(e) => setTarget(e.target.value)} error={target && !validTarget ? "A port, or 127.0.0.1:port." : undefined} />
      </div>
      <div className="mt-4">
        <Switch checked={secure} onChange={setSecure} label="HTTPS" description="With Kiln's own certificate" />
      </div>
    </Dialog>
  );
}

/** A group's name as `kiln group` takes it: 1 to 40 letters, digits, spaces, - _ or . */
export const groupName = (text: string) => {
  const t = text.trim();
  return /^[\p{L}\p{N}][\p{L}\p{N} ._-]{0,39}$/u.test(t) && !t.endsWith(" ") ? t : null;
};

/** Puts a site in a group, a new one or one already used, or takes it out (ADR 0074). */
function GroupDialog({ site, groups, onClose }: { site: Site; groups: string[]; onClose: () => void }) {
  const { run } = useChanges();
  const [name, setName] = useState(site.group ?? "");
  const [busy, setBusy] = useState(false);
  const valid = groupName(name);
  const go = async (args: string[], done: string) => {
    setBusy(true);
    const ok = await run(args, done);
    setBusy(false);
    if (ok) onClose();
  };
  return (
    <Dialog
      open
      onClose={() => !busy && onClose()}
      title={`Group for ${site.host}`}
      footer={
        <>
          {site.group && (
            <Button onClick={() => go(["group", site.host], `${site.host} is in no group now.`)} disabled={busy}>
              Take it out
            </Button>
          )}
          <Button onClick={onClose} disabled={busy}>
            Cancel
          </Button>
          <Button variant="ink" disabled={!valid || busy} onClick={() => go(["group", site.host, valid!], `${site.host} is in ${valid} now.`)}>
            {busy ? "Saving…" : "Save"}
          </Button>
        </>
      }
    >
      <p className="mt-0">Sites in a group show together on this page, such as an app, its admin and its blog. Nothing in the projects changes.</p>
      <TextField label="Group" list="kiln-groups" placeholder="Acme" value={name} onChange={(e) => setName(e.target.value)} error={name && !valid ? "Up to 40 letters, digits, spaces, - _ or ." : undefined} />
      <datalist id="kiln-groups">
        {groups.map((g) => (
          <option key={g} value={g} />
        ))}
      </datalist>
    </Dialog>
  );
}
