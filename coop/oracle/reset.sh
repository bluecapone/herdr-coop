#!/bin/sh
# Builds the fixture in the case folder: repos alpha (main), beta (master), delta (trunk, no default
# branch coop knows), gamma (unregistered) and the state dirs the cases point XDG_STATE_HOME at.
set -e
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t
export GIT_AUTHOR_DATE=2026-01-01T00:00:00Z GIT_COMMITTER_DATE=2026-01-01T00:00:00Z
rm -rf alpha beta gamma delta plain state state2 state3 stated /tmp/coop-oracle-note
root=$PWD

repo() { # repo <name> <branch>
	git init -q -b "$2" "$1"
	echo "# $1" >"$1/README.md"
	git -C "$1" add README.md
	git -C "$1" commit -q -m init
}
task() { # task <repo> <state> <slug> <text>
	mkdir -p "$1/.agent/tasks/$2"
	printf '%s' "$4" >"$1/.agent/tasks/$2/$3.md"
}

repo alpha main
mkdir -p alpha/tasks
printf '# todo\n\n- [ ] item one\n- [x] item closed\n* [ ] item cited  \n- [ ] item merged\n  - [ ] nested é item\n' >alpha/tasks/todo.md
task alpha todo a '# a

Do a.
'
task alpha todo cited '# cited

Do the cited item.

Source: tasks/todo.md: item cited
'
task alpha doing b '# b

Do b.

## Brief
Old plan.

## Report

### Questions for the user
- why?

### Issues
- none

### Findings
- found one
- found two
'
task alpha review merged-c '# merged-c

Do c.

Source: tasks/todo.md: item merged
'
task alpha review open-d '# open-d

Do d.

## Report

### Issues
- broken
'
task alpha review fresh-f '# fresh-f

Nobody committed to its branch.

Source: tasks/todo.md: item gone
'
task alpha done e '# e

Done long ago.
'
touch alpha/.agent/tasks/todo/NotATask.md alpha/.agent/tasks/todo/notes.txt
mkdir -p alpha/.wt/e alpha/.wt/merged-c
git -C alpha branch coop/merged-c
git -C alpha checkout -q coop/merged-c
echo c >alpha/c.txt && git -C alpha add c.txt && git -C alpha commit -q -m c
git -C alpha checkout -q main
git -C alpha merge -q --no-ff -m "merge c" coop/merged-c
git -C alpha branch coop/open-d
git -C alpha checkout -q coop/open-d
echo d >alpha/d.txt && git -C alpha add d.txt && git -C alpha commit -q -m d
git -C alpha checkout -q main
git -C alpha branch coop/fresh-f

repo beta master
task beta todo x '# x

Do x.
'
task beta review y '# y

Do y.

## Report

### Questions for the user
- none
'

repo gamma main
repo delta trunk
task delta todo z '# z
'
mkdir plain

mkdir -p state/coopdinator/notes stated/coopdinator state2/coopdinator state3/coopdinator
printf '[\n  "%s",\n  "%s"\n]\n' "$root/alpha" "$root/beta" >state/coopdinator/repos.json
cp state/coopdinator/repos.json state2/coopdinator/repos.json
cp state/coopdinator/repos.json state3/coopdinator/repos.json
printf '[\n  "%s"\n]\n' "$root/delta" >stated/coopdinator/repos.json
printf 'wake up\n' >state/coopdinator/notes/100.txt
printf '  second note, não ascii  \n' >state/coopdinator/notes/200.txt
cat >state/coopdinator/snapshot.json <<EOF
{
  "delegates": {},
  "todo": [
    "$root/alpha/.agent/tasks/todo/a.md"
  ],
  "since": {
    "alpha/b": 1700000000.5
  }
}
EOF
cat >state2/coopdinator/snapshot.json <<EOF
{
  "delegates": {},
  "todo": [
    "$root/alpha/.agent/tasks/todo/a.md",
    "$root/alpha/.agent/tasks/todo/cited.md",
    "$root/beta/.agent/tasks/todo/x.md"
  ],
  "since": {}
}
EOF
