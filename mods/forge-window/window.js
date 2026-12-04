// The Forge layout and its settings, kept free of Herdr imports so they're tested
// under plain Node.

// The panels, in order, with where they go.
export const PANELS = [
  { name: "requests", mod: "forge-requests", label: "MRs", side: "left" },
  { name: "milestones", mod: "forge-milestones", label: "Milestones", side: "left" },
  { name: "velocity", mod: "forge-velocity", label: "Velocity", side: "left", px: 330 },
  { name: "ci", mod: "forge-ci", label: "CI", side: "middle", weight: 2 },
  { name: "runners", mod: "forge-runners", label: "Runners", side: "middle", weight: 1 },
  { name: "issues", mod: "forge-issues", label: "Issues" },
];

// `forge.json` in Herdr's folder (optional):
//   { "forges": { "git.acme.io": "gitlab" },
//     "projects": { "gitlab.com/acme/shop": { "on": "my-mac", "folder": "/src/shop",
//       "issues": { "triage": true, "actions": [...] }, "requests": { "actions": [...] } } } }
// Bad JSON or a missing file is no settings, not an error that stops the window.
export function parseConfig(text) {
  try {
    const c = JSON.parse(text ?? "");
    return c && typeof c === "object" && !Array.isArray(c) ? c : {};
  } catch {
    return {};
  }
}

export const projectKey = (p) => (p ? `${p.host}/${p.repo}` : "");

export function panelSelectionKey(project) {
  return `forge-window.panels:${JSON.stringify([project.on ?? null, project.provider, project.host?.toLowerCase(), project.repo])}`;
}

// The floating Forge's own panel choice, per project (full size keeps panelSelectionKey's).
// It starts with every panel, so the columns fill the dialog's height.
export const FLOAT_DEFAULT = PANELS.map((p) => p.name);
export function floatPanelKey(project) {
  return `forge-window.float-panels:${JSON.stringify([project.on ?? null, project.provider, project.host?.toLowerCase(), project.repo])}`;
}
export function floatSelection(saved) {
  const names = Array.isArray(saved) ? saved : FLOAT_DEFAULT;
  return PANELS.filter((p) => names.includes(p.name)).map((p) => p.name);
}

export function selectedPanels(project, config = {}, saved = null) {
  if (Array.isArray(saved)) return PANELS.filter((p) => saved.includes(p.name)).map((p) => p.name);
  const hidden = config.projects?.[projectKey(project)]?.hidden ?? config.hidden;
  return PANELS.filter((p) => !Array.isArray(hidden) || !hidden.includes(p.name)).map((p) => p.name);
}

export function togglePanel(selected, name) {
  if (!PANELS.some((p) => p.name === name)) return selected;
  return PANELS.filter((p) => p.name === name ? !selected.includes(name) : selected.includes(p.name)).map((p) => p.name);
}

export function panelLabel(panel, provider) {
  if (panel.name === "requests") return provider === "github" ? "Pull requests" : "Merge requests";
  if (panel.name === "ci") return provider === "github" ? "Workflow runs" : "Pipelines";
  return panel.label;
}

// The project the Forge layout shows, as saved in shared state (null when it shows none).
export function rememberedProject(value) {
  if (!value || typeof value !== "object" || Array.isArray(value) || value.none
    || !["gitlab", "github"].includes(value.provider)
    || typeof value.host !== "string" || !value.host.trim()
    || typeof value.repo !== "string" || !value.repo.trim()
    || (value.on != null && typeof value.on !== "string")
    || (value.folder != null && typeof value.folder !== "string")) return null;
  return value;
}

// A project's settings: the file's entry for it over what was found from the terminal.
export function withConfig(project, config) {
  const own = config?.projects?.[projectKey(project)] ?? {};
  return { ...project, on: own.on !== undefined ? own.on : project.on, folder: own.folder ?? project.folder };
}

// The window's layout: the bar on top, then the left column (MRs, milestones, velocity),
// CI, runners and the issue browser, leaving out hidden panels.
// The Forge layout: the whole Herdr window for one project. The bar on top, then a
// column with MRs, milestones and velocity, a column with CI over runners, and the issue
// browser filling the rest (it needs the room: filters, list and detail side by side). Each
// panel is a layout block, so it collapses, detaches and opens as a pane like any other.
// Written to layouts/forge.json and shown with layout.switch.
// Blocks other packages put in layouts/forge.json (any block whose mod isn't one of Forge's,
// such as herdr-workstream's zero-height publisher) survive Forge rewriting the file: pass
// keptBlocks(the current layout) as `kept`, and each goes back into the column it was in
// (the left one when that column is gone).
export function keptBlocks(layout) {
  const own = new Set([...PANELS.map((p) => p.mod), "forge-window"]);
  const out = [];
  const walk = (n, parent) => {
    if (!n || typeof n !== "object") return;
    const mod = n.content && typeof n.content === "object" ? n.content.mod : null;
    if (n.type === "block" && mod && !own.has(mod)) out.push({ parent: parent?.id ?? null, block: n });
    for (const c of Array.isArray(n.children) ? n.children : []) walk(c, n);
  };
  walk(layout, null);
  return out;
}

