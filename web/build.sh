#!/bin/sh
# Builds the player for the browser into target/web/player: `smolengine export --web`, `share` and `run --host` use it.
set -eu
cd "$(dirname "$0")/.."
cargo build -q --release --target wasm32-unknown-unknown --target-dir target/web --example player
mkdir -p target/web/player
gzip -9nc target/web/wasm32-unknown-unknown/release/examples/player.wasm > target/web/player/engine.bin
cp web/index.html web/player.js web/shaders.js target/web/player/
