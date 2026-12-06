#!/bin/sh
# Replays the behaviour recorded from the retired Python coop against the Rust coop (run inside `nix develop`).
cd "$(dirname "$0")/.." || exit 1
cargo build --quiet && exec rust-anything app replay oracle --build "$PWD/target/debug/coop" "$@"
