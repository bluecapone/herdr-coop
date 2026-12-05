#!/bin/sh
# Replays the recorded Python behaviour against the Rust coop (run inside `nix develop`).
cd "$(dirname "$0")/.." || exit 1
cargo build --quiet && exec rust-anything app replay oracle --build "$PWD/target/debug/coop" "$@"
