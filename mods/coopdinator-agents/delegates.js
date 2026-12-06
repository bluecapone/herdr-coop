// Coop delegates: headless omp/pi children of `coop daemon`, read from its state dir
// (`$XDG_STATE_HOME/coopdinator`: delegates/*.json, events.jsonl, repos.json), with the queue per repo
// from `coop ls --json`. Every action runs `coop`.

import { div, svg } from "gpui-kit";
import { v_flex, h_flex, InputState, Input } from "gpui-base";
import { exec, readTextFile, watchFolder, run, notify, openOverlay, closeOverlay, props, checking } from "herdr";
import { QUEUE, ago, parseDelegates, queueCounts, repoName } from "./coop.js";

const MOD = "coopdinator-agents";
// The queue lives in each repo's .agent/tasks/, outside the watched state dir (and git-excluded, so unwatchable on Linux).
const POLL_MS = 60_000;
const MENU_ROW = 31;

const stateColor = (t, state) => ({ working: t.working, blocked: t.blocked, error: t.blocked, done: t.done, idle: t.idle }[state] ?? t.dim);

export function initDelegates(view, cx) {
  view.coop = { delegates: [], queue: new Map() };
  if (checking()) return;
  cx.spawn(async (cx) => {
    const r = await exec("sh", ["-c", 'printf %s "${XDG_STATE_HOME:-$HOME/.local/state}/coopdinator"']).catch(() => null);
    if (r?.code !== 0 || !r.stdout) return;
    view.coop.dir = r.stdout;
    await exec("mkdir", ["-p", r.stdout]).catch(() => null);
    loadCoop(view, cx);
    try { for (;;) { await watchFolder(view.coop.dir); loadCoop(view, cx); } } catch {}
  });
  cx.timer.every(POLL_MS, (cx) => loadCoop(view, cx));
}

function loadCoop(view, cx) {
  const c = view.coop;
  if (!c.dir) return;
  if (c.loading) { c.again = true; return; }
  c.loading = true;
  cx.spawn(async (cx) => {
    try {
      const dir = `${c.dir}/delegates`;
      const [ls, queue] = await Promise.all([
        exec("ls", [dir]).catch(() => null),
        exec("coop", ["ls", "--json"]).catch(() => null),
      ]);
      const files = ls?.code === 0 ? ls.stdout.split("\n").filter((f) => f.endsWith(".json")) : [];
      c.delegates = parseDelegates(await Promise.all(files.map((f) => readTextFile(`${dir}/${f}`).catch(() => null))));
      if (queue?.code === 0) {
        try { c.queue = queueCounts(JSON.parse(queue.stdout)); } catch {}
      }
    } finally {
      c.loading = false;
      if (c.again) { c.again = false; loadCoop(view, cx); }
      cx.notify();
    }
  });
}

async function coop(args) {
  const r = await exec("coop", args).catch((e) => ({ code: 1, stdout: "", stderr: String(e?.message ?? e) }));
  if (r.code) notify({ title: `coop ${args[0]} failed`, body: (r.stderr || r.stdout).trim(), level: "error" });
}

// A new terminal that takes the delegate over interactively.
const attach = (d) => run("tab.new", { name: d.slug, folder: `${d.repo}/.wt/${d.slug}`, argv: ["coop", "attach", d.repo, d.slug] });
const pick = (d) => ({ repo: d.repo, slug: d.slug });

// One delegate: click attaches, right-click opens its menu. `nested` indents it under its coordinator's row.
export function delegateRow(t, d, now, nested = false) {
  const report = d.report?.trim();
  const preview = report?.split("\n").find((l) => l.trim() && !l.startsWith("#"))?.trim();
  return h_flex().id(`coop-${d.repo}-${d.slug}`).px(8).when(nested, (el) => el.pl(39)).h(40).flex_none().gap(9).items_center().rounded(8).cursor_pointer()
    .hover((s) => s.bg(t.hover))
    .tooltip(report || d.state)
    .on_click(() => attach(d))
    .on_mouse_down("right", (_e, cx) => {
      cx.stop_propagation();
      openOverlay({ mod: MOD, kind: "popup", at: "pointer", width: 180, height: 10 + 3 * MENU_ROW, props: { delegateMenu: pick(d) } });
    })
    .child(div().size(7).mx(3).flex_none().rounded(4).bg(stateColor(t, d.state)))
    .child(v_flex().flex_1().min_w(0).justify_center()
      .child(h_flex().gap(6).items_center()
        .child(div().flex_shrink(1).min_w(0).truncate().text_size(13.5).text_color(d.state === "gone" ? t.muted : t.foreground).child(d.slug))
        .child(div().flex_1().min_w(0).truncate().text_size(10).text_color(t.dim).child(repoName(d.repo)))
        .child(div().flex_none().text_size(10).text_color(t.dim).child(ago(d.since, now))))
      .child(div().truncate().text_size(11).text_color(t.muted).child(preview || d.state)));
}

