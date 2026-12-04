import { View, div } from "gpui-kit";
import { h_flex, v_flex, Popover } from "gpui-base";
import {
  exec, readTextFile, writeTextFile, appHome, props, theme, focused, spaces, panes, shared, setShared, run, openOverlay, closeOverlay, notify,
} from "herdr";
import { parseRemote, providerForHost } from "./lib.js";
import { PANELS, RESOLVE, parseConfig, parseFields, forgeLayout, blankLayout, keptBlocks, otherProjects, projectFrom, withConfig, withTimeout,
  rememberedProject, usableProject, panelSelectionKey, selectedPanels, togglePanel, panelLabel, pickRemote, spaceFolders,
  floatLayout, floatPanelKey, floatSelection } from "./window.js";
import { button, pill } from "./ui.js";

// Forge: ctrl-shift-f (keys.json: "mod.open:forge-window") opens Forge as a floating dialog
// for the active space's repo (an empty body when it has none); ctrl-shift-f again, Esc or a
// click beside it closes it. While it's open it follows the active space.
// The floating Forge keeps its own panel choice, in columns. Full size, in its
// bar, turns the whole Herdr window into the Forge layout; ctrl-shift-f there goes back to
// the layout you came from. Other project shows another space's repo until the next open.
// The full-size layout is written to layouts/forge.json for that project, so every panel is
// an ordinary block: it collapses, detaches and opens as a pane, and Herdr keeps its size.
//
// This mod plays two parts:
// - the launcher: what mod.open opens. It opens or closes the dialog (or goes back from full
//   size) and closes itself.
// - the bar on top of the Forge layout or dialog (props.bar; props.floating in the dialog).
// Per-project settings (buttons, triage, the machine glab runs on) come from an optional
// forge.json in Herdr's folder; see window.js.

const LAYOUT = "forge";
const STATE = "forge-window.state"; // shared: { project, previous }
// The bar's "Other project" list: how long a folder's repo is trusted before it is looked up
// again (seconds; SPACES_RETRY after a failed look), and how long one look may take (ms).
// RESOLVE_STALL (ms): a look still marked waiting after this was interrupted (herdr-app's
// interrupt skips the step after the await), so scan looks again and the footer stops counting it.
const SPACES_EVERY = 600;
const SPACES_RETRY = 60;
const RESOLVE_TIMEOUT = 10000;
const RESOLVE_STALL = RESOLVE_TIMEOUT * 2;

const state = () => shared(STATE) ?? {};
const save = (patch) => setShared(STATE, { ...state(), ...patch });
const msg = (e) => String(e?.message ?? e);
const toast = (body, level = "info") => { try { notify({ title: "Forge", body, level }); } catch { /* no toast mod */ } };
const FLOAT = "forge-window.float";           // { open: overlay id | null }
const FLOAT_SIZE = { width: 0.74, height: 0.8 }; // as the walkthrough dialog
const floatState = () => shared(FLOAT) ?? {};
const saveFloat = (patch) => setShared(FLOAT, { open: floatState().open ?? null, ...patch });

async function readConfig() {
  try { return parseConfig(await readTextFile(`${appHome()}/forge.json`)); } catch { return {}; }
}

// Where the keyboard is: the focused terminal's folder, on its space's machine.
function focusedFolder() {
  const f = focused();
  if (!f) return null;
  const sp = spaces().find((s) => s.id === f.space);
  const inTab = panes().filter((p) => p.tab === f.tab && p.cwd);
  const cwd = f.cwd ?? inTab.find((p) => p.focused)?.cwd ?? inTab[0]?.cwd ?? sp?.folder;
  return cwd ? { on: sp?.machine ?? null, cwd } : null;
}

// The folders that say which repo the active space is in: its own folder first, then the
// focused terminal's (when it's in this space), then each of its terminals'. Once each.
function activeSpaceFolders() {
  const sp = spaces().find((s) => s.active);
  if (!sp) return [];
  const f = focused();
  const list = [
    sp.folder ? { on: sp.machine ?? null, cwd: sp.folder } : null,
    f?.space === sp.id ? focusedFolder() : null,
    ...spaceFolders(sp, panes()),
  ].filter(Boolean);
  const seen = new Set();
  return list.filter((w) => { const k = `${w.on ?? ""}\t${w.cwd}`; if (seen.has(k)) return false; seen.add(k); return true; });
}