const BAR = { id: "forge-bar", type: "block", size: { px: 38 }, content: { mod: "forge-window", props: { bar: true } } };
export const FLOAT_BAR = { ...BAR, content: { mod: "forge-window", props: { bar: true, floating: true } } };

export function forgeLayout(project, config = {}, kept = [], selected = selectedPanels(project, config), bar = BAR) {
  const own = config?.projects?.[projectKey(project)] ?? {};
  const base = { provider: project.provider, host: project.host, repo: project.repo, on: project.on ?? null };
  const block = (p, props) => ({
    id: `forge-${p.name}`, type: "block",
    ...(p.px ? { size: { px: p.px } } : p.weight ? { size: { weight: p.weight } } : {}),
    content: { mod: p.mod, props: { ...props, ...(own[p.name] ?? {}) } },
  });
  // Velocity gets the project's checkout too, so it shows this project rather than the
  // focused terminal's (without a folder it follows focus).
  const propsOf = (p) => p.name === "velocity" ? { ...base, folder: project.folder ?? null, glabOn: base.on, forges: config.forges }
    : p.name === "requests" || p.name === "issues" ? { ...base, folder: project.folder ?? null } : base;
  const column = (id, side, px) => ({ id, type: "column", size: { px }, divider: { width: 1, color: "border" },
    children: PANELS.filter((p) => p.side === side && selected.includes(p.name)).map((p) => block(p, propsOf(p))) });
  const row = [
    column("forge-left", "left", 360),
    column("forge-middle", "middle", 340),
    ...PANELS.filter((p) => !p.side && selected.includes(p.name)).map((p) => block(p, propsOf(p))),
  ];
  const columns = new Map(row.filter((n) => n.type === "column").map((n) => [n.id, n]));
  const ids = new Set(row.flatMap((n) => [n.id, ...(n.children ?? []).map((c) => c.id)]));
  for (const { parent, block: b } of kept ?? []) {
    if (!b?.id || ids.has(b.id)) continue;
    ids.add(b.id);
    (columns.get(parent) ?? columns.get("forge-left")).children.push(b);
  }
  // Remove empty columns as well as the panel blocks: removed views are destroyed,
  // so their timers and GitHub polling stop rather than running in a hidden slot.
  const visible = row.filter((n) => n.type !== "column" || n.children.length);
  if (visible.length && !visible.some((n) => n.id === "forge-issues")) visible[visible.length - 1].size = { weight: 1 };
  if (!visible.length) visible.push({ id: "forge-empty", type: "block", content: { mod: "forge-window", props: { empty: true } } });
  return {
    id: "root", type: "column", children: [
      bar,
      { id: "forge-body", type: "row", divider: { width: 1, color: "border" }, children: visible },
    ],
  };
}

// The Forge layout with no project: the bar, and an empty body (blank canvas).
// Blocks other packages added (keptBlocks) still go in, after the canvas.
export function blankLayout(kept = [], bar = BAR) {
  const extra = (kept ?? []).map((k) => k?.block).filter((b) => b?.id && b.id !== "forge-empty");
  return {
    id: "root", type: "column", children: [
      bar,
      { id: "forge-body", type: "row", divider: { width: 1, color: "border" }, children: [
        { id: "forge-empty", type: "block", size: { weight: 1 }, content: { mod: "forge-window", props: { empty: true, blank: true } } },
        ...extra,
      ] },
    ],
  };
}

// The floating Forge (a dialog's layout): FLOAT_BAR over the selected panels in columns, as
// at full size. No project: the blank canvas. No panels: forgeLayout's "No panels selected" block.
export function floatLayout(project, config = {}, selected = FLOAT_DEFAULT) {
  return project ? forgeLayout(project, config, [], selected, FLOAT_BAR) : blankLayout([], FLOAT_BAR);
}

// What `git` says about the focused terminal's folder, as the window's project, or null
// outside a repo. fields: { top, url } from the RESOLVE script; remote: pickRemote(fields.url).
export function projectFrom(fields, remote, on, providerForHost, forges) {
  if (!fields?.top) return null;
  if (!remote) return { none: true, top: fields.top };
  const provider = providerForHost(remote.host, forges ?? {});
  if (!provider) return { none: true, top: fields.top, host: remote.host };
  return { provider, host: remote.host, repo: remote.path, on: on ?? null, folder: fields.top };
}

// Whether a value is a project Forge can open (projectFrom's, not its { none } or null).
export const usableProject = (p) => Boolean(p && typeof p === "object" && !p.none && p.provider && p.host && p.repo);

