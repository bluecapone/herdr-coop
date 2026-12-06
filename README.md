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
| Inbox | shows `cc-inbox`: blocked agents (with their question and options), finished ones to review, failed CI, review requests |
| Tasks | shows `cc-tasks`: the shown space's tabs in git repos, each with its changes, commits and PR (the task summary needs Command Center's Claude Code hook, not installed) |
| Files | shows `filetree` in the right panel (in place of Power Tools' `file-explorer`) |
| Git, Search | show `git-panel`, `project-search` in the right panel (Power Tools) |
| CI | shows `ci-dash` (GitHub Actions runs, dispatch, artifacts of the focused repo) in the right panel |
| Browser | splits a pane to the right running `terminal-browser` (its graphics check skipped with `PIXEL_SKIP_GRAPHICS_CHECK=1`: a new Herdr pane answers it after the 500 ms it waits) |
| Markdown | opens `markdown-panel` as a window |
| Forge | opens `forge-window` (PRs, CI, issues, milestones, runners, velocity) |
| Skillshare | shows or hides the `skillshare-panel` column |

Its "+" opens `open-with` (open the pane's folder in an editor).

**Board:** the terminals sit in a `center` stack with `cc-board`, a board of every agent's work (Needs you, In progress,
In review, Todo). A **Terminals | Board** switch (`coop-center-toggle`) sits at the top of the Agents list.

**Command Center data:** `cc-status` runs hidden in a 0 px block at the bottom of `work`; it is Command Center's only
fetcher (`gh` for PRs and CI every 3 minutes, `hc read` for a blocked agent's question) and fills the shared `cc.*` state
that Board, Inbox and Tasks read. Its settings are `~/.config/herdr-app/command-center.json`: Linear, Slack, the standup
and Claude usage are off (Linear, Slack and the standup are headless `claude -p` runs on a schedule; Claude usage reads
the macOS Keychain). Patches, marked `herdr-coop patch`: `xdg-open` and `wl-copy` off macOS, and omp's question read
from inside its prompt box rather than its footer.

**Agents list:** `coopdinator-agents` in place of Power Tools' `mark-agents-unread` (no unread marks): pinned
agents first in the order you drag them, their sub-agents nested under them, a colour per agent (right-click: Pin,
Color; kept on the terminal as the `herdr.color` label), tabs without an agent under "n tabs" / "Other tabs", and a +
that starts an agent in a chosen space. Its counts come from terminal labels set by petekp's `inbox` Claude Code plugin
(not installed); its Cmd-K jumper has no key here, and the tab bar never hides (no `tabBarBlock` prop).
Under the agents, **Delegates**: coop's delegates from the files `coop daemon` keeps in `~/.local/state/coopdinator`
(`$XDG_STATE_HOME`), watched, each with its state colour, how long it has been in that state and its report, and the
todo · doing · review counts per repo from `coop ls --json`. Click a delegate to take it over in a new tab
(`coop attach`); right-click: Open interactively, Send message… (`coop send`), End… (asks, then `coop end`).
"Coordinator" opens a tab running `omp "/coop on"`.

**Sidebar, above the footer:** a "Power Tools Settings" row opens that dialog (`coop-button`, this repo's own
one-button-one-command mod: `props` = `icon`, `text`, `label`, `command`, `args`, `hairline`).

**Prompts row**, above the status row: `coop-prompts` buttons that type their text into the focused terminal and
press Enter (`hc send`): "whats next?", "status", "continue". Change them in the layout's `prompts-row` props
(`prompts: [{ text, label? }]`).

**Status row:** `session-bar` in place of Power Tools' status block: folder, branch, ahead/behind, changed/staged/conflicted files, stashes.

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
| `open-with` | [jlopezlira/herdr-kanso](https://github.com/jlopezlira/herdr-kanso), plus `spf` (superfile, with its logo from superfile.dev as `spf.svg`) in its split list (search `herdr-coop patch` in `main.js`) | Apache-2.0 |
| `filetree`, `file-icons`, `ci-dash`, `session-bar` | [cybertron288/herdr-mods](https://github.com/cybertron288/herdr-mods) | MIT |
| `cc-board`, `cc-inbox`, `cc-tasks`, `cc-status`, `cc-start`, `cc-handoff`, `cc-settings`, `cc-standup` | [digitaltracer/herdr-plugins](https://github.com/digitaltracer/herdr-plugins) (Command Center), patched | MIT |
| `forge-*` (7) | own | |
| `coopdinator-agents` | [petekp/coordinator](https://github.com/petekp/coordinator) `herdr/` @ f4557f1, without its fleet-watcher idle rule, plus the `coop.todo` count | MIT |
| `spaces-sidebar` | [stefanoginella/herdr-powertools](https://github.com/stefanoginella/herdr-powertools) @ 343d2a1, its header's + makes the new space in the shown space's folder (search `herdr-coop patch` in `main.js`) | Apache-2.0 |
| `coop-button`, `coop-tab-button`, `coop-center-toggle`, `coop-prompts` | own (`coop-center-toggle`'s icons are Command Center's) | |

`better-icons` isn't in the layout: only munza's `better-files` reads it. `file-icons` isn't either, but `filetree` draws its icons from `mods/file-icons/icons/`.

Not vendored: the other Power Tools mods and `pluck` ([rmarganti/herdr-app-pluck](https://github.com/rmarganti/herdr-app-pluck), a Rust tool with a mod).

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

## coopdinator

A coordinator for a fleet of omp or pi delegates. The coordinator is an omp (or pi) session with the `coop` extension
(`omp/extensions/coop.ts`) switched on; its tool is `coop` (Rust, `coop/`). Herdr is not involved: the
`coopdinator-agents` mod reads the state files in `~/.local/state/coopdinator`.

- Coordinator: `/coop on` in a session (or `omp "/coop on"`) loads the `coopdinator` skill and runs `coop watch --follow
  --owner <session id>` in the background; each event arrives as a follow-up message. Several sessions can be on at
  once: each gets the events of the delegates it last started, resumed or messaged (`coop start|resume|send` record it
  as the delegate's `owner`). The main session (the first one on; the next takes over when it stops) also gets new
  tasks, notes and the events of delegates whose session is off, and once a day after 09:00 leaves a daily note (sweep,
  fleet, `tasks/todo.md` items no task cites yet). `/coop off` stops it.
- Queue: each registered repo (`coop repo add <path>`) keeps `.agent/tasks/{todo,doing,review,done}/<slug>.md`. The
  folder is the state; the file holds the request, a `## Brief` and the delegate's `## Report` (Questions for the user,
  Issues, Findings). Anyone files work with `coop add`; only the coordinator moves files. `coop add <repo> --verify
  <slug>` files a verifier task `v-<slug>`.
- Delegates: `coop daemon` (the `coop-daemon` systemd user service) holds them: `omp` or `pi` in RPC mode
  (`COOP_DELEGATE=1`), in the worktree `.wt/<slug>` on branch `coop/<slug>`, at most ten at once, 90 minutes per turn.
  `coop start <repo> <slug>` starts one, `coop send <repo> <slug>` steers it, and the delegate ends its turn with
  `coop report done|blocked`. `coop attach <repo> <slug>` takes a delegate over in your terminal (aborting a running
  turn); quitting hands it back. Sessions live in `~/.local/state/coopdinator/sessions`, so a restarted daemon resumes
  the delegates that were working. You merge; `coop sweep` then moves the task to `done/`.

`~/nix-config` installs `coop` and the service from this flake (input `herdr-coop`) and links the extension into
`~/.omp/agent/extensions` and `~/.pi/agent/extensions`.

## Updating the layout

`layouts/herdr-coop.json` was generated from `herdr-powertools.json`. When Power Tools changes its layout,
redo the same edits: `tabs` block → `better-tabs` with the buttons above, wrapped in `tabs-row` after the `map-button` block,
a hidden `skillshare-panel` column after `sheet`,
a 28 px `prompts-row` (`coop-prompts`) before `status-row`, a 36 px `powertools-settings-button` block (`coop-button`) above `sidebar-footer`, the `agents` block's mod → `coopdinator-agents`, and the `pluck` and `better-alerts` floats.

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