// The active space's GitLab/GitHub project, or null. Tries each folder in order (each look
// cut off at RESOLVE_TIMEOUT); a folder outside a repo, without a forge remote, on a machine
// that is away, or that fails is skipped.
async function activeSpaceProject(config, sleep) {
  const folders = activeSpaceFolders();
  for (const where of folders) {
    const found = await withTimeout(resolve(where, config), RESOLVE_TIMEOUT, sleep).catch(() => null);
    if (usableProject(found)) return found;
  }
  save({ checked: folders.length }); // for the blank canvas's message
  return null;
}

// RESOLVE's fields for a folder ({} outside a repo), and the project they make (projectFrom).
async function resolveFields(where) {
  const r = await exec("sh", ["-c", RESOLVE], { cwd: where.cwd, on: where.on });
  return parseFields(r.stdout);
}
const projectOfFields = (f, on, config) =>
  projectFrom(f, pickRemote(f.url, parseRemote, providerForHost, config?.forges, f.hosts), on, providerForHost, config?.forges);
async function resolve(where, config) {
  return projectOfFields(await resolveFields(where), where.on, config);
}

// Writes layouts/forge.json for a project (only when it changed: Herdr reloads the layout
// and its panels on every write).
// Blocks another package added (keptBlocks) are carried over.
async function writeLayout(project, config, selection = null) {
  const path = `${appHome()}/layouts/${LAYOUT}.json`;
  let current = null;
  try { current = await readTextFile(path); } catch { current = null; }
  let kept = [];
  try { kept = current ? keptBlocks(JSON.parse(current)) : []; } catch { kept = []; }
  if (!project) {
    const text = `${JSON.stringify(blankLayout(kept), null, 2)}\n`;
    if (text !== current) await writeTextFile(path, text, current);
    return;
  }
  const effective = withConfig(project, config);
  const selected = selection ?? selectedPanels(effective, config, shared(panelSelectionKey(effective)));
  const text = `${JSON.stringify(forgeLayout(effective, config, kept, selected), null, 2)}\n`;
  if (text !== current) await writeTextFile(path, text, current);
}

// Shows a project: the layout for it, then the switch (from anywhere but Forge itself).
async function show(project, config) {
  await writeLayout(project, config);
  const now = shared("layout");
  save({ project, ...(now && now !== LAYOUT ? { previous: now } : {}) });
  if (now !== LAYOUT) run("layout.switch", { name: LAYOUT });
}

// Opens the floating Forge for a project (null: the blank canvas) and remembers its id,
// so ctrl-shift-f can close it. Returns the id.
function openFloat(project, config) {
  const effective = project ? withConfig(project, config) : null;
  const selected = effective ? floatSelection(shared(floatPanelKey(effective))) : [];
  const id = openOverlay({ kind: "dialog", ...FLOAT_SIZE,
    layout: floatLayout(effective, config, selected) });
  saveFloat({ open: id });
  return id;
}

function back() {
  const prev = state().previous;
  run("layout.switch", { name: prev && prev !== LAYOUT ? prev : "main" });
}

export default class Forge extends View {
  init(_props, cx) {
    if (props()?.empty) { this.empty = true; this.blank = Boolean(props()?.blank); return; }
    if (props()?.bar) return this.initBar(cx);
    // The launcher: at full size, go back; with the floating Forge open, close it; else open it
    // for the active space's repo (blank canvas when it has none).
    cx.spawn(async (cx) => {
      try {
        if (shared("layout") === LAYOUT) back();
        else if (floatState().open) { const id = floatState().open; saveFloat({ open: null }); closeOverlay(id); }
        else {
          const config = await readConfig();
          const project = await activeSpaceProject(config, (ms) => cx.sleep(ms));
          save({ project });
          openFloat(project, config);
        }
      } catch (e) {
        toast(msg(e), "error");
      }
      closeOverlay(props().overlay);
    });
  }

  // The floating bar's dialog went (Esc, ✕, Close, a reopen): forget it unless a newer one replaced it.
  close(_cx) {
    this.followTimer?.cancel();
    if (this.floating && floatState().open === props()?.overlay) saveFloat({ open: null });
  }

  // ---- the bar ----

  initBar(cx) {
    this.bar = true;
    this.floating = Boolean(props()?.floating);
    if (this.floating) {
      // Follow the active space: when another space is shown, reopen for its repo. Herdr has
      // no space-change event for mods, so this compares the in-memory spaces() each second.
      this.space = spaces().find((s) => s.active)?.id ?? null;
      this.following = false;
      this.followTimer = cx.timer.every(1000, (cx) => this.follow(cx));
    }
    this.config = {};
    this.configReady = false;
    this.picker = false;
    this.panelPicker = false;
    this.panelBusy = false;
    this.panelAt = 0;
    this.panelKeys = cx.focus_handle();
    this.busy = null;   // the key of the row being opened
    // What repo each folder open in a space is in, for the "Other project" list: folder key
    // (machine \t cwd: window.js spaceFolders) -> { at, waiting, ok, fields (RESOLVE's), on }.
    this.known = new Map();
    cx.spawn(async (cx) => { this.config = await readConfig(); this.configReady = true; cx.notify(); });
    this.scan(cx);
  }

