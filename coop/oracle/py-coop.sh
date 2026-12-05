#!/bin/sh
# The original: the Python coop with a fake hc (empty fleet) and CAP 10, the Rust port's cap.
here=$(cd "$(dirname "$0")" && pwd)
PATH="$here/bin:$PATH" exec python3 -c '
import sys
path = sys.argv[1]
src = open(path).read().replace("CAP = 3 ", "CAP = 10 ", 1)
sys.argv = ["coop"] + sys.argv[2:]
exec(compile(src, path, "exec"), {"__name__": "__main__"})
' "$here/../../hermes/bin/coop" "$@"
