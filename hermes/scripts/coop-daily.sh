#!/usr/bin/env bash
# Daily coopdinator run (Hermes cron job, no agent): sweep, fleet status and the open
# tasks/todo.md items no task cites yet, left as one note that wakes the coordinator.
# Prints nothing, so the cron job delivers nothing.
set -euo pipefail
export PATH="$HOME/.local/bin:$HOME/.nix-profile/bin:$PATH"
coop note "daily:
## sweep
$(coop sweep)
## fleet
$(coop ls)
## scan
$(coop scan)" >/dev/null