  // Looks up the repo of every folder open in a space (each terminal's, window.js
  // spaceFolders) whose entry is missing, stale (SPACES_EVERY, or SPACES_RETRY after a
  // failure), or waiting past RESOLVE_STALL, all at once. A slow look is cut off at
  // RESOLVE_TIMEOUT and an interrupted one is redone after RESOLVE_STALL, so a machine that
  // is away can't hold the list. Runs when the bar starts and each time the picker opens,
  // never from render. The project is made from the fields at render (projectOfFields), so
  // forge.json read later still applies.
  scan(cx) {
    let list, all;
    try { list = spaces() ?? []; all = panes() ?? []; } catch { return; }
    const now = Date.now();
    const folders = new Map();
    for (const sp of list) for (const where of spaceFolders(sp, all)) folders.set(`${where.on ?? ""}\t${where.cwd}`, where);
    for (const key of this.known.keys()) if (!folders.has(key)) this.known.delete(key);
    const due = [];
    for (const [key, where] of folders) {
      const had = this.known.get(key);
      if (had && (had.waiting ? now - had.at < RESOLVE_STALL : now - had.at < (had.ok ? SPACES_EVERY : SPACES_RETRY) * 1000)) continue;
      // A refresh keeps showing what it knew while it looks again.
      const entry = { at: now, waiting: true, ok: false, fields: had?.fields ?? null, on: where.on };
      this.known.set(key, entry);
      due.push([entry, where]);
    }
    if (!due.length) return;
    cx.spawn(async (cx) => {
      const sleep = (ms) => cx.sleep(ms);
      await Promise.allSettled(due.map(async ([entry, where]) => {
        try {
          entry.fields = await withTimeout(resolveFields(where), RESOLVE_TIMEOUT, sleep);
          entry.ok = true;
        } catch { entry.ok = false; } // machine away or timed out: looked up again after SPACES_RETRY
        entry.waiting = false;
        entry.at = Date.now();
        try { cx.notify(); } catch { /* the bar restarted with a new layout */ }
      }));
    });
  }

  // The rows of the "Other project" list (window.js otherProjects) from what scan found, how
  // many spaces it is still looking at, and how many repos it left out for having no
  // GitLab or GitHub remote (none: no remote, or a host forge.json doesn't name).
  otherRows() {
    let list, all;
    try { list = spaces() ?? []; all = panes() ?? []; } catch { list = []; all = []; }
    const entries = [];
    const none = new Set();
    let pending = 0;
    const now = Date.now();
    for (const space of list) {
      let looking = false;
      for (const where of spaceFolders(space, all)) {
        const k = this.known.get(`${where.on ?? ""}\t${where.cwd}`);
        if (!k) continue;
        if (k.waiting && now - k.at < RESOLVE_STALL) looking = true;
        if (!k.fields) continue;
        const project = projectOfFields(k.fields, k.on, this.config);
        if (project?.none) none.add(`${k.on ?? ""}\t${project.top}`);
        entries.push({ space, project });
      }
      if (looking) pending++;
    }
    return { rows: otherProjects(entries, state().project), pending, none: none.size };
  }

  // Shows a row's repo, from the space scan picked (no second look).
  openRow(row, cx) {
    if (this.floating) { this.picker = false; save({ project: row.project }); this.reopen(); return; }
    if (this.panelBusy || this.busy) return;
    this.picker = false;
    this.busy = row.key;
    cx.notify();
    cx.spawn(async (cx) => {
      try {
        await show(row.project, this.config);
      } catch (e) {
        toast(msg(e), "error");
      }
      this.busy = null;
      try { cx.notify(); } catch { /* the bar restarted with the new layout */ }
    });
  }

  panelsFor(project) {
    const effective = withConfig(project, this.config);
    if (this.floating) return floatSelection(shared(floatPanelKey(effective)));
    return selectedPanels(effective, this.config, shared(panelSelectionKey(effective)));
  }

