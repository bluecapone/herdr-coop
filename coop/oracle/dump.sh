#!/bin/sh
# What a case left behind beyond the files it wrote: which files exist (moves remove one), and the
# note written outside the case folder (its file name is a timestamp, so only the text is printed).
find alpha beta delta gamma plain state state2 state3 stated -path '*/.git' -prune -o -type f -print 2>/dev/null | sort
for f in /tmp/coop-oracle-note/coopdinator/notes/*.txt; do
	[ -f "$f" ] && printf 'note: %s' "$(cat "$f")" && echo
done
rm -rf /tmp/coop-oracle-note
