// The coop fleet as `coop daemon` (its delegate files) and `coop ls --json` (the queue) describe it.
// No herdr imports, so node can load it.

// Most urgent first: these wait on someone.
const ORDER = ["blocked", "error", "done", "working", "idle", "gone"];
export const QUEUE = ["todo", "doing", "review"];

// Delegate files' text (`<state dir>/delegates/<repo-name>__<slug>.json`): those that don't parse dropped.
export function parseDelegates(texts) {
  const rank = (d) => (ORDER.includes(d.state) ? ORDER.indexOf(d.state) : ORDER.length);
  return texts
    .flatMap((text) => {
      try {
        const d = JSON.parse(text);
        return typeof d?.repo === "string" && typeof d?.slug === "string" ? [d] : [];
      } catch {
        return [];
      }
    })
    .sort((a, b) => rank(a) - rank(b) || a.repo.localeCompare(b.repo) || a.slug.localeCompare(b.slug));
}

// todo/doing/review counts per repo from `coop ls --json` rows; repos with none left out.
export function queueCounts(rows) {
  const out = new Map();
  for (const r of Array.isArray(rows) ? rows : []) {
    if (!QUEUE.includes(r?.state)) continue;
    const c = out.get(r.repo) ?? { todo: 0, doing: 0, review: 0 };
    c[r.state]++;
    out.set(r.repo, c);
  }
  return out;
}

export const repoName = (repo) => repo.replace(/\/+$/, "").split("/").pop();

// How long since an ISO time ("5m", "3h", "2d"); one without an offset is local time, as Date.parse reads it.
export function ago(since, now) {
  const s = (now - Date.parse(since)) / 1000;
  if (!Number.isFinite(s)) return "";
  return s < 60 ? "now" : s < 3600 ? `${Math.floor(s / 60)}m` : s < 86400 ? `${Math.floor(s / 3600)}h` : `${Math.floor(s / 86400)}d`;
}