  setPanels(selected, cx) {
    const project = rememberedProject(state().project);
    if (!project || this.panelBusy || this.busy || this.configReady === false) return;
    if (this.floating) { setShared(floatPanelKey(withConfig(project, this.config)), selected); this.reopen(); return; }
    this.panelBusy = true;
    cx.notify();
    cx.spawn(async (cx) => {
      try {
        // The file write is compare-and-swap. Save the preference only after the
        // layout accepted it, so a failed write cannot silently disable a panel.
        await writeLayout(project, this.config, selected);
        setShared(panelSelectionKey(withConfig(project, this.config)), selected);
      } catch (e) {
        toast(`Couldn't update panels: ${msg(e)}`, "error");
      } finally {
        this.panelBusy = false;
        cx.notify();
      }
    });
  }

  // A dialog's layout is fixed once opened: show a change by opening the new dialog, then
  // closing this one.
  reopen() {
    const old = props()?.overlay;
    openFloat(rememberedProject(state().project), this.config);
    if (old != null) closeOverlay(old);
  }

  follow(cx) {
    const now = spaces().find((s) => s.active)?.id ?? null;
    if (now === this.space || this.following) return;
    this.space = now;
    this.following = true;
    cx.spawn(async (cx) => {
      try {
        save({ project: await activeSpaceProject(await readConfig(), (ms) => cx.sleep(ms)) });
        this.reopen();
      } catch (e) {
        toast(msg(e), "error");
        this.following = false;
      }
    });
  }

  // Full size: the Forge layout for the dialog's project, then the dialog goes.
  goFull(cx) {
    const own = props()?.overlay;
    cx.spawn(async () => {
      try { await show(rememberedProject(state().project), this.config); } catch (e) { toast(msg(e), "error"); }
      if (own != null) closeOverlay(own);
    });
  }

