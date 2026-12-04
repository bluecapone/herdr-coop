# Herdr Coop

A personal [Herdr](https://herdr.dev) layout: the [Herdr Power Tools](https://github.com/stefanoginella/herdr-powertools)
layout plus five community mods.

## What it adds to Power Tools

| Mod | Source | Where | How to open |
|---|---|---|---|
| `agenttrail` | [sodiumsun/agenttrail](https://github.com/sodiumsun/agenttrail) (MIT) | `agenttrail-panel` column, right of the terminals, hidden | `ctrl-shift-y` (`layout:herdr-coop` key) |
| `skillshare` | [runkids/skillshare](https://github.com/runkids/skillshare) (MIT) | `skillshare-toggle` on the left of the tab bar; `skillshare-panel` column, hidden | the toggle button |
| `better-alerts` | [munza/herdr-mods](https://github.com/munza/herdr-mods) (Apache-2.0) | empty floating block | system notifications via `notify-send` when an agent is blocked or done |
| `markdown-panel` | [h0ru5/herdr-md-review](https://github.com/h0ru5/herdr-md-review) (Apache-2.0) | overlay window, not in the layout | `ctrl-shift-m` / `mod.open:markdown-panel` |
| `better-icons` | [munza/herdr-mods](https://github.com/munza/herdr-mods) (Apache-2.0) | not in the layout | icon library: only read by munza's `better-files`; Power Tools' `file-explorer` has its own icons |

Everything else (sidebar, tab bar, editor, files, search, git, usage) is the Power Tools layout as of
`stefanoginella/herdr-powertools@343d2a1`.

## Install

```sh
# 1. Power Tools mods (they are not vendored here)
git clone https://github.com/stefanoginella/herdr-powertools ~/herdr-powertools
python3 ~/herdr-powertools/docs/sync-mods.py

# 2. This layout and its extra mods (copies: Herdr doesn't reload mods reached through a symlink)
cp layouts/herdr-coop.json ~/.config/herdr-app/layouts/
cp -r mods/* ~/.config/herdr-app/mods/
for m in mods/*; do herdr-app check ~/.config/herdr-app/$m; done

# 3. Key for the agenttrail column, merged into ~/.config/herdr-app/keys.json
#    "layout:herdr-coop": { "ctrl-shift-y": { "command": "layout.toggle", "args": { "id": "agenttrail-panel" } } }

herdr-app do layout.switch '{"name":"herdr-coop"}'
```

`ctrl-shift-l` switches back to another layout.

## Updating

The mods in `mods/` are copies of upstream. Update them from their repos, not by editing them here.
`layouts/herdr-coop.json` was generated from `herdr-powertools.json`: when Power Tools changes its layout,
rebuild by adding the same nodes (`tabs-row` with `skillshare-toggle`, `agenttrail-panel`,
`skillshare-panel`, the `better-alerts` float).

## Requirements

`rg`, `node`, `gh` (Power Tools); `notify-send` (better-alerts on Linux); `skillshare` CLI (skillshare panel).