// The section under the agents: a header with the coordinator button, the queue per repo, a row per
// delegate whose coordinator (`terminal`) isn't among `listed`, the terminals with an agent row.
export function delegatesRows(t, view, listed) {
  const { delegates, queue } = view.coop;
  const now = Date.now();
  const header = h_flex().id("coop-header").px(8).pt(12).h(38).flex_none().items_center().justify_between()
    .child(div().text_size(11.5).font_medium().text_color(t.dim).child("Delegates"))
    .child(div().id("coop-coordinator").text_size(11).text_color(t.dim).cursor_pointer()
      .hover((s) => s.text_color(t.foreground))
      .tooltip("Start a coordinator: omp running /coop on")
      .on_click(() => run("tab.new", { name: "coop", argv: ["omp", "/coop on"] }))
      .child("Coordinator"));
  const queueRows = [...queue].map(([repo, c]) => h_flex().id(`coop-queue-${repo}`).px(8).h(22).flex_none().gap(8).items_center().text_size(11.5)
    .child(div().flex_1().min_w(0).truncate().text_color(t.muted).child(repoName(repo)))
    .child(div().flex_none().text_color(t.dim).child(QUEUE.map((s) => `${c[s]} ${s}`).join(" · "))));
  const empty = !delegates.length && !queue.size
    ? [div().px(8).pb(6).text_size(12).text_color(t.dim).child("No delegates.")]
    : [];
  return [header, ...queueRows, ...delegates.filter((d) => !listed.has(d.terminal)).map((d) => delegateRow(t, d, now)), ...empty];
}

const menuItem = (t, id, glyph, label, click) => h_flex().id(id).h(MENU_ROW).px(8).gap(9).rounded(7).items_center().text_color(t.foreground)
  .hover((el) => el.bg(t.hover))
  .on_click(click)
  .child(svg(`mods/workspace-chrome/${glyph}.svg`).size(14).flex_none().text_color(t.muted))
  .child(div().flex_1().child(label));

// Right-click on a delegate: open it here, send it a message, or end it.
export function delegateMenu(t) {
  const d = props().delegateMenu;
  const then = (fn) => () => { closeOverlay(props().overlay); fn(); };
  return v_flex().w_full().p(5).bg(t.popover).text_size(12.8)
    .child(menuItem(t, "coop-open", "terminal", "Open interactively", then(() => attach(d))))
    .child(menuItem(t, "coop-send", "square-pen", "Send message…", then(() =>
      openOverlay({ mod: MOD, kind: "popup", at: "pointer", width: 340, height: 52, props: { delegateSend: d } }))))
    .child(menuItem(t, "coop-end", "x", "End…", then(() =>
      openOverlay({ mod: MOD, kind: "dialog", width: 340, height: 132, props: { delegateEnd: d } }))));
}

export function initSend(view, cx) {
  const { repo, slug } = props().delegateSend;
  view.message = InputState.new({ placeholder: `Message to ${slug}` });
  view.message.on("submit", () => {
    const text = view.message.value().trim();
    if (!text) return;
    closeOverlay(props().overlay);
    coop(["send", repo, slug, text]);
  });
  view.message.focus();
  cx.timer.after(600, () => view.message.focus());
}

// The message box: Enter sends with `coop send`, Esc closes.
export const delegateSend = (t, view) => h_flex().size_full().p(6).bg(t.popover)
  .child(h_flex().h(36).flex_1().px(8).items_center().rounded(7).border_1().border_color(t.accent).bg(t.background)
    .child(Input.new(view.message).flex_1().h_full().text_size(12.8).text_color(t.foreground)));

// Asks before `coop end`.
export function delegateEnd(t) {
  const { repo, slug } = props().delegateEnd;
  const close = () => closeOverlay(props().overlay);
  const button = (id, label, primary, click) => div().id(id).px(12).py(5).rounded(7).cursor_pointer().text_size(12.5)
    .bg(primary ? t.solid : t.raised).text_color(primary ? t.solid_foreground : t.foreground)
    .hover((s) => s.opacity(0.85))
    .on_click(click)
    .child(label);
  return v_flex().size_full().p(16).gap(8).bg(t.popover)
    .child(div().text_size(14).font_semibold().text_color(t.foreground).child(`End ${slug}?`))
    .child(div().flex_1().text_size(12.5).text_color(t.muted).child(`Its process in ${repoName(repo)} stops; coop resume brings its session back.`))
    .child(h_flex().gap(8).justify_end()
      .child(button("coop-end-cancel", "Cancel", false, close))
      .child(button("coop-end-ok", "End", true, () => { close(); coop(["end", repo, slug]); })));
}
