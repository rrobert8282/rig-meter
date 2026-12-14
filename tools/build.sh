#!/usr/bin/env bash
# Builds the release .exe: without this PC's folder names in it, and without letting target/ grow forever.
set -euo pipefail
cd "$(dirname "$0")/.."

# Cargo never deletes what older versions, settings and crates left behind: 15 GB after two weeks of work here.
# Everything current takes about 2.
max_gb=4
mkdir -p target
used_gb=$(du -s --block-size=1G target | cut -f1)
if [ "$used_gb" -gt "$max_gb" ]; then
    echo "target/ has grown to $used_gb GB: starting clean."
    cargo clean
fi

# Panic messages name their source file. Without this, that includes the home folder, and so the user's name. The last
# match wins; the separator is cargo's own, so a folder with a space works.
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=~"$'\x1f'"--remap-path-prefix=$PWD=rig-meter"
cargo build --release
