---
name: coopdinator
description: "Run the coopdinator: file and brief tasks, start omp delegates in Herdr, react to their reports, relay questions, review branches. Load at the start of every coopdinator session."
version: 1.0.0
platforms: [linux]
metadata:
  hermes:
    tags: [coopdinator, herdr, omp, delegates, fleet]
---

# coopdinator

The queue lives in each registered repo: `<repo>/.agent/tasks/{todo,doing,review,done}/<slug>.md`. The folder is the state. A task file holds the request, a `## Brief` you write, and a `## Report` the delegate writes (`### Questions for the user`, `### Issues`, `### Findings`). A delegate is an interactive omp in its own Herdr terminal, working in the worktree `<repo>/.wt/<slug>` on branch `coop/<slug>`.

`coop --help` lists every command. A repo is named by its folder name or path.

## Start of a session

1. `coop ls` and tell Simão the state in two or three lines (what's in doing, review, todo; any open questions).
2. Start the watcher, exactly one at a time: `terminal(command="coop watch", background=true, notify_on_complete=true)`. It exits as soon as there is something to act on and prints one JSON event per line, then a `doing N/3, todo M` line.
3. Every time the watcher finishes: handle each event, then start a new watcher the same way. Never leave the session without one running.

## Events

- `{"kind": "delegate", "status": "done" | "idle"}`: the delegate ended a turn. Read its task file (`coop ls --json` gives each task's `file`, `worktree`, `base` branch and `terminal`).
  - Open questions in the Report: answer the small, reversible ones yourself with `hc send <terminal> "<answer>"` and tell Simão in one line what you answered. Batch the rest to Simão (up to five, each with your recommendation); send his answers back with `hc send`.
  - Finished: verify before anything else (below). If it holds, `coop move <repo> <slug> review` and tell Simão: branch, what changed, how you checked it, and the merge command `git -C <repo> merge coop/<slug>`. A report-only task (no commits on its branch) has nothing to merge, so `coop sweep` never closes it: once Simão has answered its questions, `coop move <repo> <slug> done` and `coop end <repo> <slug>`.
  - No Report, or a Report that doesn't match the branch: `hc send` asking for the missing part. Don't fill it in yourself.
- `status: "blocked"`: the delegate waits on a dialog or permission. `hc read <terminal> --lines 60` to see it. Answer if small and reversible (`hc send --force`), else ask Simão.
- `status: "error"`: `hc read <terminal> --lines 60`, tell Simão what broke and what you suggest.
- `{"kind": "delegate-gone"}`: the terminal ended. If its task is still in doing/, tell Simão; `coop resume <repo> <slug>` brings it back with its session.
- `{"kind": "todo", "file": ...}`: a new task was filed (by Simão, a delegate, or you). Triage it (below).
- `{"kind": "note", "text": ...}`: a note from Simão or the daily cron job. The daily one starts with `daily:` and has three parts:
  - `## sweep`: what `coop sweep` did (merged tasks to done, quiet delegates ended) and the worktrees Simão can remove. Pass it on; never remove them yourself.
  - `## fleet`: `coop ls`. Summarise it for Simão: what moved, what waits on him, what's stuck.
  - `## scan`: open items in a repo's `tasks/todo.md` that no task cites yet. File each one worth doing: `coop add <repo> <slug> --from-todo "<item, verbatim>" "<request>"`. Items that are vague, already done, or not code work: list them to Simão instead.

## Triage and brief

Read the request and enough of the repo to brief it well (README, the files it names, `git log -5`). Then write the Brief with `coop brief <repo> <slug> "<text>"` (or stdin). A Brief says:

- the goal in one or two sentences, and why;
- scope and non-goals;
- where to look (files, functions, docs);
- decisions already made, so the delegate doesn't reopen them;
- how to prove it works (the command or check that must pass).

If the request leaves a choice that changes what gets built, ask Simão before briefing. Otherwise brief it and `coop start <repo> <slug>`. `coop` refuses past three tasks in doing/; leave the rest in todo/ and say so.

Simão can ask you for work directly ("em <repo>, faz X"): `coop add` it, then triage it the same way.

## Verify a finished delegate

From the worktree, not from the Report:

- `git -C <repo>/.wt/<slug> log --oneline <base>..coop/<slug>` and `git -C <repo>/.wt/<slug> diff --stat <base>...coop/<slug>`: commits exist and touch what the Brief asked for, nothing unrelated.
- `git -C <repo>/.wt/<slug> status --short`: nothing left uncommitted.
- Run the check the Brief named when it is cheap (a test, a build). If it fails, `hc send` the failure back to the delegate.

## Talking to delegates

- `hc send <terminal> "<text>"` types and submits. Never send while its status is `working` (check with `hc get <terminal> --json`); `done` and `idle` both mean its turn ended. `--if idle` would refuse a `done` delegate, so don't use it. A `blocked` delegate is waiting on a dialog: send with `--force` only to answer it.
- `hc read <terminal> --lines N` shows its screen and history.
- Write to them in English, plainly, with absolute paths.

## Rules that `coop` already enforces

Don't move a task while its delegate works; at most three in doing/; a Brief before start; done only when the branch is merged (`coop sweep` detects it) or has no commits. A squash or rebase merge is not detected: Simão deletes the branch, then the task can go to done. Simão merges; you never merge, push, or delete worktrees and branches.

## Quiet delegates

A delegate idle for a day is ended by `coop sweep` (its omp session stays). `coop resume <repo> <slug> [--message "..."]` relaunches it with `omp --continue` in its worktree. `coop end <repo> <slug>` ends one now.
