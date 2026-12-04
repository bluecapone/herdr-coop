# Herdr Coop

A personal [Herdr](https://herdr.dev) layout: the [Herdr Power Tools](https://github.com/stefanoginella/herdr-powertools)
layout, with [Better Tabs](https://github.com/munza/herdr-mods) as the tab bar and community mods behind its buttons.

## What it changes from Power Tools

**Left of the tabs:** a **Map** button (`coop-tab-button`) opens Agenttrail Map in a tab of its own, or goes to
the space's Map tab if there is one. The tab has `autostart`: when Map isn't running for the repo it follows, it
starts it once, hidden (`hc run`, no tab; `npx -y agenttrail@0.4.1 <repo> --no-open`), and closing the Map tab
ends the Maps it started.

**Tab bar:** `better-tabs` in place of `tabs-names`, with these buttons:

| Button | Does |
|---|---|
| Asks | shows `asks` in the right panel: one card per question an agent is waiting on (permission dialogs, option menus, plain-text questions); answering on the card types the answer into that agent |
| Files | shows `filetree` in the right panel (in place of Power Tools' `file-explorer`) |
| Git, Search | show `git-panel`, `project-search` in the right panel (Power Tools) |
| CI | shows `ci-dash` (GitHub Actions runs, dispatch, artifacts of the focused repo) in the right panel |
| Browser | splits a pane to the right running `terminal-browser` (its graphics check skipped with `PIXEL_SKIP_GRAPHICS_CHECK=1`: a new Herdr pane answers it after the 500 ms it waits) |
| Markdown | opens `markdown-panel` as a window |
| Forge | opens `forge-window` (PRs, CI, issues, milestones, runners, velocity) |
| Skillshare | shows or hides the `skillshare-panel` column |

Its "+" opens `open-with` (open the pane's folder in an editor).

**Sidebar, above the footer:** a "Power Tools Settings" row opens that dialog (`coop-button`, this repo's own
one-button-one-command mod: `props` = `icon`, `text`, `label`, `command`, `args`, `hairline`).

**Status row:** `session-bar` in place of Power Tools' status block: folder, branch, ahead/behind, changed/staged/conflicted files, stashes.

**Asks detection:** `asks-engine`, in a 0 px block at the bottom of `work`, runs herdr-agent-ask's engine every second. Upstream runs it inside
`tabs-asks`, its clone of Herdr's tab bar, which also shows and hides the right panel per space; herdr-coop keeps better-tabs, so
`asks-engine` hosts the engine alone (`engine.js`, `parse.js`, `state.js` are upstream's, unchanged). Not taken: `spaces-asks`
(per-space counts in the sidebar) and the count badge on the button. Plain-text questions at the end of a turn are classified
with `claude -p --model haiku`; `"trailing_questions": false` in `~/.config/herdr-app/asks.json` turns that off. Answers
are logged to `~/.config/herdr-app/decisions/<space>.md`.

**Floating:** `pluck` and `better-alerts` (system notifications via `notify-send` when an agent is blocked or done).

Everything else (sidebar, usage widget, agents list, pane headers, status row) is the Power Tools layout as of
`stefanoginella/herdr-powertools@343d2a1`.

## Mods in this repo

Copies, not forks: update them from their source.

| Mods | Source | License |
|---|---|---|
| `better-tabs`, `better-alerts`, `better-icons` | [munza/herdr-mods](https://github.com/munza/herdr-mods) | Apache-2.0 |
| `agenttrail` | [sodiumsun/agenttrail](https://github.com/sodiumsun/agenttrail), plus an `autostart` prop (search `herdr-coop patch` in `main.js`) | MIT |
| `skillshare` | [runkids/skillshare](https://github.com/runkids/skillshare) | MIT |
| `markdown-panel` | [h0ru5/herdr-md-review](https://github.com/h0ru5/herdr-md-review) | Apache-2.0 |
| `open-with` | [jlopezlira/herdr-kanso](https://github.com/jlopezlira/herdr-kanso) | Apache-2.0 |
| `filetree`, `file-icons`, `ci-dash`, `session-bar` | [cybertron288/herdr-mods](https://github.com/cybertron288/herdr-mods) | MIT |
| `asks`, `asks-engine` (engine files) | [sachin-philip/herdr-agent-ask](https://github.com/sachin-philip/herdr-agent-ask) | MIT |
| `forge-*` (7) | own | |
| `coop-button`, `coop-tab-button`, `asks-engine/main.js` | own | |

`better-icons` isn't in the layout: only munza's `better-files` reads it. `file-icons` isn't either, but `filetree` draws its icons from `mods/file-icons/icons/`.

Not vendored: the Power Tools mods and `pluck` ([rmarganti/herdr-app-pluck](https://github.com/rmarganti/herdr-app-pluck), a Rust tool with a mod).

## Install

```sh
# 1. Power Tools mods
git clone https://github.com/stefanoginella/herdr-powertools ~/herdr-powertools
python3 ~/herdr-powertools/docs/sync-mods.py

# 2. pluck: follow rmarganti/herdr-app-pluck's README

# 3. This layout and its mods (copies: Herdr doesn't reload mods reached through a symlink)
cp layouts/herdr-coop.json ~/.config/herdr-app/layouts/
cp -r mods/* ~/.config/herdr-app/mods/
for m in mods/*; do herdr-app check ~/.config/herdr-app/$m; done

herdr-app do layout.switch '{"name":"herdr-coop"}'
```

`ctrl-shift-l` switches back to another layout.

## Updating the layout

`layouts/herdr-coop.json` was generated from `herdr-powertools.json`. When Power Tools changes its layout,
redo the same edits: `tabs` block → `better-tabs` with the buttons above, wrapped in `tabs-row` after the `map-button` block,
a hidden `skillshare-panel` column after `sheet`,
a 36 px `powertools-settings-button` block (`coop-button`) above `sidebar-footer`, and the `pluck` and `better-alerts` floats.

## Claude limits in the usage widget

Agent Usage reads Claude's limits from `~/.claude/statusline/.usage-cache.json`, which Power Tools doesn't
ship a writer for. `bin/claude-usage-statusline` is one: a Claude Code status line that saves the
`rate_limits` Claude Code gives it (5-hour and 7-day, subscribers only) in that file's format, keeping each
session's last reading (`week.seen`) so a reset of the limit is told apart from an idle session. It prints
`5h 12% · 7d 40%`. Turn it on in `~/.claude/settings.json`:

```json
"statusLine": { "type": "command", "command": "/path/to/herdr-coop/bin/claude-usage-statusline", "padding": 0 }
```

The file fills after each session's next reply.

## Requirements

`rg`, `node`, `gh` (Power Tools); `glab` or `gh` (Forge); `notify-send` (better-alerts on Linux); `skillshare` CLI; `terminal-browser` (Browser button); `python3` (the status line).
