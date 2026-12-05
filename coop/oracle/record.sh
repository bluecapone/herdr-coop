#!/bin/sh
# Records the Python coop on the fixture cases into rust/app-cases (the parity oracle).
cd "$(dirname "$0")" || exit 1
exec rust-anything app record . --inputs inputs.jsonl --no-traps --name coop \
	--normalize timestamps --normalize 'since=1[0-9]{9}\.[0-9]+' \
	--db-reset "sh reset.sh" --db-dump "sh dump.sh" -- sh py-coop.sh