  render() {
    const t = theme();
    if (this.empty && this.blank) {
      const n = state().checked ?? 0;
      return v_flex().size_full().p(24).gap(8).bg(t.background).text_color(t.muted)
        .child(div().text_size(14).child("No GitLab or GitHub repo in this space"))
        .child(div().text_size(12).child(n
          ? `Checked ${n} folder${n === 1 ? "" : "s"} (the space's and its terminals'): none is in a repo with a GitLab or GitHub remote, or the look failed. Other project shows another space's repo.`
          : "No space is active. Other project shows another space's repo."));
    }
    if (this.empty) return v_flex().size_full().p(24).gap(8).bg(t.background).text_color(t.muted)
      .child(div().text_size(14).child("No panels selected"))
      .child(div().text_size(12).child("Use Panels in the bar above to add a panel. Removed panels do not poll GitHub."));
    if (!this.bar) return div();
    const s = state(), p = s.project;
    const prev = s.previous && s.previous !== LAYOUT ? s.previous : "main";

    const { rows, pending, none } = this.picker ? this.otherRows() : { rows: [], pending: 0, none: 0 };
    const foot = pending ? `Looking at ${pending} space${pending === 1 ? "" : "s"}…`
      : [rows.length ? null : "No project is open in a space",
        none ? `${none} repo${none === 1 ? "" : "s"} without a GitLab or GitHub remote left out` : null].filter(Boolean).join(" · ") || null;
    const list = v_flex().id("forge-spaces").min_w(240).max_h(360).overflow_y_scrollbar().p(4).gap(1).rounded(6)
      .bg(t.popover).border_1().border_color(t.border).shadow_md()
      .child(div().px(8).py(3).text_size(10.5).text_color(t.dim).child("Choose a project · until the next open"))
      .children(rows.map((row) => h_flex().id(`forge-repo-${row.key}`).gap(8).items_center().px(8).py(4).rounded(4)
        .text_size(12).cursor_pointer().hover((st) => st.bg(t.hover))
        .on_click((_e, cx) => this.openRow(row, cx))
        .child(div().flex_1().min_w(0).truncate().text_color(t.foreground).child(row.label))
        .when(Boolean(row.place), (e) => e.child(div().flex_none().text_size(10.5).text_color(t.muted).child(row.place)))
        .when(row.showHost, (e) => e.child(div().flex_none().text_size(10.5).text_color(t.dim).child(row.host)))
        .child(div().flex_none().text_size(10.5).text_color(t.dim)
          .child(this.busy === row.key ? "opening…" : row.current ? "shown" : row.space.machine ?? "this computer"))))
      .when(Boolean(foot), (e) => e.child(div().px(8).py(3).text_size(10.5).text_color(t.dim).child(foot)));
    const switcher = Popover.new("forge-switch").open(this.picker)
      .on_open_change((o, cx) => { this.picker = o; if (o) this.scan(cx); cx.notify(); })
      .trigger(h_flex().id("forge-switch-trigger").gap(6).items_center().px(8).py(2).rounded(5).cursor_pointer()
        .tooltip("Show another space's repo")
        .border_1().border_color(this.picker ? t.accent : t.border).hover((st) => st.bg(t.hover))
        .child(div().text_size(11.5).text_color(t.muted).child("Other project"))
        .child(div().text_size(9).text_color(t.dim).child("▾")))
      .content(list);

    const selected = p ? this.panelsFor(p) : [];
    const panelDisabled = this.panelBusy || Boolean(this.busy) || this.configReady === false;
    const panelList = v_flex().id("forge-panels-list").min_w(250).p(5).gap(2).rounded(6).track_focus(this.panelKeys)
      .bg(t.popover).border_1().border_color(t.border).shadow_md()
      .on_key_down((e, cx) => {
        const key = e.key ?? e.keystroke;
        if (key === "escape") { this.panelPicker = false; cx.stop_propagation(); cx.notify(); return; }
        if (panelDisabled) return;
        if (key === "up" || key === "down") {
          this.panelAt = (this.panelAt + (key === "down" ? 1 : PANELS.length - 1)) % PANELS.length;
        } else if (key === "enter" || key === "space" || key === " ") {
          this.setPanels(togglePanel(selected, PANELS[this.panelAt].name), cx);
        } else return;
        cx.stop_propagation(); cx.notify();
      })
      .child(div().px(8).py(4).text_size(10.5).text_color(t.dim).child("Add or remove panels · remembered per project"))
      .children(PANELS.map((panel, i) => h_flex().id(`forge-panel-${panel.name}`).h(30).px(8).gap(8).items_center().rounded(4)
        .text_size(12).text_color(t.foreground)
        .when(this.panelAt === i, (e) => e.bg(t.selected))
        .when(panelDisabled, (e) => e.opacity(0.5))
        .when(!panelDisabled, (e) => e.cursor_pointer().hover((s) => s.bg(t.hover))
          .on_click((_e, cx) => { this.panelAt = i; this.setPanels(togglePanel(selected, panel.name), cx); }))
        .child(div().size(14).flex_none().flex().items_center().justify_center().rounded(3).border_1()
          .border_color(selected.includes(panel.name) ? t.accent : t.dim).text_color(t.accent).text_size(10)
          .child(selected.includes(panel.name) ? "✓" : ""))
        .child(div().child(panelLabel(panel, p?.provider)))))
      .child(div().px(8).pt(6).pb(4).text_size(10.5).text_color(t.dim)
        .child(this.configReady === false ? "Loading panel settings…" : this.panelBusy ? "Updating panels…" : "Removed panels stop polling. In-flight requests may finish."));
    const panelPicker = Popover.new("forge-panels").open(this.panelPicker)
      .on_open_change((o, cx) => { this.panelPicker = o; if (o) this.panelKeys.focus(); cx.notify(); })
      .trigger(h_flex().id("forge-panels-trigger").gap(6).items_center().px(8).py(2).rounded(5).cursor_pointer()
        .tooltip("Add or remove dashboard panels. Removed panels stop their GitHub polling.")
        .border_1().border_color(this.panelPicker ? t.accent : t.border).hover((s) => s.bg(t.hover))
        .child(div().text_size(11.5).text_color(t.muted).child(`Panels ${selected.length}/${PANELS.length}`))
        .child(div().text_size(9).text_color(t.dim).child("▾")))
      .content(panelList);

    return h_flex().id("forge-bar").size_full().px(12).gap(10).items_center().bg(t.chrome)
      .border_b(1).border_color(t.border).text_color(t.foreground)
      .child(div().flex_none().text_size(13.5).font_semibold().child("Forge"))
      .child(div().flex_none().text_size(13).text_color(t.foreground).max_w(360).truncate().child(p?.repo ?? "No project yet"))
      .when(Boolean(p) && p.host !== "gitlab.com", (e) => e.child(div().flex_none().text_size(11).text_color(t.dim).child(p.host)))
      .when(Boolean(p), (e) => e.child(pill(t, p.on ?? "this computer")))
      .child(switcher)
      .when(Boolean(p), (e) => e.child(panelPicker))
      .child(div().flex_1())
      .child(div().flex_none().text_size(11).text_color(t.dim).child("ctrl-shift-f"))
      .when(this.floating, (e) => e
        .child(button(t, "forge-full", "Full size", (cx) => this.goFull(cx), { tone: "primary", tooltip: "Show Forge over the whole window" }))
        .child(button(t, "forge-close", "Close", () => closeOverlay(props().overlay), { tooltip: "Close Forge (Esc)" })))
      .when(!this.floating, (e) => e
        .child(button(t, "forge-back", `Back to ${prev}`, () => back(), { tooltip: "Leave Forge (ctrl-shift-f)" })));
  }
}