// What `git` says about a folder, one `name\tvalue` line each: top (the checkout's top
// folder), url (every remote's URL, origin first, space-separated) and hosts (each SSH
// remote host that ~/.ssh/config renames, as `alias=hostname`, space-separated: ssh -G
// reads the config without connecting). Nothing outside a repo.
// main.js runs it with `sh -c` in a folder, on its space's machine.
export const RESOLVE = `top=$(git rev-parse --show-toplevel 2>/dev/null) || exit 0
printf 'top\\t%s\\n' "$top"
urls=$(for r in origin $(git remote | grep -vx origin); do git remote get-url "$r" 2>/dev/null; done | tr '\\n' ' ')
printf 'url\\t%s\\n' "$urls"
hosts=$(for h in $(printf '%s\\n' $urls | sed -n 's#^[^/@:]*@\\([^:/]*\\):.*#\\1#p; s#^ssh://\\([^@/]*@\\)*\\([^:/]*\\).*#\\2#p' | sort -u); do
  n=$(ssh -G "$h" 2>/dev/null | awk '$1 == "hostname" { print $2; exit }')
  if [ -n "$n" ] && [ "$n" != "$h" ]; then printf '%s=%s ' "$h" "$n"; fi
done)
printf 'hosts\\t%s\\n' "$hosts"`;

// RESOLVE's output as fields ({} for no output).
export const parseFields = (stdout) => Object.fromEntries(String(stdout ?? "").split("\n").filter(Boolean).map((l) => l.split("\t")));

// A remote host's real name: what RESOLVE's hosts says an SSH alias stands for, with GitLab's
// and GitHub's SSH-over-443 hosts as the forges themselves. A host forge.json names stays.
const SSH_443 = { "altssh.gitlab.com": "gitlab.com", "ssh.github.com": "github.com" };
export function realHost(host, hosts, forges) {
  if (forges?.[host]) return host;
  const named = Object.fromEntries(String(hosts ?? "").split(" ").filter(Boolean).map((h) => h.split("=")));
  const real = named[host] ?? host;
  return SSH_443[real] ?? real;
}

// The remote a project comes from: the first of RESOLVE's urls (origin first) on a host
// that is a forge, else the first that parses (projectFrom makes that { none }).
export function pickRemote(url, parseRemote, providerForHost, forges, hosts) {
  const remotes = String(url ?? "").split(" ").filter(Boolean).map(parseRemote).filter(Boolean)
    .map((r) => ({ ...r, host: realHost(r.host, hosts, forges) }));
  return remotes.find((r) => providerForHost(r.host, forges ?? {})) ?? remotes[0] ?? null;
}

// A space's folders: where each of its terminals is now (once each), else where it was made.
// panes: herdr's panes() ({ tab, cwd }); sp: a spaces() entry ({ tabs, folder, machine }).
export function spaceFolders(sp, panes) {
  const tabs = new Set((sp?.tabs ?? []).map((t) => t.id));
  const cwds = [...new Set((panes ?? []).filter((p) => tabs.has(p.tab) && p.cwd).map((p) => p.cwd))];
  if (!cwds.length && sp?.folder) cwds.push(sp.folder);
  return cwds.map((cwd) => ({ on: sp.machine ?? null, cwd }));
}

// A promise that rejects after `ms` unless `promise` settled first. sleep(ms) is the
// caller's timer (herdr-app has no setTimeout: main.js passes cx.sleep).
export function withTimeout(promise, ms, sleep) {
  let settled = false;
  const job = Promise.resolve(promise).finally(() => { settled = true; });
  const timer = Promise.resolve(sleep(ms)).then(() => {
    if (!settled) throw new Error(`timed out after ${Math.round(ms / 1000)} s`);
    return job;
  });
  return Promise.race([job, timer]);
}

// The bar's "Other project" rows: one per checkout open in each space, across spaces and
// machines, in spaces() order. entries: [{ space, project }], project from projectFrom
// (null or { none } outside a GitLab/GitHub repo: left out); two tabs of one space in the
// same checkout make one row. Each row: { key, label, place, host, showHost, project, space,
// current }. place: the checkout's folder name when it isn't the repo's (a worktree).
// current: the window's own project, in the same checkout. showHost: draw the host beside
// the label, for a host other than gitlab.com or github.com, or when rows with one label
// are on different hosts.
export function otherProjects(entries, current) {
  const checkout = (p) => `${projectKey(p)}|${p.on ?? ""}|${p.folder ?? ""}`;
  const shown = usableProject(current) ? checkout(current) : null;
  const rows = new Map();
  for (const e of entries ?? []) {
    const p = e?.project;
    if (!usableProject(p)) continue;
    const key = `${e.space?.id}|${checkout(p)}`;
    if (rows.has(key)) continue;
    const dir = String(p.folder ?? "").split("/").pop();
    rows.set(key, { key, label: p.repo, place: dir && dir !== p.repo.split("/").pop() ? dir : null, host: p.host,
      project: p, space: e.space, current: checkout(p) === shown });
  }
  const hosts = new Map();
  for (const r of rows.values()) hosts.set(r.label, (hosts.get(r.label) ?? new Set()).add(r.host));
  return [...rows.values()].map((r) => ({ ...r, showHost: (r.host !== "gitlab.com" && r.host !== "github.com") || hosts.get(r.label).size > 1 }));
}
