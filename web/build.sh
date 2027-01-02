#!/bin/sh
# Builds the player for the browser into target/web/player: `smolengine export --web`, `share` and `run --host` use it.
set -eu
cd "$(dirname "$0")/.."
# A game from a stranger's link must not take all memory of a phone.
RUSTFLAGS="${RUSTFLAGS:-} -C link-arg=--max-memory=1073741824" cargo build -q --release --config profile.release.package.rapier3d.opt-level=3 --config "profile.release.opt-level='s'" --target wasm32-unknown-unknown --target-dir target/web --example player
rm -rf target/web/player && mkdir -p target/web/player
gzip -9nc target/web/wasm32-unknown-unknown/release/examples/player.wasm > target/web/player/engine.bin
gzip -9nc web/shaders.json > target/web/player/shaders.bin
cp web/index.html web/player.js target/web/player/
